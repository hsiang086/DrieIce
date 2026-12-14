use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSEventModifierFlags, NSModalResponseOK,
    NSOpenPanel, NSTextField, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSHTTPURLResponse, NSKeyValueChangeKey,
    NSKeyValueObservingOptions, NSNumber, NSObject, NSObjectNSKeyValueCoding,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes,
    NSString, NSTimer, NSURLRequest, NSURLResponse, NSURL,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentWorld, WKDownload, WKFindConfiguration, WKFindResult, WKFrameInfo,
    WKFullscreenState, WKInactiveSchedulingPolicy, WKMediaPlaybackState, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKScriptMessage,
    WKScriptMessageHandler, WKUIDelegate, WKURLSchemeHandler, WKUserContentController,
    WKUserScript, WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
};

use crate::core::tabs::TabId;
use crate::platform::macos::scheme_handler::DrieIceSchemeHandler;

const SCRIPT_HANDLER_NAME: &str = "drieice";
const SCRIPT_CLIENT_HANDLER_NAME: &str = "drieiceClient";
const INTERNAL_SCHEME: &str = "drieice";
const READER_HOST: &str = "reader";
const FULLSCREEN_EXIT_TIMEOUT_SECS: f64 = 1.2;
const FULLSCREEN_EXIT_SETTLE_DELAY_SECS: f64 = 0.05;

type OnceCallback = Box<dyn FnOnce()>;

const DOM_MUTE_FALLBACK_ON_JS: &str = r#"(function(){
  try {
    function muteEl(el) {
      if (!el || typeof el.muted === 'undefined') return;
      if (!el.muted) el.muted = true;
    }
    function sweep(root) {
      if (!root || !root.querySelectorAll) return;
      var nodes = root.querySelectorAll('audio, video');
      for (var i = 0; i < nodes.length; i++) muteEl(nodes[i]);
    }
    sweep(document);
    if (!globalThis.__drieiceMuteObserver) {
      var obs = new MutationObserver(function(muts) {
        for (var i = 0; i < muts.length; i++) {
          var added = muts[i].addedNodes;
          for (var j = 0; j < added.length; j++) {
            var n = added[j];
            if (n && n.nodeType === 1) {
              if (n.tagName === 'AUDIO' || n.tagName === 'VIDEO') muteEl(n);
              sweep(n);
            }
          }
        }
      });
      if (document.documentElement) {
        obs.observe(document.documentElement, { childList: true, subtree: true });
      }
      globalThis.__drieiceMuteObserver = obs;
    }
    if (!globalThis.__drieiceMutePlayListener) {
      var onMedia = function(ev) {
        var t = ev && ev.target;
        if (t && (t.tagName === 'AUDIO' || t.tagName === 'VIDEO')) muteEl(t);
      };
      document.addEventListener('play', onMedia, true);
      document.addEventListener('volumechange', onMedia, true);
      globalThis.__drieiceMutePlayListener = onMedia;
    }
  } catch (_) {}
})();"#;

const DOM_MUTE_FALLBACK_OFF_JS: &str = r#"(function(){
  try {
    if (globalThis.__drieiceMuteObserver) {
      globalThis.__drieiceMuteObserver.disconnect();
      globalThis.__drieiceMuteObserver = null;
    }
    if (globalThis.__drieiceMutePlayListener) {
      document.removeEventListener('play', globalThis.__drieiceMutePlayListener, true);
      document.removeEventListener('volumechange', globalThis.__drieiceMutePlayListener, true);
      globalThis.__drieiceMutePlayListener = null;
    }
    var nodes = document.querySelectorAll('audio, video');
    for (var i = 0; i < nodes.length; i++) {
      nodes[i].muted = false;
    }
  } catch (_) {}
})();"#;

const EXIT_FULLSCREEN_JS: &str = r#"(function(){
  try {
    if (document.fullscreenElement && document.exitFullscreen) {
      document.exitFullscreen().catch(function(){});
    }
    if (document.webkitFullscreenElement && document.webkitExitFullscreen) {
      document.webkitExitFullscreen();
    }
    var vids = document.querySelectorAll('video');
    for (var i = 0; i < vids.length; i++) {
      if (vids[i].webkitDisplayingFullscreen && vids[i].webkitExitFullscreen) {
        vids[i].webkitExitFullscreen();
      }
    }
  } catch (_) {}
})();"#;

const KVO_KEY_PATHS: &[&str] = &[
    "title",
    "URL",
    "estimatedProgress",
    "loading",
    "canGoBack",
    "canGoForward",
    "fullscreenState",
];

static KVO_CONTEXT_SENTINEL: u8 = 0;

#[inline]
fn kvo_context() -> *mut c_void {
    &KVO_CONTEXT_SENTINEL as *const u8 as *mut c_void
}

/// Events emitted by a live `WebViewHost` back to the AppKit window controller.
#[derive(Debug, Clone, PartialEq)]
pub enum WebViewEvent {
    TitleChanged(String),
    UrlChanged(String),
    ProgressChanged(f64),
    LoadingChanged(bool),
    NavStateChanged {
        can_go_back: bool,
        can_go_forward: bool,
    },
    OpenInNewTab {
        url: String,
        background: bool,
    },
    WindowOpen {
        url: String,
    },
    /// JSON command payload sent strictly from a non-reader `drieice://` origin via
    /// `window.webkit.messageHandlers.drieice.postMessage(...)`.
    InternalAction(String),
    /// JSON command payload sent strictly from `drieice://reader` via
    /// `window.webkit.messageHandlers.drieice.postMessage(...)` (isolated from
    /// privileged `InternalAction` system controls).
    ReaderAction(String),
    /// JSON command payload sent strictly from `WKContentWorld::defaultClientWorld`
    /// in the main frame via `window.webkit.messageHandlers.drieiceClient.postMessage(...)`.
    ClientAction(String),
    /// Emitted when WebKit's HTML5 Element Fullscreen state transitions between
    /// active fullscreen (`true`) and `WKFullscreenState::NotInFullscreen` (`false`).
    FullscreenChanged(bool),
    /// Emitted when WebKit initiates a file download (`WKDownload`) via navigation action or response.
    DownloadStarted(Retained<WKDownload>),
    /// Emitted from `didCommitNavigation:` for non-error URLs so overlays (Link Hints / Reader Mode)
    /// can be dismissed cleanly on navigation.
    NavigationStarted,
    /// Emitted when a non-error main-frame navigation completes so local history can be recorded.
    NavigationCommitted {
        url: String,
        title: String,
    },
}

struct OneShotTimerTargetIvars {
    callback: RefCell<Option<Box<dyn FnOnce()>>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `OneShotTimerTarget` is strictly main-thread-only and holds no `NSTimer` reference
    //   (zero retain cycles).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceOneShotTimerTarget"]
    #[ivars = OneShotTimerTargetIvars]
    struct OneShotTimerTarget;

    impl OneShotTimerTarget {
        #[unsafe(method(handleTimeout:))]
        fn handle_timeout(&self, timer: &NSTimer) {
            timer.invalidate();
            let cb = self.ivars().callback.borrow_mut().take();
            if let Some(cb) = cb {
                cb();
            }
        }
    }

    unsafe impl NSObjectProtocol for OneShotTimerTarget {}
);

