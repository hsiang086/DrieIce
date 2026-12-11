use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSArray, NSData, NSError, NSObject, NSObjectProtocol, NSProgressReporting, NSRunLoop,
    NSRunLoopCommonModes, NSString, NSTimer, NSURLResponse, NSURL,
};
use objc2_web_kit::{WKDownload, WKDownloadDelegate};

const PROGRESS_POLL_INTERVAL_SECS: f64 = 0.5;
const MAX_FILENAME_CHARS: usize = 200;

/// Lifecycle state of a tracked `WKDownload`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadState {
    InProgress,
    Completed,
    Failed(String),
}

/// Snapshot of an individual download tracked by `DownloadManager`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRecord {
    pub id: u64,
    pub filename: String,
    pub url: String,
    pub dest_path: String,
    pub received_bytes: u64,
    pub total_bytes: Option<i64>,
    pub state: DownloadState,
}

struct ActiveDownload {
    id: u64,
    download: Retained<WKDownload>,
}

struct DownloadManagerState {
    next_id: u64,
    records: Vec<DownloadRecord>,
    active: HashMap<usize, ActiveDownload>,
    on_change: Option<Rc<dyn Fn()>>,
}

impl DownloadManagerState {
    fn notify_callback(&self) -> Option<Rc<dyn Fn()>> {
        self.on_change.as_ref().map(Rc::clone)
    }

    fn record_mut(&mut self, id: u64) -> Option<&mut DownloadRecord> {
        self.records.iter_mut().find(|r| r.id == id)
    }
}

struct DownloadDelegateIvars {
    state: Rc<RefCell<DownloadManagerState>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `DrieIceDownloadDelegate` is strictly main-thread-only.
    // - `WKDownload.delegate` is weak; `DownloadManager` clears delegates on finish/fail/cancel.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceDownloadDelegate"]
    #[ivars = DownloadDelegateIvars]
    struct DrieIceDownloadDelegate;

    unsafe impl NSObjectProtocol for DrieIceDownloadDelegate {}

    unsafe impl WKDownloadDelegate for DrieIceDownloadDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            download: &WKDownload,
            response: &NSURLResponse,
            suggested_filename: &NSString,
            completion_handler: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let safe_name = sanitize_filename(&suggested_filename.to_string());
            let dir = downloads_dir();
            let _ = fs::create_dir_all(&dir);
            let dest_path = unique_download_path(&dir, &safe_name);
            let final_filename = dest_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&safe_name)
                .to_string();
            let dest_str = dest_path.to_string_lossy().to_string();

            let response_url = response
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let expected_len = response.expectedContentLength();
            let total_bytes = if expected_len > 0 {
                Some(expected_len)
            } else {
                None
            };

            let key = download_key(download);
            let on_change = {
                let mut st = self.ivars().state.borrow_mut();
                if let Some(id) = st.active.get(&key).map(|a| a.id) {
                    if let Some(rec) = st.record_mut(id) {
                        rec.filename = final_filename;
                        rec.dest_path = dest_str.clone();
                        if rec.url.is_empty() && !response_url.is_empty() {
                            rec.url = response_url;
                        }
                        if total_bytes.is_some() {
                            rec.total_bytes = total_bytes;
                        }
                    }
                }
                st.notify_callback()
            };

            let dest_url = NSURL::fileURLWithPath(&NSString::from_str(&dest_str));
            // SAFETY: `dest_url` remains alive for the synchronous `completion_handler` call.
            completion_handler.call((Retained::as_ptr(&dest_url) as *mut NSURL,));

            if let Some(cb) = on_change {
                cb();
            }
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_did_finish(&self, download: &WKDownload) {
            let key = download_key(download);
            let on_change = {
                let mut st = self.ivars().state.borrow_mut();
                if let Some(entry) = st.active.remove(&key) {
                    let progress = entry.download.progress();
                    let completed_units = progress.completedUnitCount().max(0) as u64;
                    if let Some(rec) = st.record_mut(entry.id) {
                        let file_len = if !rec.dest_path.is_empty() {
                            fs::metadata(&rec.dest_path).map(|m| m.len()).ok()
                        } else {
                            None
                        };
                        let final_bytes = file_len.unwrap_or(completed_units).max(rec.received_bytes);
                        rec.received_bytes = final_bytes;
                        if rec.total_bytes.is_none() && final_bytes > 0 {
                            rec.total_bytes = Some(final_bytes as i64);
                        }
                        rec.state = DownloadState::Completed;
                    }
                    // SAFETY: Clearing weak delegate on completed download on main thread.
                    unsafe {
                        entry.download.setDelegate(None);
                    }
                }
                st.notify_callback()
            };

            if let Some(cb) = on_change {
                cb();
            }
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_did_fail(
            &self,
            download: &WKDownload,
            error: &NSError,
            _resume_data: Option<&NSData>,
        ) {
            let key = download_key(download);
            let message = error.localizedDescription().to_string();
            let on_change = {
                let mut st = self.ivars().state.borrow_mut();
                if let Some(entry) = st.active.remove(&key) {
                    if let Some(rec) = st.record_mut(entry.id) {
                        rec.state = DownloadState::Failed(message);
                    }
                    // SAFETY: Clearing weak delegate on failed download on main thread.
                    unsafe {
                        entry.download.setDelegate(None);
                    }
                }
                st.notify_callback()
            };

            if let Some(cb) = on_change {
                cb();
            }
        }
    }
);

