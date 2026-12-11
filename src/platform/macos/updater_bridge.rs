use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer};

use crate::core::updater::{
    is_allowed_download_url, is_valid_update_repo, parse_github_release, parse_sha256_sums,
    ReleaseInfo, UpdateCheckOutcome, APP_VERSION,
};

const POLL_INTERVAL_SECS: f64 = 0.15;

const SWAP_SCRIPT: &str = r#"
PID="$1"
STAGED="$2"
TARGET="$3"
STAGE_ROOT="$4"
BACKUP="${TARGET}.drieice-backup"

i=0
while [ "$i" -lt 150 ]; do
    if ! kill -0 "$PID" 2>/dev/null; then
        break
    fi
    sleep 0.1
    i=$((i + 1))
done

mkdir -p "$(dirname "$TARGET")" || exit 1
rm -rf "$BACKUP"

HAD_TARGET=0
if [ -e "$TARGET" ]; then
    mv "$TARGET" "$BACKUP" || exit 1
    HAD_TARGET=1
fi

if ! mv "$STAGED" "$TARGET"; then
    if [ "$HAD_TARGET" -eq 1 ] && [ -e "$BACKUP" ]; then
        mv "$BACKUP" "$TARGET"
    fi
    exit 1
fi

rm -rf "$BACKUP"
if [ -n "$STAGE_ROOT" ]; then
    rm -rf "$STAGE_ROOT"
fi
touch "$TARGET"
/usr/bin/open "$TARGET"
"#;

/// Asynchronous events emitted by `UpdaterBridge` on the main AppKit thread.
#[derive(Debug, Clone)]
pub enum UpdaterEvent {
    CheckFinished(Result<UpdateCheckOutcome, String>),
    DownloadProgress(String),
    ReadyToRelaunch(Result<PathBuf, String>),
}

impl UpdaterEvent {
    fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::CheckFinished(_) | Self::ReadyToRelaunch(_)
        )
    }
}

struct PollShared {
    rx: Option<Receiver<UpdaterEvent>>,
    busy: bool,
}

struct UpdaterPollTargetIvars {
    shared: Rc<RefCell<PollShared>>,
    on_event: Rc<dyn Fn(UpdaterEvent)>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `UpdaterPollTarget` is strictly main-thread-only and holds no `NSTimer` reference
    //   (zero retain cycles; `NSTimer` passes itself to `handlePoll:` for invalidation).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceUpdaterPollTarget"]
    #[ivars = UpdaterPollTargetIvars]
    struct UpdaterPollTarget;

    impl UpdaterPollTarget {
        #[unsafe(method(handlePoll:))]
        fn handle_poll(&self, timer: &NSTimer) {
            let mut events = Vec::new();
            let mut finished = false;

            {
                let mut shared = self.ivars().shared.borrow_mut();
                if let Some(rx) = shared.rx.as_ref() {
                    loop {
                        match rx.try_recv() {
                            Ok(ev) => {
                                if ev.is_terminal() {
                                    finished = true;
                                }
                                events.push(ev);
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                finished = true;
                                break;
                            }
                        }
                    }
                } else {
                    finished = true;
                }

                if finished {
                    shared.rx = None;
                    shared.busy = false;
                }
            }

            if finished {
                timer.invalidate();
            }

            for ev in events {
                (self.ivars().on_event)(ev);
            }
        }
    }

    unsafe impl NSObjectProtocol for UpdaterPollTarget {}
);