impl OneShotTimerTarget {
    fn schedule(
        mtm: MainThreadMarker,
        delay_secs: f64,
        on_timeout: impl FnOnce() + 'static,
    ) -> Retained<NSTimer> {
        let target = mtm.alloc::<Self>().set_ivars(OneShotTimerTargetIvars {
            callback: RefCell::new(Some(Box::new(on_timeout))),
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `OneShotTimerTarget`.
        let target: Retained<Self> = unsafe { msg_send![super(target), init] };

        // SAFETY: `target` implements `handleTimeout:` and runs on `mainRunLoop`.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                delay_secs,
                &target,
                sel!(handleTimeout:),
                None,
                false,
            );
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        }
    }
}

struct FullscreenWaiter {
    on_exit: Box<dyn FnOnce()>,
    fallback_timer: Retained<NSTimer>,
}

struct WebViewBridgeIvars {
    tab_id: TabId,
    on_event: Rc<dyn Fn(TabId, WebViewEvent)>,
    active: Cell<bool>,
    in_fullscreen: Cell<bool>,
    muted: Cell<bool>,
    fullscreen_exit_waiters: RefCell<Vec<FullscreenWaiter>>,
    fullscreen_settle_timers: RefCell<Vec<Retained<NSTimer>>>,
    last_failed_url: RefCell<Option<String>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `WebViewBridge` does not implement `Drop` and holds no strong reference to `WKWebView`,
    //   preventing retain cycles.
    // - `WKUserContentController` retains script message handlers; `WebViewHost::teardown`
    //   unregisters both `"drieice"` (pageWorld) and `"drieiceClient"` (defaultClientWorld)
    //   before drop to break the references cleanly.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceWebViewBridge"]
    #[ivars = WebViewBridgeIvars]
    struct WebViewBridge;

    impl WebViewBridge {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value_for_key_path(
            &self,
            key_path: Option<&NSString>,
            object: Option<&AnyObject>,
            change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            context: *mut c_void,
        ) {
            if context != kvo_context() {
                // SAFETY: Unrecognized KVO context must be forwarded to superclass.
                unsafe {
                    let _: () = msg_send![
                        super(self),
                        observeValueForKeyPath: key_path,
                        ofObject: object,
                        change: change,
                        context: context
                    ];
                }
                return;
            }

            if !self.ivars().active.get() {
                return;
            }

            let Some(web_view) = object.and_then(|obj| obj.downcast_ref::<WKWebView>()) else {
                return;
            };
            let Some(key_path) = key_path else {
                return;
            };

            let key = key_path.to_string();
            match key.as_str() {
                "title" => {
                    // SAFETY: Reading `WKWebView.title` on the main thread.
                    let title = unsafe { web_view.title() }
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    self.emit(WebViewEvent::TitleChanged(title));
                }
                "URL" => {
                    // SAFETY: Reading `WKWebView.URL` on the main thread.
                    let url = unsafe { web_view.URL() }
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    if !url.is_empty() && !url.starts_with("drieice://error") {
                        self.emit(WebViewEvent::UrlChanged(url));
                    }
                }
                "estimatedProgress" => {
                    // SAFETY: Reading `WKWebView.estimatedProgress` on the main thread.
                    let progress = unsafe { web_view.estimatedProgress() };
                    self.emit(WebViewEvent::ProgressChanged(progress));
                }
                "loading" => {
                    // SAFETY: Reading `WKWebView.isLoading` on the main thread.
                    let loading = unsafe { web_view.isLoading() };
                    self.emit(WebViewEvent::LoadingChanged(loading));
                }
                "canGoBack" | "canGoForward" => {
                    // SAFETY: Reading navigation availability on the main thread.
                    let (can_go_back, can_go_forward) =
                        unsafe { (web_view.canGoBack(), web_view.canGoForward()) };
                    self.emit(WebViewEvent::NavStateChanged {
                        can_go_back,
                        can_go_forward,
                    });
                }
                "fullscreenState" => {
                    // SAFETY: Reading `WKWebView.fullscreenState` on the main thread.
                    let state = unsafe { web_view.fullscreenState() };
                    let is_fs = state != WKFullscreenState::NotInFullscreen;
                    let prev = self.ivars().in_fullscreen.replace(is_fs);
                    if prev != is_fs {
                        self.emit(WebViewEvent::FullscreenChanged(is_fs));
                    }
                    if !is_fs {
                        self.complete_fullscreen_waiters();
                    }
                }
                _ => {}
            }
        }
    }

    unsafe impl NSObjectProtocol for WebViewBridge {}

    unsafe impl WKScriptMessageHandler for WebViewBridge {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive_script_message(
            &self,
            _user_content_controller: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            if !self.ivars().active.get() {
                return;
            }

            // SAFETY: Reading `WKScriptMessage` properties on the main thread.
            let (name, frame_info, world, body) = unsafe {
                (
                    message.name().to_string(),
                    message.frameInfo(),
                    message.world(),
                    message.body(),
                )
            };

            let Some(ns_str) = body.downcast_ref::<NSString>() else {
                return;
            };
            let payload = ns_str.to_string();
            if payload.is_empty() {
                return;
            }

            if name == SCRIPT_CLIENT_HANDLER_NAME {
                // SECURITY BOUNDARY: Only accept client-world bridge messages originating from
                // `WKContentWorld::defaultClientWorld` and the main frame.
                let mtm = self.mtm();
                // SAFETY: Comparing `WKContentWorld` and inspecting `WKFrameInfo.isMainFrame` on main thread.
                let (is_client_world, is_main_frame) = unsafe {
                    let expected = WKContentWorld::defaultClientWorld(mtm);
                    let expected_obj: &AnyObject = &expected;
                    (world.isEqual(Some(expected_obj)), frame_info.isMainFrame())
                };
                if is_client_world && is_main_frame {
                    self.emit(WebViewEvent::ClientAction(payload));
                }
                return;
            }

            if name == SCRIPT_HANDLER_NAME {
                // SECURITY BOUNDARY: Only accept native bridge messages originating from `drieice://`.
                // Silently ignore all `http://`, `https://`, `file://`, or other origins.
                // Isolate `drieice://reader` into `ReaderAction` so reader documents can never
                // invoke privileged `InternalAction` system controls.
                // SAFETY: Reading `WKScriptMessage.frameInfo.securityOrigin` on main thread.
                let (protocol, host) = unsafe {
                    let origin = frame_info.securityOrigin();
                    (origin.protocol().to_string(), origin.host().to_string())
                };
                if !protocol.eq_ignore_ascii_case(INTERNAL_SCHEME) {
                    return;
                }
                if host.eq_ignore_ascii_case(READER_HOST) {
                    self.emit(WebViewEvent::ReaderAction(payload));
                } else {
                    self.emit(WebViewEvent::InternalAction(payload));
                }
            }
        }
    }