impl DrieIceDownloadDelegate {
    fn new(mtm: MainThreadMarker, state: Rc<RefCell<DownloadManagerState>>) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(DownloadDelegateIvars { state });
        // SAFETY: Standard `-[NSObject init]` on allocated `DrieIceDownloadDelegate`.
        unsafe { msg_send![super(this), init] }
    }
}

struct DownloadProgressTargetIvars {
    state: Rc<RefCell<DownloadManagerState>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - Strictly main-thread-only and holds no `NSTimer` reference (pure DAG, zero cycles).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceDownloadProgressTarget"]
    #[ivars = DownloadProgressTargetIvars]
    struct DownloadProgressTarget;

    impl DownloadProgressTarget {
        #[unsafe(method(handleProgressTick:))]
        fn handle_progress_tick(&self, timer: &NSTimer) {
            let (changed, should_stop, on_change) = {
                let mut st = self.ivars().state.borrow_mut();
                if st.active.is_empty() {
                    (false, true, None)
                } else {
                    let updates: Vec<(u64, u64, Option<i64>)> = st
                        .active
                        .values()
                        .map(|entry| {
                            let progress = entry.download.progress();
                            let received = progress.completedUnitCount().max(0) as u64;
                            let total_raw = progress.totalUnitCount();
                            let total = if total_raw > 0 { Some(total_raw) } else { None };
                            (entry.id, received, total)
                        })
                        .collect();

                    let mut any_changed = false;
                    for (id, received, total) in updates {
                        if let Some(rec) = st.record_mut(id) {
                            if rec.received_bytes != received {
                                rec.received_bytes = received;
                                any_changed = true;
                            }
                            if total.is_some() && rec.total_bytes != total {
                                rec.total_bytes = total;
                                any_changed = true;
                            }
                        }
                    }

                    let cb = if any_changed {
                        st.notify_callback()
                    } else {
                        None
                    };
                    (any_changed, false, cb)
                }
            };

            if should_stop {
                timer.invalidate();
                return;
            }

            if changed {
                if let Some(cb) = on_change {
                    cb();
                }
            }
        }
    }

    unsafe impl NSObjectProtocol for DownloadProgressTarget {}
);

impl DownloadProgressTarget {
    fn new(mtm: MainThreadMarker, state: Rc<RefCell<DownloadManagerState>>) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(DownloadProgressTargetIvars { state });
        // SAFETY: Standard `-[NSObject init]` on allocated `DownloadProgressTarget`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Manages active and completed `WKDownload` sessions across all open browser windows.
///
/// Uses safe filename sanitization + collision-free naming in `~/Downloads`, tracks live
/// byte progress via `NSProgress` on a main-run-loop timer that stops automatically when idle,
/// and invokes `on_change` strictly outside internal `RefCell` borrows.
pub struct DownloadManager {
    mtm: MainThreadMarker,
    state: Rc<RefCell<DownloadManagerState>>,
    delegate: Retained<DrieIceDownloadDelegate>,
    progress_timer: RefCell<Option<Retained<NSTimer>>>,
}

impl DownloadManager {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let state = Rc::new(RefCell::new(DownloadManagerState {
            next_id: 1,
            records: Vec::new(),
            active: HashMap::new(),
            on_change: None,
        }));
        let delegate = DrieIceDownloadDelegate::new(mtm, Rc::clone(&state));
        Self {
            mtm,
            state,
            delegate,
            progress_timer: RefCell::new(None),
        }
    }