impl UpdaterPollTarget {
    fn new(
        mtm: MainThreadMarker,
        shared: Rc<RefCell<PollShared>>,
        on_event: Rc<dyn Fn(UpdaterEvent)>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(UpdaterPollTargetIvars {
            shared,
            on_event,
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `UpdaterPollTarget`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Zero-bloat macOS self-updater bridge backed by native OS tools (`/usr/bin/curl`,
/// `/usr/bin/shasum`, `/usr/bin/ditto`, `/bin/sh`, `/usr/bin/open`) running on a
/// background `std::thread`.
///
/// The 150ms main-run-loop polling `NSTimer` ONLY runs while a check or download is
/// in flight and invalidates itself immediately upon completion, `stop()`, or `Drop`.
pub struct UpdaterBridge {
    mtm: MainThreadMarker,
    on_event: Rc<dyn Fn(UpdaterEvent)>,
    shared: Rc<RefCell<PollShared>>,
    timer: Option<Retained<NSTimer>>,
}

impl UpdaterBridge {
    pub fn new(mtm: MainThreadMarker, on_event: impl Fn(UpdaterEvent) + 'static) -> Self {
        Self {
            mtm,
            on_event: Rc::new(on_event),
            shared: Rc::new(RefCell::new(PollShared {
                rx: None,
                busy: false,
            })),
            timer: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.shared.borrow().busy
    }

    /// Starts an asynchronous GitHub Releases check against `https://api.github.com/repos/<repo>/releases/latest`.
    ///
    /// Pre-flight validation/busy errors return `Err` immediately; network outcomes always arrive
    /// asynchronously via `UpdaterEvent::CheckFinished` on the main run loop.
    pub fn check_for_updates(&mut self, repo: String) -> Result<(), String> {
        if self.is_busy() {
            return Err("Update operation already in progress.".to_string());
        }

        let repo_clean = repo.trim().to_string();
        if !is_valid_repo(&repo_clean) {
            return Err("Invalid update repository (expected owner/name).".to_string());
        }

        let (tx, rx) = mpsc::channel();
        self.start_poll(rx);

        thread::spawn(move || {
            let result = fetch_and_parse_latest_release(&repo_clean);
            let _ = tx.send(UpdaterEvent::CheckFinished(result));
        });

        Ok(())
    }

    /// Downloads the release `.zip` and `SHA256SUMS.txt` over HTTPS, verifies the SHA-256
    /// digest before extraction, extracts `DrieIce.app` into a unique temp staging directory,
    /// and delivers `UpdaterEvent::ReadyToRelaunch` on the main run loop.
    pub fn download_and_stage_update(&mut self, release: ReleaseInfo) -> Result<(), String> {
        if self.is_busy() {
            return Err("Update operation already in progress.".to_string());
        }

        if !is_allowed_download_url(&release.asset_url) {
            return Err("Release asset URL is not an allowed HTTPS GitHub URL.".to_string());
        }

        let checksum_url = release
            .checksum_url
            .as_deref()
            .ok_or_else(|| "Release is missing mandatory SHA256SUMS.txt checksum.".to_string())?;
        if !is_allowed_download_url(checksum_url) {
            return Err("Release checksum URL is not an allowed HTTPS GitHub URL.".to_string());
        }

        if !is_safe_asset_filename(&release.asset_name) {
            return Err("Release asset filename is invalid.".to_string());
        }

        let (tx, rx) = mpsc::channel();
        self.start_poll(rx);

        thread::spawn(move || {
            let result = run_download_and_stage(&release, &tx);
            let _ = tx.send(UpdaterEvent::ReadyToRelaunch(result));
        });

        Ok(())
    }

    /// Stops any active polling timer and drops the channel receiver. Idempotent.
    pub fn stop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
        let mut shared = self.shared.borrow_mut();
        shared.rx = None;
        shared.busy = false;
    }

    fn start_poll(&mut self, rx: Receiver<UpdaterEvent>) {
        self.stop();
        {
            let mut shared = self.shared.borrow_mut();
            shared.rx = Some(rx);
            shared.busy = true;
        }

        let target = UpdaterPollTarget::new(
            self.mtm,
            Rc::clone(&self.shared),
            Rc::clone(&self.on_event),
        );

        // SAFETY: `target` implements `handlePoll:` matching `sel!(handlePoll:)` and
        // scheduling on `mainRunLoop` guarantees execution on the main AppKit thread.
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                POLL_INTERVAL_SECS,
                &target,
                sel!(handlePoll:),
                None,
                true,
            );
            timer.setTolerance(0.05);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        self.timer = Some(timer);
    }
}

impl Drop for UpdaterBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Validates a GitHub `owner/name` repository slug (`[A-Za-z0-9._-]+/[A-Za-z0-9._-]+`).
pub fn is_valid_repo(repo: &str) -> bool {
    is_valid_update_repo(repo)
}

fn is_safe_asset_filename(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains('\0')
        && !trimmed.contains("..")
        && trimmed.to_ascii_lowercase().ends_with(".zip")
}

fn fetch_and_parse_latest_release(repo: &str) -> Result<UpdateCheckOutcome, String> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let user_agent = format!("DrieIce/{APP_VERSION}");

    let output = Command::new("/usr/bin/curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--max-time",
            "15",
            "--connect-timeout",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: {user_agent}"),
            &api_url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to launch curl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("GitHub API request failed ({})", output.status)
        } else {
            format!("GitHub API request failed: {detail}")
        });
    }

    let body = String::from_utf8(output.stdout)
        .map_err(|_| "GitHub API response was not valid UTF-8.".to_string())?;

    parse_github_release(&body, APP_VERSION, std::env::consts::ARCH)
}

fn run_download_and_stage(
    release: &ReleaseInfo,
    tx: &mpsc::Sender<UpdaterEvent>,
) -> Result<PathBuf, String> {
    let checksum_url = release
        .checksum_url
        .as_deref()
        .ok_or_else(|| "Missing SHA256SUMS.txt URL.".to_string())?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_root =
        std::env::temp_dir().join(format!("drieice-update-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&staging_root)
        .map_err(|e| format!("Failed to create staging directory: {e}"))?;

    let res = (|| -> Result<PathBuf, String> {
        let _ = tx.send(UpdaterEvent::DownloadProgress(format!(
            "DOWNLOADING v{}…",
            release.version
        )));

        let zip_path = staging_root.join(&release.asset_name);
        let user_agent = format!("DrieIce/{APP_VERSION}");

        let dl_status = Command::new("/usr/bin/curl")
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--max-time",
                "120",
                "--connect-timeout",
                "10",
                "-H",
                &format!("User-Agent: {user_agent}"),
                "-o",
            ])
            .arg(&zip_path)
            .arg(&release.asset_url)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run curl for asset: {e}"))?;

        if !dl_status.status.success() {
            let detail = String::from_utf8_lossy(&dl_status.stderr);
            return Err(format!("Asset download failed: {}", detail.trim()));
        }

        let _ = tx.send(UpdaterEvent::DownloadProgress(
            "VERIFYING SHA-256…".to_string(),
        ));

        let sums_output = Command::new("/usr/bin/curl")
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--max-time",
                "20",
                "--connect-timeout",
                "10",
                "-H",
                &format!("User-Agent: {user_agent}"),
                checksum_url,
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to download SHA256SUMS.txt: {e}"))?;

        if !sums_output.status.success() {
            return Err("Failed to fetch SHA256SUMS.txt from GitHub.".to_string());
        }

        let sums_text = String::from_utf8(sums_output.stdout)
            .map_err(|_| "SHA256SUMS.txt is not valid UTF-8.".to_string())?;
        let expected_sha = parse_sha256_sums(&sums_text, &release.asset_name).ok_or_else(|| {
            format!(
                "No valid SHA-256 checksum found for {} in SHA256SUMS.txt.",
                release.asset_name
            )
        })?;

        let shasum_output = Command::new("/usr/bin/shasum")
            .args(["-a", "256"])
            .arg(&zip_path)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run /usr/bin/shasum: {e}"))?;

        if !shasum_output.status.success() {
            return Err("shasum failed to compute archive digest.".to_string());
        }

        let actual_text = String::from_utf8(shasum_output.stdout)
            .map_err(|_| "shasum output was not valid UTF-8.".to_string())?;
        let actual_sha = parse_sha256_sums(&actual_text, &release.asset_name)
            .ok_or_else(|| "Failed to parse computed SHA-256 digest.".to_string())?;

        if actual_sha != expected_sha {
            return Err(format!(
                "SHA-256 checksum mismatch (expected {expected_sha}, got {actual_sha})."
            ));
        }

        let _ = tx.send(UpdaterEvent::DownloadProgress("EXTRACTING…".to_string()));

        let extract_dir = staging_root.join("extracted");
        fs::create_dir_all(&extract_dir)
            .map_err(|e| format!("Failed to create extraction directory: {e}"))?;

        let ditto_out = Command::new("/usr/bin/ditto")
            .args(["-xk"])
            .arg(&zip_path)
            .arg(&extract_dir)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run /usr/bin/ditto: {e}"))?;

        if !ditto_out.status.success() {
            let detail = String::from_utf8_lossy(&ditto_out.stderr);
            return Err(format!("Failed to extract update archive: {}", detail.trim()));
        }

        let staged_app = extract_dir.join("DrieIce.app");
        let staged_bin = staged_app.join("Contents").join("MacOS").join("drieice");

        let canonical_extract = fs::canonicalize(&extract_dir)
            .map_err(|e| format!("Failed to canonicalize extraction root: {e}"))?;
        let canonical_bin = fs::canonicalize(&staged_bin)
            .map_err(|_| "Extracted archive is missing DrieIce.app/Contents/MacOS/drieice.".to_string())?;

        if !canonical_bin.starts_with(&canonical_extract) || !canonical_bin.is_file() {
            return Err("Extracted DrieIce.app binary failed safety verification.".to_string());
        }

        Ok(staged_app)
    })();

    if res.is_err() {
        let _ = fs::remove_dir_all(&staging_root);
    }

    res
}

/// Resolves the target `.app` bundle path to replace on upgrade:
/// 1. If running from `<path>/<Name>.app/Contents/MacOS/<exe>`, replaces that bundle in place.
/// 2. Otherwise `/Applications/DrieIce.app` when `/Applications` is writable.
/// 3. Fallback `$HOME/Applications/DrieIce.app`.
pub fn resolve_install_target() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let apps_writable = is_dir_writable(Path::new("/Applications"));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_install_target_from(exe.as_deref(), apps_writable, home.as_deref())
}