    unsafe impl WKNavigationDelegate for WebViewBridge {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy_for_navigation_action(
            &self,
            _web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            if !self.ivars().active.get() {
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // SAFETY: `WKNavigationAction` getters are safe to invoke on the main thread.
            let request = unsafe { navigation_action.request() };
            let url = request.URL();

            if let Some(ref ns_url) = url {
                if let Some(scheme) = ns_url.scheme() {
                    let scheme_lower = scheme.to_string().to_ascii_lowercase();
                    if matches!(
                        scheme_lower.as_str(),
                        "mailto" | "tel" | "sms" | "facetime" | "facetime-audio" | "maps"
                    ) {
                        NSWorkspace::sharedWorkspace().openURL(ns_url);
                        decision_handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
            }

            // SAFETY: `<a download>` attribute triggers a native `WKDownload`.
            if unsafe { navigation_action.shouldPerformDownload() } {
                decision_handler.call((WKNavigationActionPolicy::Download,));
                return;
            }

            // SAFETY: Inspecting link activation, modifiers, button number, and target frame on main thread.
            let (nav_type, modifiers, button_number, has_target_frame) = unsafe {
                (
                    navigation_action.navigationType(),
                    navigation_action.modifierFlags(),
                    navigation_action.buttonNumber(),
                    navigation_action.targetFrame().is_some(),
                )
            };

            if nav_type == WKNavigationType::LinkActivated {
                let cmd_click = modifiers.contains(NSEventModifierFlags::Command);
                let middle_click = button_number == 2;
                let target_blank = !has_target_frame;

                if cmd_click || middle_click || target_blank {
                    if let Some(url_str) = url
                        .as_ref()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string())
                        .filter(|s| is_navigable_new_tab_url(s))
                    {
                        let background = if cmd_click || middle_click {
                            !modifiers.contains(NSEventModifierFlags::Shift)
                        } else {
                            false
                        };
                        self.emit(WebViewEvent::OpenInNewTab {
                            url: url_str,
                            background,
                        });
                        decision_handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
            }

            decision_handler.call((WKNavigationActionPolicy::Allow,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_policy_for_navigation_response(
            &self,
            _web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            if !self.ivars().active.get() {
                decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                return;
            }

            // SAFETY: Reading `WKNavigationResponse` properties on the main thread.
            let (can_show, response) = unsafe {
                (
                    navigation_response.canShowMIMEType(),
                    navigation_response.response(),
                )
            };

            if !can_show || response_has_attachment_disposition(&response) {
                decision_handler.call((WKNavigationResponsePolicy::Download,));
            } else {
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
            }
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn navigation_action_did_become_download(
            &self,
            _web_view: &WKWebView,
            _navigation_action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            if !self.ivars().active.get() {
                return;
            }
            // SAFETY: WebKit passes a valid `WKDownload` on the main thread; retaining yields +1 owned ref.
            if let Some(retained) =
                unsafe { Retained::retain(download as *const WKDownload as *mut WKDownload) }
            {
                self.emit(WebViewEvent::DownloadStarted(retained));
            }
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn navigation_response_did_become_download(
            &self,
            _web_view: &WKWebView,
            _navigation_response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            if !self.ivars().active.get() {
                return;
            }
            // SAFETY: WebKit passes a valid `WKDownload` on the main thread; retaining yields +1 owned ref.
            if let Some(retained) =
                unsafe { Retained::retain(download as *const WKDownload as *mut WKDownload) }
            {
                self.emit(WebViewEvent::DownloadStarted(retained));
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if !self.ivars().active.get() {
                return;
            }

            let code = error.code();
            let domain = error.domain().to_string();

            // Ignore benign cancellations and policy-interrupted navigations (e.g. Cmd+Click,
            // rapid redirects, `stopLoading()`, `mailto:` handoffs).
            if code == -999
                || (domain == "WebKitErrorDomain" && (code == 102 || code == 204))
            {
                return;
            }

            let user_info = error.userInfo();
            let failing_url_str_key = NSString::from_str("NSErrorFailingURLStringKey");
            let failing_url_obj_key = NSString::from_str("NSErrorFailingURLErrorKey");

            let failing_url = user_info
                .objectForKey(&failing_url_str_key)
                .and_then(|obj| obj.downcast_ref::<NSString>().map(|s| s.to_string()))
                .or_else(|| {
                    user_info
                        .objectForKey(&failing_url_obj_key)
                        .and_then(|obj| {
                            obj.downcast_ref::<NSURL>()
                                .and_then(|u| u.absoluteString())
                                .map(|s| s.to_string())
                        })
                })
                .or_else(|| {
                    // SAFETY: Reading `WKWebView.URL` on the main thread.
                    unsafe { web_view.URL() }
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();

            if failing_url.starts_with("drieice://error") {
                return;
            }

            if !failing_url.is_empty() {
                *self.ivars().last_failed_url.borrow_mut() = Some(failing_url.clone());
            }

            let description = error.localizedDescription().to_string();
            let html = render_error_folio(&failing_url, &description, &domain, code);
            let ns_html = NSString::from_str(&html);
            let base_url = NSURL::URLWithString(&NSString::from_str("drieice://error"));

            // SAFETY: Loading inline editorial error folio HTML on the main thread.
            unsafe {
                let _ = web_view.loadHTMLString_baseURL(&ns_html, base_url.as_deref());
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            if !self.ivars().active.get() {
                return;
            }
            // SAFETY: Reading `WKWebView.URL` on the main thread.
            let committed_url = unsafe { web_view.URL() }
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            if !committed_url.starts_with("drieice://error") {
                *self.ivars().last_failed_url.borrow_mut() = None;
                self.emit(WebViewEvent::NavigationStarted);
            }
            if self.ivars().muted.get() && !supports_native_page_mute(web_view) {
                let mtm = web_view.mtm();
                let ns_script = NSString::from_str(DOM_MUTE_FALLBACK_ON_JS);
                // SAFETY: Main-thread JS evaluation in `WKContentWorld::defaultClientWorld`.
                unsafe {
                    let client_world = WKContentWorld::defaultClientWorld(mtm);
                    web_view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                        &ns_script,
                        None,
                        &client_world,
                        None,
                    );
                }
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            if !self.ivars().active.get() {
                return;
            }
            // SAFETY: Reading `WKWebView.URL` and `WKWebView.title` on the main thread.
            let url = unsafe { web_view.URL() }
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            if url.is_empty() || url.starts_with("drieice://error") {
                return;
            }
            let title = unsafe { web_view.title() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            self.emit(WebViewEvent::NavigationCommitted { url, title });
        }
    }

    unsafe impl WKUIDelegate for WebViewBridge {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _web_view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            if self.ivars().active.get() {
                // SAFETY: Reading navigation action URL on main thread.
                let url_str = unsafe { navigation_action.request() }
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string());

                if let Some(url) = url_str.filter(|s| is_navigable_new_tab_url(s)) {
                    self.emit(WebViewEvent::WindowOpen { url });
                }
            }

            None
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_js_alert(
            &self,
            web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            if self.ivars().active.get() {
                let mtm = web_view.mtm();
                let alert = NSAlert::new(mtm);
                alert.setAlertStyle(NSAlertStyle::Informational);
                let title = dialog_origin_title(frame);
                alert.setMessageText(&NSString::from_str(&title));
                alert.setInformativeText(message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                let _ = alert.runModal();
            }
            completion_handler.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn run_js_confirm(
            &self,
            web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let confirmed = if self.ivars().active.get() {
                let mtm = web_view.mtm();
                let alert = NSAlert::new(mtm);
                alert.setAlertStyle(NSAlertStyle::Informational);
                let title = dialog_origin_title(frame);
                alert.setMessageText(&NSString::from_str(&title));
                alert.setInformativeText(message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                alert.runModal() == NSAlertFirstButtonReturn
            } else {
                false
            };
            completion_handler.call((Bool::new(confirmed),));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn run_js_prompt(
            &self,
            web_view: &WKWebView,
            prompt: &NSString,
            default_text: Option<&NSString>,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            if !self.ivars().active.get() {
                completion_handler.call((std::ptr::null_mut(),));
                return;
            }

            let mtm = web_view.mtm();
            let alert = NSAlert::new(mtm);
            alert.setAlertStyle(NSAlertStyle::Informational);
            let title = dialog_origin_title(frame);
            alert.setMessageText(&NSString::from_str(&title));
            alert.setInformativeText(prompt);
            alert.addButtonWithTitle(&NSString::from_str("OK"));
            alert.addButtonWithTitle(&NSString::from_str("Cancel"));

            let input_frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(300.0, 24.0));
            let field = NSTextField::initWithFrame(mtm.alloc(), input_frame);
            field.setEditable(true);
            field.setSelectable(true);
            field.setBezeled(true);
            if let Some(default) = default_text {
                field.setStringValue(default);
            }
            alert.setAccessoryView(Some(&field));
            alert.layout();
            let _ = alert.window().makeFirstResponder(Some(&field));

            if alert.runModal() == NSAlertFirstButtonReturn {
                let value = field.stringValue();
                // SAFETY: `value` stays alive for the entire synchronous `completion_handler` call.
                completion_handler.call((Retained::as_ptr(&value) as *mut NSString,));
            } else {
                completion_handler.call((std::ptr::null_mut(),));
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn run_open_panel(
            &self,
            web_view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            if !self.ivars().active.get() {
                completion_handler.call((std::ptr::null_mut(),));
                return;
            }

            let mtm = web_view.mtm();
            let panel = NSOpenPanel::openPanel(mtm);
            // SAFETY: Reading `WKOpenPanelParameters` booleans on the main thread.
            let (allows_dirs, allows_multiple) = unsafe {
                (
                    parameters.allowsDirectories(),
                    parameters.allowsMultipleSelection(),
                )
            };
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(allows_dirs);
            panel.setAllowsMultipleSelection(allows_multiple);

            if panel.runModal() == NSModalResponseOK {
                let urls = panel.URLs();
                // SAFETY: `urls` stays alive for the entire synchronous `completion_handler` call.
                completion_handler.call((Retained::as_ptr(&urls) as *mut NSArray<NSURL>,));
            } else {
                completion_handler.call((std::ptr::null_mut(),));
            }
        }
    }
);

impl WebViewBridge {
    fn new(
        mtm: MainThreadMarker,
        tab_id: TabId,
        on_event: Rc<dyn Fn(TabId, WebViewEvent)>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(WebViewBridgeIvars {
            tab_id,
            on_event,
            active: Cell::new(true),
            in_fullscreen: Cell::new(false),
            muted: Cell::new(false),
            fullscreen_exit_waiters: RefCell::new(Vec::new()),
            fullscreen_settle_timers: RefCell::new(Vec::new()),
            last_failed_url: RefCell::new(None),
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `WebViewBridge`.
        unsafe { msg_send![super(this), init] }
    }

    fn emit(&self, event: WebViewEvent) {
        if self.ivars().active.get() {
            (self.ivars().on_event)(self.ivars().tab_id, event);
        }
    }

    fn is_active(&self) -> bool {
        self.ivars().active.get()
    }

    fn deactivate(&self) {
        self.ivars().active.set(false);
    }

    fn set_muted(&self, muted: bool) {
        self.ivars().muted.set(muted);
    }

    fn push_fullscreen_waiter(
        &self,
        on_exit: Box<dyn FnOnce()>,
        fallback_timer: Retained<NSTimer>,
    ) {
        self.ivars()
            .fullscreen_exit_waiters
            .borrow_mut()
            .push(FullscreenWaiter {
                on_exit,
                fallback_timer,
            });
    }

    fn complete_fullscreen_waiters(&self) {
        let waiters = std::mem::take(&mut *self.ivars().fullscreen_exit_waiters.borrow_mut());
        for waiter in waiters {
            waiter.fallback_timer.invalidate();
            (waiter.on_exit)();
        }
    }

    fn push_fullscreen_settle_timer(&self, timer: Retained<NSTimer>) {
        let mut timers = self.ivars().fullscreen_settle_timers.borrow_mut();
        timers.retain(|t| t.isValid());
        timers.push(timer);
    }

    fn cancel_fullscreen_waiters(&self) {
        let waiters = std::mem::take(&mut *self.ivars().fullscreen_exit_waiters.borrow_mut());
        let settle_timers =
            std::mem::take(&mut *self.ivars().fullscreen_settle_timers.borrow_mut());
        for waiter in waiters {
            waiter.fallback_timer.invalidate();
        }
        for timer in settle_timers {
            timer.invalidate();
        }
    }

    fn take_last_failed_url(&self) -> Option<String> {
        self.ivars().last_failed_url.borrow_mut().take()
    }

    fn clear_last_failed_url(&self) {
        *self.ivars().last_failed_url.borrow_mut() = None;
    }
}

fn dialog_origin_title(frame: &WKFrameInfo) -> String {
    // SAFETY: Reading `WKFrameInfo.securityOrigin.host` on the main thread.
    let host = unsafe { frame.securityOrigin().host() }.to_string();
    if host.is_empty() {
        "DrieIce".to_string()
    } else {
        format!("{host} says")
    }
}

fn is_navigable_new_tab_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !lower.starts_with("javascript:") && lower != "about:blank"
}

fn response_has_attachment_disposition(response: &NSURLResponse) -> bool {
    let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() else {
        return false;
    };
    let headers = http.allHeaderFields();
    let keys = headers.allKeys();
    let count = keys.count();
    for idx in 0..count {
        let key = keys.objectAtIndex(idx);
        let Some(key_str) = key.downcast_ref::<NSString>() else {
            continue;
        };
        if key_str.to_string().eq_ignore_ascii_case("content-disposition") {
            if let Some(val) = headers.objectForKey(&key) {
                if let Some(val_str) = val.downcast_ref::<NSString>() {
                    let trimmed = val_str.to_string();
                    let head = trimmed.trim().to_ascii_lowercase();
                    if head.starts_with("attachment") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn supports_native_page_mute(web_view: &WKWebView) -> bool {
    web_view.respondsToSelector(sel!(_setPageMuted:))
}

/// Owns a live `WKWebView`, its per-tab `WKUserContentController`, and its
/// KVO/delegate/script-handler bridge. Guarantees safe, idempotent teardown before
/// drop so AppKit/WebKit never raise `NSInternalInconsistencyException` or leak cycles.
pub struct WebViewHost {
    web_view: Retained<WKWebView>,
    user_content_controller: Retained<WKUserContentController>,
    bridge: Retained<WebViewBridge>,
    developer_extras_enabled: Cell<bool>,
    muted: Cell<bool>,
    torn_down: Cell<bool>,
}

impl WebViewHost {
    pub fn new(
        mtm: MainThreadMarker,
        tab_id: TabId,
        ephemeral: bool,
        rule_list: Option<&WKContentRuleList>,
        scheme_handler: Option<&DrieIceSchemeHandler>,
        on_event: impl Fn(TabId, WebViewEvent) + 'static,
    ) -> Self {
        let bridge = WebViewBridge::new(mtm, tab_id, Rc::new(on_event));

        // SAFETY: All WebKit configuration and `WKWebView` construction runs on the main thread
        // as guaranteed by `mtm: MainThreadMarker`.
        let (web_view, user_content_controller) = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            let ucc = WKUserContentController::new(mtm);
            if let Some(rules) = rule_list {
                ucc.addContentRuleList(rules);
            }

            let script_handler: &ProtocolObject<dyn WKScriptMessageHandler> =
                ProtocolObject::from_ref(&*bridge);
            let handler_name = NSString::from_str(SCRIPT_HANDLER_NAME);
            ucc.addScriptMessageHandler_name(script_handler, &handler_name);

            let client_handler_name = NSString::from_str(SCRIPT_CLIENT_HANDLER_NAME);
            let client_world = WKContentWorld::defaultClientWorld(mtm);
            ucc.addScriptMessageHandler_contentWorld_name(
                script_handler,
                &client_world,
                &client_handler_name,
            );
            config.setUserContentController(&ucc);

            if let Some(handler) = scheme_handler {
                let scheme_obj: &ProtocolObject<dyn WKURLSchemeHandler> =
                    ProtocolObject::from_ref(handler);
                let scheme_name = NSString::from_str(INTERNAL_SCHEME);
                config.setURLSchemeHandler_forURLScheme(Some(scheme_obj), &scheme_name);
            }

            let data_store = if ephemeral {
                WKWebsiteDataStore::nonPersistentDataStore(mtm)
            } else {
                WKWebsiteDataStore::defaultDataStore(mtm)
            };
            config.setWebsiteDataStore(&data_store);

            let prefs = config.preferences();
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            prefs.setElementFullscreenEnabled(true);
            prefs.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::Throttle);

            let safari_ua_suffix = NSString::from_str("Version/18.0 Safari/605.1.15");
            config.setApplicationNameForUserAgent(Some(&safari_ua_suffix));

            let web_view =
                WKWebView::initWithFrame_configuration(mtm.alloc(), CGRect::ZERO, &config);
            web_view.setAllowsBackForwardNavigationGestures(true);
            web_view.setAllowsMagnification(true);

            (web_view, ucc)
        };

        // SAFETY: `bridge` conforms to `WKNavigationDelegate` and `WKUIDelegate` (stored weakly
        // by `WKWebView`), and all KVO registrations are paired with exact removals in `teardown`.
        unsafe {
            let nav_delegate = ProtocolObject::from_ref(&*bridge);
            let ui_delegate = ProtocolObject::from_ref(&*bridge);
            web_view.setNavigationDelegate(Some(nav_delegate));
            web_view.setUIDelegate(Some(ui_delegate));

            let observer: &NSObject = &bridge;
            let observed: &NSObject = &web_view;
            for key_path in KVO_KEY_PATHS {
                let ns_key = NSString::from_str(key_path);
                observed.addObserver_forKeyPath_options_context(
                    observer,
                    &ns_key,
                    NSKeyValueObservingOptions::New,
                    kvo_context(),
                );
            }
        }

        Self {
            web_view,
            user_content_controller,
            bridge,
            developer_extras_enabled: Cell::new(false),
            muted: Cell::new(false),
            torn_down: Cell::new(false),
        }
    }

    pub fn web_view(&self) -> &WKWebView {
        &self.web_view
    }

    /// Returns `true` when this `WKWebView` is entering, actively in, or exiting
    /// HTML5 Element Fullscreen (where WebKit presents its fullscreen window/backdrop).
    pub fn is_in_fullscreen(&self) -> bool {
        if self.torn_down.get() {
            return false;
        }
        // SAFETY: Reading `WKWebView.fullscreenState` on the main thread.
        unsafe { self.web_view.fullscreenState() != WKFullscreenState::NotInFullscreen }
    }

    /// Exits HTML5 Element Fullscreen / media fullscreen before running `on_done`.
    ///
    /// - If not in fullscreen, invokes `on_done()` **synchronously with zero delay**.
    /// - If in fullscreen, triggers DOM/video fullscreen exit AND
    ///   `closeAllMediaPresentationsWithCompletionHandler:`, waits for WebKit's
    ///   `fullscreenState` KVO transition to `NotInFullscreen` (backed by a 1.2s
    ///   `NSTimer` safety fallback), defers the post-KVO handoff by one short
    ///   runloop turn (`50ms`) so WebKit finishes `[CATransaction commit]` and
    ///   `_webViewPlaceholder` teardown cleanly, and guarantees `on_done` runs
    ///   **exactly once**.
    pub fn exit_fullscreen_then(&self, on_done: impl FnOnce() + 'static) {
        if self.torn_down.get() || !self.is_in_fullscreen() {
            on_done();
            return;
        }

        let mtm = self.web_view.mtm();
        let fired = Rc::new(Cell::new(false));
        let callback: Rc<RefCell<Option<OnceCallback>>> =
            Rc::new(RefCell::new(Some(Box::new(on_done))));
        let weak_bridge = Weak::from_retained(&self.bridge);

        let make_trigger = |defer_settle: bool| {
            let fired = Rc::clone(&fired);
            let callback = Rc::clone(&callback);
            let weak_bridge = weak_bridge.clone();
            move || {
                let Some(bridge) = weak_bridge.load().filter(|b| b.is_active()) else {
                    return;
                };
                if fired.replace(true) {
                    return;
                }
                if let Some(cb) = callback.borrow_mut().take() {
                    if defer_settle {
                        // WebKit fires `fullscreenState` KVO to `NotInFullscreen` synchronously
                        // inside its exit `CATransaction` before removing `_webViewPlaceholder`.
                        // Yield one short runloop turn so WebKit finishes committing and tearing
                        // down its placeholder before the caller switches or hides the tab.
                        let weak_bridge_cb = weak_bridge.clone();
                        let timer = OneShotTimerTarget::schedule(
                            mtm,
                            FULLSCREEN_EXIT_SETTLE_DELAY_SECS,
                            move || {
                                if weak_bridge_cb.load().is_some_and(|b| b.is_active()) {
                                    cb();
                                }
                            },
                        );
                        bridge.push_fullscreen_settle_timer(timer);
                    } else {
                        cb();
                    }
                }
            }
        };

        let trigger_kvo = make_trigger(true);
        let trigger_media = make_trigger(true);
        let trigger_timeout = make_trigger(false);

        let fallback_timer = OneShotTimerTarget::schedule(
            mtm,
            FULLSCREEN_EXIT_TIMEOUT_SECS,
            trigger_timeout,
        );
        self.bridge
            .push_fullscreen_waiter(Box::new(trigger_kvo), fallback_timer);

        // 1. Exit DOM / `<video>` fullscreen via JavaScript so WebKit dismisses its
        //    fullscreen window and moves `WKWebView` back into the app hierarchy.
        self.evaluate_js(EXIT_FULLSCREEN_JS);

        // 2. Also close any native media/PiP fullscreen presentation. Only fire early
        //    if WebKit has already reached `NotInFullscreen`; otherwise let KVO finish.
        let weak_wv = Weak::from_retained(&self.web_view);
        let weak_bridge_media = weak_bridge;
        let completion = RcBlock::new(move || {
            if !weak_bridge_media.load().is_some_and(|b| b.is_active()) {
                return;
            }
            let exited = weak_wv
                .load()
                .map(|wv| {
                    // SAFETY: Reading `WKWebView.fullscreenState` on the main thread.
                    unsafe { wv.fullscreenState() == WKFullscreenState::NotInFullscreen }
                })
                .unwrap_or(false);
            if exited {
                trigger_media();
            }
        });
        // SAFETY: Main-thread media presentation dismissal with valid heap block.
        unsafe {
            self.web_view
                .closeAllMediaPresentationsWithCompletionHandler(Some(&completion));
        }
    }

    pub fn load_url(&self, url: &str) {
        self.bridge.clear_last_failed_url();
        let ns_str = NSString::from_str(url);
        let ns_url = NSURL::URLWithString(&ns_str)
            .or_else(|| NSURL::URLWithString_encodingInvalidCharacters(&ns_str, true));
        if let Some(ns_url) = ns_url {
            let request = NSURLRequest::requestWithURL(&ns_url);
            // SAFETY: Valid `NSURLRequest` on main thread.
            unsafe {
                let _ = self.web_view.loadRequest(&request);
            }
        }
    }

    /// Evaluates JavaScript in the page's main world (used for live theme/state sync on `drieice://` folios).
    pub fn evaluate_js(&self, script: &str) {
        if self.torn_down.get() {
            return;
        }
        let ns_script = NSString::from_str(script);
        // SAFETY: Main-thread JavaScript evaluation with no completion handler.
        unsafe {
            self.web_view
                .evaluateJavaScript_completionHandler(&ns_script, None);
        }
    }

    /// Evaluates JavaScript in WebKit's isolated `WKContentWorld::defaultClientWorld` so
    /// untrusted page scripts cannot tamper with or observe DrieIce helpers (Reader Mode,
    /// Link Hints, DOM mute fallback).
    pub fn evaluate_js_in_client_world(&self, script: &str) {
        if self.torn_down.get() {
            return;
        }
        let mtm = self.web_view.mtm();
        let ns_script = NSString::from_str(script);
        // SAFETY: Main-thread JavaScript evaluation in `defaultClientWorld` with no completion handler.
        unsafe {
            let client_world = WKContentWorld::defaultClientWorld(mtm);
            self.web_view
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &ns_script,
                    None,
                    &client_world,
                    None,
                );
        }
    }

    /// Loads an HTML document directly with a custom `base_url` (e.g. `drieice://reader`).
    pub fn load_html_string(&self, html: &str, base_url: &str) {
        if self.torn_down.get() {
            return;
        }
        self.bridge.clear_last_failed_url();
        let ns_html = NSString::from_str(html);
        let ns_base = if base_url.is_empty() {
            None
        } else {
            NSURL::URLWithString(&NSString::from_str(base_url))
        };
        // SAFETY: Main-thread `WKWebView::loadHTMLString:baseURL:`.
        unsafe {
            let _ = self
                .web_view
                .loadHTMLString_baseURL(&ns_html, ns_base.as_deref());
        }
    }

    /// Queries WebKit for whether this web view currently has active media playback
    /// (`WKMediaPlaybackState::Playing`), invoking `on_result` on the main thread.
    pub fn request_media_playback_state(&self, on_result: impl FnOnce(bool) + 'static) {
        if self.torn_down.get() {
            on_result(false);
            return;
        }
        let callback = RefCell::new(Some(on_result));
        let block = RcBlock::new(move |state: WKMediaPlaybackState| {
            if let Some(cb) = callback.borrow_mut().take() {
                cb(state == WKMediaPlaybackState::Playing);
            }
        });
        // SAFETY: Main-thread `WKWebView::requestMediaPlaybackStateWithCompletionHandler:`
        // with heap-allocated `RcBlock`.
        unsafe {
            self.web_view
                .requestMediaPlaybackStateWithCompletionHandler(&block);
        }
    }

    /// Returns whether this tab is currently muted.
    pub fn is_muted(&self) -> bool {
        self.muted.get()
    }

    /// Mutes or unmutes audio output for this `WKWebView`.
    ///
    /// Uses WebKit's native `_setPageMuted:` selector (`_WKMediaMutedStateAudioMuted = 1`)
    /// when available so HTML5 media, Web Audio API, and cross-origin iframes are silenced
    /// at the OS audio sink; otherwise falls back to all-frames `defaultClientWorld` DOM
    /// muting with a `MutationObserver` and `WKUserScript` re-application on navigation.
    pub fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.bridge.set_muted(muted);
        if self.torn_down.get() {
            return;
        }

        if supports_native_page_mute(&self.web_view) {
            // SAFETY: Guarded by `respondsToSelector(sel!(_setPageMuted:))`.
            // `_WKMediaMutedStateAudioMuted = 1`, `_WKMediaMutedStateNone = 0`.
            unsafe {
                let state: usize = if muted { 1 } else { 0 };
                let _: () = msg_send![&*self.web_view, _setPageMuted: state];
            }
        } else {
            let mtm = self.web_view.mtm();
            // SAFETY: Main-thread `WKUserContentController` user script mutation in `defaultClientWorld`.
            unsafe {
                self.user_content_controller.removeAllUserScripts();
                if muted {
                    let src = NSString::from_str(DOM_MUTE_FALLBACK_ON_JS);
                    let client_world = WKContentWorld::defaultClientWorld(mtm);
                    let user_script =
                        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                            mtm.alloc(),
                            &src,
                            WKUserScriptInjectionTime::AtDocumentEnd,
                            false,
                            &client_world,
                        );
                    self.user_content_controller.addUserScript(&user_script);
                }
            }
            if muted {
                self.evaluate_js_in_client_world(DOM_MUTE_FALLBACK_ON_JS);
            } else {
                self.evaluate_js_in_client_world(DOM_MUTE_FALLBACK_OFF_JS);
            }
        }
    }

    pub fn go_back(&self) {
        // SAFETY: Main-thread `WKWebView` navigation call.
        unsafe {
            let _ = self.web_view.goBack();
        }
    }

    pub fn go_forward(&self) {
        // SAFETY: Main-thread `WKWebView` navigation call.
        unsafe {
            let _ = self.web_view.goForward();
        }
    }

    pub fn reload(&self) {
        if let Some(failed_url) = self.bridge.take_last_failed_url() {
            self.load_url(&failed_url);
            return;
        }
        // SAFETY: Main-thread `WKWebView` navigation call.
        unsafe {
            let _ = self.web_view.reload();
        }
    }

    pub fn reload_from_origin(&self) {
        if let Some(failed_url) = self.bridge.take_last_failed_url() {
            self.load_url(&failed_url);
            return;
        }
        // SAFETY: Main-thread `WKWebView` navigation call.
        unsafe {
            let _ = self.web_view.reloadFromOrigin();
        }
    }

    pub fn page_zoom(&self) -> f64 {
        // SAFETY: Main-thread `WKWebView` property read.
        unsafe { self.web_view.pageZoom() }
    }

    pub fn set_page_zoom(&self, zoom: f64) {
        let clamped = zoom.clamp(0.25, 5.0);
        // SAFETY: Main-thread `WKWebView` property write.
        unsafe {
            self.web_view.setPageZoom(clamped);
        }
    }

    /// Replaces the active content blocker rule list on this tab's user content controller.
    /// Pass `None` to disable content blocking for this tab.
    pub fn set_content_rule_list(&self, rule_list: Option<&WKContentRuleList>) {
        // SAFETY: Main-thread `WKUserContentController` mutation.
        unsafe {
            self.user_content_controller.removeAllContentRuleLists();
            if let Some(rules) = rule_list {
                self.user_content_controller.addContentRuleList(rules);
            }
        }
    }

    pub fn find_string(&self, query: &str, backwards: bool) {
        if query.is_empty() {
            self.clear_find();
            return;
        }

        let mtm = self.web_view.mtm();
        let ns_query = NSString::from_str(query);
        let completion = RcBlock::new(|_result: NonNull<WKFindResult>| {});

        // SAFETY: Main-thread `WKWebView::findString:withConfiguration:completionHandler:`.
        unsafe {
            let config = WKFindConfiguration::new(mtm);
            config.setBackwards(backwards);
            config.setCaseSensitive(false);
            config.setWraps(true);
            self.web_view
                .findString_withConfiguration_completionHandler(
                    &ns_query,
                    Some(&config),
                    &completion,
                );
        }
    }

    pub fn clear_find(&self) {
        self.evaluate_js("if (window.getSelection) { window.getSelection().removeAllRanges(); }");
    }

    pub fn developer_extras(&self) -> bool {
        self.developer_extras_enabled.get()
    }

    pub fn set_developer_extras(&self, enabled: bool) {
        self.developer_extras_enabled.set(enabled);
        let key = NSString::from_str("developerExtrasEnabled");
        let val = NSNumber::numberWithBool(enabled);

        // SAFETY: `setInspectable` is public macOS 13.3+ API and `"developerExtrasEnabled"` is
        // WebKit's standard KVC preference enabling the context-menu Web Inspector.
        unsafe {
            self.web_view.setInspectable(enabled);
            let prefs = self.web_view.configuration().preferences();
            let prefs_obj: &NSObject = &prefs;
            prefs_obj.setValue_forKey(Some(&val), &key);
        }
    }

    /// Captures WebKit's opaque `interactionState` (back/forward list + scroll/session state)
    /// so the `WKWebView` can be torn down and later rehydrated losslessly.
    pub fn snapshot_interaction_state(&self) -> Option<Retained<AnyObject>> {
        // SAFETY: Reading `WKWebView.interactionState` on the main thread.
        unsafe { self.web_view.interactionState() }
    }

    /// Restores a previously captured `interactionState` into a freshly created `WKWebView`.
    pub fn restore_interaction_state(&self, state: &AnyObject) {
        // SAFETY: `state` was produced by `WKWebView::interactionState`.
        unsafe {
            self.web_view.setInteractionState(Some(state));
        }
    }

    pub fn can_go_back(&self) -> bool {
        // SAFETY: Main-thread `WKWebView` property read.
        unsafe { self.web_view.canGoBack() }
    }

    pub fn can_go_forward(&self) -> bool {
        // SAFETY: Main-thread `WKWebView` property read.
        unsafe { self.web_view.canGoForward() }
    }

    pub fn estimated_progress(&self) -> f64 {
        // SAFETY: Main-thread `WKWebView` property read.
        unsafe { self.web_view.estimatedProgress() }
    }

    pub fn is_loading(&self) -> bool {
        // SAFETY: Main-thread `WKWebView` property read.
        unsafe { self.web_view.isLoading() }
    }

    /// Explicitly unregisters all KVO observers, removes the `WKScriptMessageHandler`,
    /// exits any active fullscreen/media presentations, clears delegates, stops loading,
    /// and removes the `WKWebView` from its superview. Idempotent and also enforced by `Drop`.
    pub fn teardown(&self) {
        if self.torn_down.get() {
            return;
        }
        let was_fullscreen = self.is_in_fullscreen();
        self.torn_down.set(true);
        self.bridge.deactivate();
        self.bridge.cancel_fullscreen_waiters();

        // SAFETY:
        // - If the web view was still in HTML5 fullscreen (e.g. direct teardown on quit/close),
        //   proactively dismiss DOM & media fullscreen presentations before detaching.
        // - Every key path registered in `new()` with `kvo_context()` is removed exactly once
        //   before `web_view` or `bridge` can deallocate.
        // - Removing script message handler `"drieice"` breaks `WKUserContentController`'s strong
        //   reference to `bridge`.
        // - Weak delegates are cleared, loading/media are halted, and the view is detached from
        //   AppKit's view hierarchy on the main thread.
        unsafe {
            if was_fullscreen {
                let ns_script = NSString::from_str(EXIT_FULLSCREEN_JS);
                self.web_view
                    .evaluateJavaScript_completionHandler(&ns_script, None);
            }
            self.web_view
                .closeAllMediaPresentationsWithCompletionHandler(None);
            self.web_view.pauseAllMediaPlaybackWithCompletionHandler(None);
            self.web_view.stopLoading();

            let observer: &NSObject = &self.bridge;
            let observed: &NSObject = &self.web_view;
            for key_path in KVO_KEY_PATHS {
                let ns_key = NSString::from_str(key_path);
                observed.removeObserver_forKeyPath_context(observer, &ns_key, kvo_context());
            }

            let mtm = self.web_view.mtm();
            let handler_name = NSString::from_str(SCRIPT_HANDLER_NAME);
            self.user_content_controller
                .removeScriptMessageHandlerForName(&handler_name);
            let client_handler_name = NSString::from_str(SCRIPT_CLIENT_HANDLER_NAME);
            let client_world = WKContentWorld::defaultClientWorld(mtm);
            self.user_content_controller
                .removeScriptMessageHandlerForName_contentWorld(
                    &client_handler_name,
                    &client_world,
                );
            self.user_content_controller.removeAllUserScripts();
            self.user_content_controller.removeAllContentRuleLists();

            self.web_view.setNavigationDelegate(None);
            self.web_view.setUIDelegate(None);
            self.web_view.removeFromSuperview();
        }
    }
}

impl Drop for WebViewHost {
    fn drop(&mut self) {
        self.teardown();
    }
}

fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_error_folio(failing_url: &str, description: &str, domain: &str, code: isize) -> String {
    let safe_url = html_escape(failing_url);
    let safe_desc = html_escape(description);
    let safe_domain = html_escape(domain);
    let display_url = if safe_url.is_empty() {
        "UNKNOWN ENDPOINT"
    } else {
        &safe_url
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="parchment">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ERR // Transmission Interrupted — DrieIce</title>
<style>
  :root, html[data-theme="parchment"] {{
    --bg: #F7F5F0;
    --paper: #FFFFFF;
    --ink: #0A0A0A;
    --muted: #5A5852;
    --rule: #0A0A0A;
    --hairline: #C8C3B8;
    --cobalt: #0022FF;
    --plate-filter: grayscale(100%) contrast(1.4);
    --plate-blend: multiply;
  }}
  html[data-theme="obsidian"] {{
    --bg: #08080A;
    --paper: #101014;
    --ink: #F5F3EE;
    --muted: #84848E;
    --rule: #3A3A44;
    --hairline: #24242C;
    --cobalt: #3847FF;
    --plate-filter: grayscale(100%) invert(1) contrast(1.4);
    --plate-blend: screen;
  }}
  * {{ box-sizing: border-box; border-radius: 0 !important; box-shadow: none !important; }}
  html, body {{
    margin: 0; padding: 0; min-height: 100vh;
    background: var(--bg); color: var(--ink);
    font-family: "Inter", -apple-system, "Helvetica Neue", sans-serif;
  }}
  .folio {{
    min-height: 100vh;
    display: grid;
    grid-template-rows: auto 1fr auto;
    border-top: 1px solid var(--rule);
  }}
  .masthead {{
    display: flex; justify-content: space-between; align-items: center;
    padding: 12px 24px; border-bottom: 1px solid var(--rule);
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 11px; letter-spacing: 0.1em; text-transform: uppercase;
  }}
  .tag-err {{ color: var(--cobalt); font-weight: 600; }}
  .split {{
    display: grid; grid-template-columns: 1.35fr 1fr;
  }}
  .left {{
    padding: 48px 40px; border-right: 1px solid var(--rule);
    display: flex; flex-direction: column; justify-content: space-between; gap: 32px;
  }}
  .eyebrow {{
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 11px; letter-spacing: 0.12em; text-transform: uppercase;
    color: var(--cobalt); margin: 0 0 16px 0;
  }}
  h1 {{
    font-family: "Instrument Serif", "Bodoni 72", "Didot", Georgia, serif;
    font-weight: 400; font-size: clamp(44px, 6vw, 76px);
    line-height: 0.94; letter-spacing: -0.025em; margin: 0 0 24px 0;
  }}
  h1 em {{ font-style: italic; color: var(--cobalt); }}
  .ledger {{
    border-top: 1px solid var(--rule);
    border-bottom: 1px solid var(--hairline);
    padding: 16px 0; margin: 0 0 28px 0;
  }}
  .row {{
    display: grid; grid-template-columns: 130px 1fr; gap: 12px;
    padding: 6px 0; font-size: 13px;
  }}
  .label {{
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase;
    color: var(--muted);
  }}
  .value {{
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 12px; word-break: break-all;
  }}
  .actions {{ display: flex; flex-wrap: wrap; gap: 12px; }}
  button {{
    cursor: pointer; padding: 12px 22px;
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 12px; letter-spacing: 0.1em; text-transform: uppercase;
    border: 1px solid var(--rule); background: var(--paper); color: var(--ink);
  }}
  button.primary {{
    background: var(--cobalt); border-color: var(--cobalt); color: #FFFFFF;
  }}
  button:hover {{ opacity: 0.9; }}
  .right {{
    position: relative; background: var(--bg);
    display: flex; align-items: center; justify-content: center;
    padding: 32px; overflow: hidden;
  }}
  .plate {{
    max-width: 100%; max-height: 440px; object-fit: contain;
    filter: var(--plate-filter); mix-blend-mode: var(--plate-blend);
  }}
  .foot {{
    padding: 10px 24px; border-top: 1px solid var(--hairline);
    font-family: "JetBrains Mono", "SF Mono", "Menlo", monospace;
    font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase;
    color: var(--muted); display: flex; justify-content: space-between;
  }}
  @media (max-width: 760px) {{
    .split {{ grid-template-columns: 1fr; }}
    .left {{ border-right: none; border-bottom: 1px solid var(--rule); }}
  }}
</style>
</head>
<body>
<div class="folio">
  <header class="masthead">
    <span class="tag-err">ERR // TRANSMISSION INTERRUPTED</span>
    <span>CODE {code}</span>
  </header>
  <main class="split">
    <section class="left">
      <div>
        <p class="eyebrow">WEBKIT PROVISIONAL NAVIGATION FAULT</p>
        <h1>Signal <em>lost</em> in transit.</h1>
        <div class="ledger">
          <div class="row"><span class="label">ENDPOINT</span><span class="value">{display_url}</span></div>
          <div class="row"><span class="label">DIAGNOSTIC</span><span class="value">{safe_desc}</span></div>
          <div class="row"><span class="label">DOMAIN</span><span class="value">{safe_domain} ({code})</span></div>
        </div>
        <div class="actions">
          <button id="retry-btn" class="primary" type="button" data-url="{safe_url}">[ RETRY &#8617; ]</button>
          <button id="home-btn" type="button">[ NEW TAB FOLIO ]</button>
        </div>
      </div>
    </section>
    <aside class="right">
      <img class="plate" src="/assets/art/astro-plate.jpg" alt="Celestial diagram plate">
    </aside>
  </main>
  <footer class="foot">
    <span>DRIEICE // NATIVE WEBKIT ENGINE</span>
    <span>PRESS &#8984;L TO ENTER NEW ADDRESS</span>
  </footer>
</div>
<script>
  (function () {{
    window.__drieiceSetTheme = function (theme) {{
      if (theme === "obsidian" || theme === "parchment") {{
        document.documentElement.dataset.theme = theme;
      }}
    }};
    fetch("/api/state.json")
      .then(function (r) {{ return r.ok ? r.json() : null; }})
      .then(function (st) {{
        if (st && st.theme) window.__drieiceSetTheme(st.theme);
      }})
      .catch(function () {{}});

    var retryBtn = document.getElementById("retry-btn");
    var homeBtn = document.getElementById("home-btn");
    function post(payload) {{
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.drieice) {{
        window.webkit.messageHandlers.drieice.postMessage(JSON.stringify(payload));
        return true;
      }}
      return false;
    }}
    if (retryBtn) {{
      retryBtn.addEventListener("click", function () {{
        var target = retryBtn.getAttribute("data-url") || "";
        if (!target) return;
        if (!post({{ action: "navigate", input: target }})) {{
          window.location.href = target;
        }}
      }});
    }}
    if (homeBtn) {{
      homeBtn.addEventListener("click", function () {{
        if (!post({{ action: "navigate", input: "drieice://newtab" }})) {{
          window.location.href = "drieice://newtab";
        }}
      }});
    }}
  }})();
</script>
</body>
</html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_folio_escapes_html_and_url_injection() {
        let malicious_url = r#"https://evil.test/" onclick="alert(1)"><script>x</script>"#;
        let malicious_desc = "<img src=x onerror=alert(2)> & 'quote'";
        let html = render_error_folio(malicious_url, malicious_desc, "NSURLErrorDomain", -1003);

        assert!(!html.contains("<script>x</script>"));
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(html.contains("&quot; onclick=&quot;alert(1)&quot;"));
        assert!(html.contains("ERR // TRANSMISSION INTERRUPTED"));
        assert!(html.contains("/assets/art/astro-plate.jpg"));
        assert!(!html.contains("window.location.reload"));
    }

    #[test]
    fn filters_non_navigable_new_tab_urls() {
        assert!(is_navigable_new_tab_url("https://example.com"));
        assert!(is_navigable_new_tab_url("drieice://system"));
        assert!(!is_navigable_new_tab_url(""));
        assert!(!is_navigable_new_tab_url("   "));
        assert!(!is_navigable_new_tab_url("about:blank"));
        assert!(!is_navigable_new_tab_url("javascript:void(0)"));
        assert!(!is_navigable_new_tab_url("JAVASCRIPT:alert(1)"));
    }
}