    /// Registers a notification callback invoked whenever a download starts, updates progress,
    /// finishes, fails, or is cleared.
    pub fn set_on_change(&self, on_change: impl Fn() + 'static) {
        self.state.borrow_mut().on_change = Some(Rc::new(on_change));
    }

    /// Attaches a newly started `WKDownload` to this manager and returns its assigned ID.
    pub fn attach_download(&self, download: Retained<WKDownload>) -> u64 {
        let key = download_key(&download);
        let initial_url = unsafe { download.originalRequest() }
            .and_then(|req| req.URL())
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let (id, on_change) = {
            let mut st = self.state.borrow_mut();
            let id = st.next_id;
            st.next_id += 1;

            st.records.insert(
                0,
                DownloadRecord {
                    id,
                    filename: "download".to_string(),
                    url: initial_url,
                    dest_path: String::new(),
                    received_bytes: 0,
                    total_bytes: None,
                    state: DownloadState::InProgress,
                },
            );
            st.active.insert(
                key,
                ActiveDownload {
                    id,
                    download: download.clone(),
                },
            );
            (id, st.notify_callback())
        };

        // SAFETY: `self.delegate` conforms to `WKDownloadDelegate` and lives as long as `self`.
        unsafe {
            let delegate_obj: &ProtocolObject<dyn WKDownloadDelegate> =
                ProtocolObject::from_ref(&*self.delegate);
            download.setDelegate(Some(delegate_obj));
        }

        self.ensure_progress_timer();

        if let Some(cb) = on_change {
            cb();
        }

        id
    }

    pub fn records(&self) -> Vec<DownloadRecord> {
        self.state.borrow().records.clone()
    }

    pub fn active_count(&self) -> usize {
        self.state.borrow().active.len()
    }

    pub fn clear_finished(&self) {
        let on_change = {
            let mut st = self.state.borrow_mut();
            st.records
                .retain(|r| matches!(r.state, DownloadState::InProgress));
            st.notify_callback()
        };
        if let Some(cb) = on_change {
            cb();
        }
    }

    /// Cancels all in-progress downloads and stops the progress polling timer.
    pub fn cancel_all(&self) {
        if let Some(timer) = self.progress_timer.borrow_mut().take() {
            timer.invalidate();
        }

        let active_entries: Vec<ActiveDownload> = {
            let mut st = self.state.borrow_mut();
            for rec in &mut st.records {
                if matches!(rec.state, DownloadState::InProgress) {
                    rec.state = DownloadState::Failed("Cancelled".to_string());
                }
            }
            st.active.drain().map(|(_, v)| v).collect()
        };

        for entry in active_entries {
            // SAFETY: Clearing delegate and cancelling active download on main thread.
            unsafe {
                entry.download.setDelegate(None);
                entry.download.cancel(None);
            }
        }
    }

    fn ensure_progress_timer(&self) {
        if let Some(existing) = self.progress_timer.borrow().as_ref() {
            if existing.isValid() {
                return;
            }
        }
        *self.progress_timer.borrow_mut() = None;

        let target = DownloadProgressTarget::new(self.mtm, Rc::clone(&self.state));
        // SAFETY: `target` implements `handleProgressTick:` and runs on `mainRunLoop`.
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                PROGRESS_POLL_INTERVAL_SECS,
                &target,
                sel!(handleProgressTick:),
                None,
                true,
            );
            timer.setTolerance(0.1);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        *self.progress_timer.borrow_mut() = Some(timer);
    }
}