fn resolve_install_target_from(
    current_exe: Option<&Path>,
    applications_writable: bool,
    home_dir: Option<&Path>,
) -> PathBuf {
    if let Some(exe) = current_exe {
        if let Some(app_bundle) = enclosing_app_bundle(exe) {
            return app_bundle;
        }
    }

    if applications_writable {
        return PathBuf::from("/Applications/DrieIce.app");
    }

    if let Some(home) = home_dir {
        return home.join("Applications").join("DrieIce.app");
    }

    PathBuf::from("/Applications/DrieIce.app")
}

fn enclosing_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let ext = app_dir.extension().and_then(|e| e.to_str())?;
    if ext.eq_ignore_ascii_case("app") {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".drieice-write-probe-{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Spawns a detached `/bin/sh` swap-and-relaunch helper that waits for the current
/// process to exit, atomically swaps `staged_app` into the install target (with
/// automatic backup rollback on failure), cleans up staging artifacts, and launches
/// the updated `DrieIce.app` via `/usr/bin/open`.
///
/// All paths are passed strictly as positional arguments (`$1`..`$4`) with zero
/// shell interpolation.
pub fn spawn_swap_and_relaunch(staged_app: &Path) -> Result<PathBuf, String> {
    let staged_bin = staged_app.join("Contents").join("MacOS").join("drieice");
    if !staged_bin.is_file() {
        return Err("Staged update bundle is incomplete or missing executable.".to_string());
    }

    let target_app = resolve_install_target();
    let staging_root = staged_app
        .parent()
        .and_then(|p| p.parent())
        .filter(|root| {
            root.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("drieice-update-"))
        })
        .map(|p| p.to_path_buf())
        .unwrap_or_default();

    Command::new("/bin/sh")
        .arg("-c")
        .arg(SWAP_SCRIPT)
        .arg("drieice-updater")
        .arg(std::process::id().to_string())
        .arg(staged_app)
        .arg(&target_app)
        .arg(&staging_root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to spawn updater swap script: {e}"))?;

    Ok(target_app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_github_repo_slugs() {
        assert!(is_valid_repo("hsiang086/DrieIce"));
        assert!(is_valid_repo("my-org_1/drie.ice-2"));
        assert!(!is_valid_repo(""));
        assert!(!is_valid_repo("hsiang086"));
        assert!(!is_valid_repo("hsiang086/DrieIce/extra"));
        assert!(!is_valid_repo("hsiang086/DrieIce;rm -rf /"));
        assert!(!is_valid_repo("../evil"));
        assert!(!is_valid_repo("hsiang086/.."));
    }

    #[test]
    fn resolves_install_target_across_bundle_and_cargo_run() {
        let bundled_exe = Path::new("/Applications/DrieIce.app/Contents/MacOS/drieice");
        assert_eq!(
            resolve_install_target_from(Some(bundled_exe), true, Some(Path::new("/Users/test"))),
            PathBuf::from("/Applications/DrieIce.app")
        );

        let custom_bundle_exe = Path::new("/Users/test/Apps/DrieIce.app/Contents/MacOS/drieice");
        assert_eq!(
            resolve_install_target_from(
                Some(custom_bundle_exe),
                true,
                Some(Path::new("/Users/test"))
            ),
            PathBuf::from("/Users/test/Apps/DrieIce.app")
        );

        let cargo_exe = Path::new("/Users/test/Dev/DrieIce/target/release/drieice");
        assert_eq!(
            resolve_install_target_from(Some(cargo_exe), true, Some(Path::new("/Users/test"))),
            PathBuf::from("/Applications/DrieIce.app")
        );
        assert_eq!(
            resolve_install_target_from(Some(cargo_exe), false, Some(Path::new("/Users/test"))),
            PathBuf::from("/Users/test/Applications/DrieIce.app")
        );
    }

    #[test]
    fn verifies_shasum_integration_and_safe_filenames() {
        assert!(is_safe_asset_filename("DrieIce-v0.2.0-macos-x86_64.zip"));
        assert!(!is_safe_asset_filename("../evil.zip"));
        assert!(!is_safe_asset_filename("dir/DrieIce.zip"));
        assert!(!is_safe_asset_filename("DrieIce.dmg"));

        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let shasum_line = format!("{digest}  /tmp/drieice-update-1/DrieIce-v0.2.0-macos-x86_64.zip\n");
        assert_eq!(
            parse_sha256_sums(&shasum_line, "DrieIce-v0.2.0-macos-x86_64.zip"),
            Some(digest.to_string())
        );
    }
}
