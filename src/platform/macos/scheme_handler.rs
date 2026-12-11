use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSString,
    NSURLResponse, NSURL,
};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView};

pub struct DrieIceSchemeHandlerIvars {
    state_provider: Rc<dyn Fn() -> String>,
    public_dir: RefCell<PathBuf>,
    active_tasks: RefCell<HashSet<usize>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `DrieIceSchemeHandler` does not implement `Drop` and is strictly main-thread-only.
    // - Holds no strong reference to any `WKWebView` (zero retain cycles).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceSchemeHandler"]
    #[ivars = DrieIceSchemeHandlerIvars]
    pub struct DrieIceSchemeHandler;

    unsafe impl NSObjectProtocol for DrieIceSchemeHandler {}

    unsafe impl WKURLSchemeHandler for DrieIceSchemeHandler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_url_scheme_task(
            &self,
            _web_view: &WKWebView,
            url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
        ) {
            let task_key = (url_scheme_task as *const ProtocolObject<dyn WKURLSchemeTask>) as usize;
            self.ivars().active_tasks.borrow_mut().insert(task_key);

            // SAFETY: Reading `WKURLSchemeTask.request` on the main thread.
            let request = unsafe { url_scheme_task.request() };
            let Some(url) = request.URL() else {
                self.fail_task(task_key, url_scheme_task, -1000);
                return;
            };

            let host = url
                .host()
                .map(|h| h.to_string().to_ascii_lowercase())
                .unwrap_or_default();
            let raw_path = url.path().map(|p| p.to_string()).unwrap_or_default();

            let (status_code, mime_type, cache_control, body) = match (host.as_str(), raw_path.as_str()) {
                ("newtab", "" | "/") => self.read_public_file("newtab.html", "no-cache"),
                ("system", "" | "/") => self.read_public_file("system.html", "no-cache"),
                ("api", "/state.json") => {
                    let json = (self.ivars().state_provider)();
                    (
                        200,
                        "application/json; charset=utf-8",
                        "no-store",
                        json.into_bytes(),
                    )
                }
                ("styles", path) => {
                    let rel = format!("styles/{}", path.trim_start_matches('/'));
                    self.read_public_file(&rel, "no-cache")
                }
                ("assets", path) => {
                    let rel = format!("assets/{}", path.trim_start_matches('/'));
                    self.read_public_file(&rel, "public, max-age=3600")
                }
                _ => (
                    404,
                    "text/plain; charset=utf-8",
                    "no-store",
                    b"404 Not Found".to_vec(),
                ),
            };

            self.finish_task(
                task_key,
                url_scheme_task,
                &url,
                status_code,
                mime_type,
                cache_control,
                &body,
            );
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_url_scheme_task(
            &self,
            _web_view: &WKWebView,
            url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
        ) {
            let task_key = (url_scheme_task as *const ProtocolObject<dyn WKURLSchemeTask>) as usize;
            self.ivars().active_tasks.borrow_mut().remove(&task_key);
        }
    }
);