impl Drop for DownloadManager {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

#[inline]
fn download_key(download: &WKDownload) -> usize {
    (download as *const WKDownload) as usize
}

/// Returns the user's `~/Downloads` directory (falling back to temp dir if `$HOME` is unset).
pub fn downloads_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Downloads"))
        .unwrap_or_else(std::env::temp_dir)
}

/// Reveals `path` in macOS Finder (or its parent directory if the file was moved/deleted).
/// Returns `true` if Finder was invoked for an existing target path.
pub fn reveal_in_finder(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    let target = if p.exists() {
        p
    } else if let Some(parent) = p.parent().filter(|parent| parent.exists()) {
        parent
    } else {
        return false;
    };

    let ns_path = NSString::from_str(&target.to_string_lossy());
    let url = NSURL::fileURLWithPath(&ns_path);
    let urls = NSArray::from_retained_slice(&[url]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
    true
}

/// Sanitizes a server-suggested download filename to prevent path traversal, hidden dotfiles,
/// control characters, or empty filenames.
pub fn sanitize_filename(raw: &str) -> String {
    let basename = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();

    let mut cleaned = String::with_capacity(basename.len());
    for ch in basename.chars() {
        if ch == '\0' || ch == '/' || ch == '\\' || ch == ':' || ch.is_control() {
            continue;
        }
        cleaned.push(ch);
    }

    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", ".");
    }

    let trimmed = cleaned.trim().trim_start_matches('.');
    let truncated: String = trimmed.chars().take(MAX_FILENAME_CHARS).collect();
    let final_name = truncated.trim();

    if final_name.is_empty() || final_name == "." || final_name == ".." {
        "download".to_string()
    } else {
        final_name.to_string()
    }
}

/// Computes a collision-free file path inside `dir` without ever overwriting an existing file:
/// `report.pdf`, `report (1).pdf`, `report (2).pdf`, …
pub fn unique_download_path(dir: &Path, filename: &str) -> PathBuf {
    let safe = sanitize_filename(filename);
    let initial = dir.join(&safe);
    if !initial.exists() {
        return initial;
    }

    let path = Path::new(&safe);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path.extension().and_then(|e| e.to_str());

    for n in 1..=9999 {
        let candidate_name = match ext {
            Some(ext) if !ext.is_empty() => format!("{stem} ({n}).{ext}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    dir.join(format!("{stem}-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_malicious_and_empty_filenames() {
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(r"C:\evil\..\payload.zip"), "payload.zip");
        assert_eq!(sanitize_filename(".."), "download");
        assert_eq!(sanitize_filename("..."), "download");
        assert_eq!(sanitize_filename(".hiddenrc"), "hiddenrc");
        assert_eq!(sanitize_filename("file\0name\n.txt"), "filename.txt");
        assert_eq!(sanitize_filename("   "), "download");
        assert_eq!(sanitize_filename(""), "download");
    }

    #[test]
    fn generates_collision_free_download_paths() {
        let tmp =
            std::env::temp_dir().join(format!("drieice-dl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let p0 = unique_download_path(&tmp, "archive.zip");
        assert_eq!(p0, tmp.join("archive.zip"));
        fs::write(&p0, b"0").unwrap();

        let p1 = unique_download_path(&tmp, "archive.zip");
        assert_eq!(p1, tmp.join("archive (1).zip"));
        fs::write(&p1, b"1").unwrap();

        let p2 = unique_download_path(&tmp, "archive.zip");
        assert_eq!(p2, tmp.join("archive (2).zip"));

        let no_ext0 = unique_download_path(&tmp, "README");
        assert_eq!(no_ext0, tmp.join("README"));
        fs::write(&no_ext0, b"r").unwrap();
        let no_ext1 = unique_download_path(&tmp, "README");
        assert_eq!(no_ext1, tmp.join("README (1)"));

        // Path traversal input still stays strictly inside `tmp`.
        let traversal = unique_download_path(&tmp, "../../escape.bin");
        assert_eq!(traversal.parent(), Some(tmp.as_path()));
        assert_eq!(traversal.file_name().unwrap(), "escape.bin");

        let _ = fs::remove_dir_all(&tmp);
    }
}