impl DrieIceSchemeHandler {
    /// Creates a new `drieice://` URL scheme handler backed by `public/` assets and
    /// a live `state_provider` callback for `drieice://api/state.json`.
    pub fn new(
        mtm: MainThreadMarker,
        state_provider: Rc<dyn Fn() -> String>,
    ) -> Retained<Self> {
        let public_dir = resolve_public_dir();
        let this = mtm.alloc::<Self>().set_ivars(DrieIceSchemeHandlerIvars {
            state_provider,
            public_dir: RefCell::new(public_dir),
            active_tasks: RefCell::new(HashSet::new()),
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `DrieIceSchemeHandler`.
        unsafe { msg_send![super(this), init] }
    }

    fn current_public_dir(&self) -> PathBuf {
        let cached = self.ivars().public_dir.borrow().clone();
        if cached.is_dir() {
            return cached;
        }
        let refreshed = resolve_public_dir();
        *self.ivars().public_dir.borrow_mut() = refreshed.clone();
        refreshed
    }

    fn read_public_file(
        &self,
        relative_path: &str,
        cache_control: &'static str,
    ) -> (isize, &'static str, &'static str, Vec<u8>) {
        let root = self.current_public_dir();
        if let Some(safe_path) = resolve_safe_asset_path(&root, relative_path) {
            if let Ok(bytes) = fs::read(&safe_path) {
                let mime = mime_for_path(&safe_path);
                return (200, mime, cache_control, bytes);
            }
        }
        (
            404,
            "text/plain; charset=utf-8",
            "no-store",
            b"404 Not Found".to_vec(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_task(
        &self,
        task_key: usize,
        url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
        url: &NSURL,
        status_code: isize,
        mime_type: &str,
        cache_control: &str,
        body: &[u8],
    ) {
        if !self.ivars().active_tasks.borrow().contains(&task_key) {
            return;
        }

        let k_content_type = NSString::from_str("Content-Type");
        let k_content_length = NSString::from_str("Content-Length");
        let k_acao = NSString::from_str("Access-Control-Allow-Origin");
        let k_cache_control = NSString::from_str("Cache-Control");

        let v_content_type = NSString::from_str(mime_type);
        let v_content_length = NSString::from_str(&body.len().to_string());
        let v_acao = NSString::from_str("*");
        let v_cache_control = NSString::from_str(cache_control);

        let headers = NSDictionary::from_slices(
            &[
                &*k_content_type,
                &*k_content_length,
                &*k_acao,
                &*k_cache_control,
            ],
            &[
                &*v_content_type,
                &*v_content_length,
                &*v_acao,
                &*v_cache_control,
            ],
        );

        let http_version = NSString::from_str("HTTP/1.1");
        let http_response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
            NSHTTPURLResponse::alloc(),
            url,
            status_code,
            Some(&http_version),
            Some(&headers),
        );

        let fallback_response = if http_response.is_none() {
            Some(
                NSURLResponse::initWithURL_MIMEType_expectedContentLength_textEncodingName(
                    NSURLResponse::alloc(),
                    url,
                    Some(&v_content_type),
                    body.len() as isize,
                    None,
                ),
            )
        } else {
            None
        };

        let response_ref: &NSURLResponse = match (&http_response, &fallback_response) {
            (Some(http), _) => http,
            (None, Some(resp)) => resp,
            (None, None) => return,
        };

        // SAFETY: We check `active_tasks` before every `WKURLSchemeTask` callback so a task
        // stopped via `stopURLSchemeTask:` is never touched again.
        unsafe {
            if !self.ivars().active_tasks.borrow().contains(&task_key) {
                return;
            }
            url_scheme_task.didReceiveResponse(response_ref);

            if !body.is_empty() {
                if !self.ivars().active_tasks.borrow().contains(&task_key) {
                    return;
                }
                let data = NSData::with_bytes(body);
                url_scheme_task.didReceiveData(&data);
            }

            if self.ivars().active_tasks.borrow_mut().remove(&task_key) {
                url_scheme_task.didFinish();
            }
        }
    }

    fn fail_task(
        &self,
        task_key: usize,
        url_scheme_task: &ProtocolObject<dyn WKURLSchemeTask>,
        code: isize,
    ) {
        if !self.ivars().active_tasks.borrow_mut().remove(&task_key) {
            return;
        }
        let domain = NSString::from_str("NSURLErrorDomain");
        // SAFETY: Valid error domain and active task on main thread.
        unsafe {
            let error = NSError::errorWithDomain_code_userInfo(&domain, code, None);
            url_scheme_task.didFailWithError(&error);
        }
    }
}

/// Resolves the `public/` directory cleanly across bundled `.app` execution and `cargo run`:
/// 1. `<exe_dir>/../Resources/public` (inside `DrieIce.app`)
/// 2. `<cwd>/public`
/// 3. `<CARGO_MANIFEST_DIR>/public`
pub fn resolve_public_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let bundled = exe_dir.join("..").join("Resources").join("public");
            if bundled.is_dir() {
                return fs::canonicalize(&bundled).unwrap_or(bundled);
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let local = cwd.join("public");
        if local.is_dir() {
            return fs::canonicalize(&local).unwrap_or(local);
        }
    }

    let manifest_public = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("public");
    fs::canonicalize(&manifest_public).unwrap_or(manifest_public)
}

/// Resolves a relative asset path inside `public_root` while strictly rejecting null bytes,
/// backslashes, `..` / `.` traversal components, root prefixes, and symlinks escaping `public_root`.
fn resolve_safe_asset_path(public_root: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains('\0') || relative.contains('\\') {
        return None;
    }

    let trimmed = relative.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    let mut clean_rel = PathBuf::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(seg) => {
                let seg_str = seg.to_str()?;
                if seg_str.is_empty() || seg_str == "." || seg_str == ".." {
                    return None;
                }
                clean_rel.push(seg);
            }
            Component::ParentDir
            | Component::CurDir
            | Component::RootDir
            | Component::Prefix(_) => return None,
        }
    }

    let canonical_root = fs::canonicalize(public_root).ok()?;
    let candidate = canonical_root.join(&clean_rel);
    let canonical_target = fs::canonicalize(&candidate).ok()?;

    if canonical_target.starts_with(&canonical_root) && canonical_target.is_file() {
        Some(canonical_target)
    } else {
        None
    }
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_null_bytes() {
        let tmp = std::env::temp_dir().join(format!("drieice-scheme-test-{}", std::process::id()));
        let nested = tmp.join("assets").join("art");
        let _ = fs::create_dir_all(&nested);
        let valid_file = nested.join("plate.jpg");
        fs::write(&valid_file, b"jpeg").unwrap();

        let outside = tmp.join("secret.txt");
        fs::write(&outside, b"secret").unwrap();
        let pub_root = tmp.join("assets");

        assert!(resolve_safe_asset_path(&pub_root, "art/plate.jpg").is_some());
        assert!(resolve_safe_asset_path(&pub_root, "/art/plate.jpg").is_some());
        assert!(resolve_safe_asset_path(&pub_root, "../secret.txt").is_none());
        assert!(resolve_safe_asset_path(&pub_root, "art/../../secret.txt").is_none());
        assert!(resolve_safe_asset_path(&pub_root, "art/plate.jpg\0.png").is_none());
        assert!(resolve_safe_asset_path(&pub_root, r"art\plate.jpg").is_none());
        assert!(resolve_safe_asset_path(&pub_root, "").is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn maps_expected_mime_types() {
        assert_eq!(mime_for_path(Path::new("newtab.html")), "text/html; charset=utf-8");
        assert_eq!(mime_for_path(Path::new("editorial.css")), "text/css; charset=utf-8");
        assert_eq!(mime_for_path(Path::new("manifest.json")), "application/json; charset=utf-8");
        assert_eq!(mime_for_path(Path::new("hero.jpg")), "image/jpeg");
        assert_eq!(mime_for_path(Path::new("font.woff2")), "font/woff2");
        assert_eq!(mime_for_path(Path::new("font.ttf")), "font/ttf");
    }
}
