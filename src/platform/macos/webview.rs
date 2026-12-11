use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEventModifierFlags, NSWorkspace};
use objc2_core_foundation::CGRect;
use objc2_foundation::{
    NSDictionary, NSKeyValueChangeKey, NSKeyValueObservingOptions, NSNumber, NSObject,
    NSObjectNSKeyValueCoding, NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSString,
    NSURLRequest, NSURL,
};
use objc2_web_kit::{
    WKContentRuleList, WKFindConfiguration, WKFindResult, WKInactiveSchedulingPolicy,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType,
    WKUIDelegate, WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
    WKWindowFeatures,
};

use crate::core::tabs::TabId;

const KVO_KEY_PATHS: &[&str] = &[
    "title",
    "URL",
    "estimatedProgress",
    "loading",
    "canGoBack",
    "canGoForward",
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
}

struct WebViewBridgeIvars {
    tab_id: TabId,
    on_event: Rc<dyn Fn(TabId, WebViewEvent)>,
    active: Cell<bool>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `WebViewBridge` does not implement `Drop` and holds no strong reference to `WKWebView`,
    //   preventing retain cycles.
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
                    if !url.is_empty() {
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
                _ => {}
            }
        }
    }

    unsafe impl NSObjectProtocol for WebViewBridge {}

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
                        "mailto" | "tel" | "sms" | "facetime" | "facetime-audio"
                    ) {
                        NSWorkspace::sharedWorkspace().openURL(ns_url);
                        decision_handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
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
                        .filter(|s| !s.is_empty())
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

                if let Some(url) = url_str.filter(|s| !s.is_empty()) {
                    self.emit(WebViewEvent::WindowOpen { url });
                }
            }

            None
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
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `WebViewBridge`.
        unsafe { msg_send![super(this), init] }
    }

    fn emit(&self, event: WebViewEvent) {
        if self.ivars().active.get() {
            (self.ivars().on_event)(self.ivars().tab_id, event);
        }
    }

    fn deactivate(&self) {
        self.ivars().active.set(false);
    }
}

/// Owns a live `WKWebView`, its per-tab `WKUserContentController`, and its
/// KVO/delegate bridge. Guarantees safe, idempotent teardown before drop so
/// AppKit/WebKit never raise `NSInternalInconsistencyException` or leak cycles.
pub struct WebViewHost {
    web_view: Retained<WKWebView>,
    user_content_controller: Retained<WKUserContentController>,
    bridge: Retained<WebViewBridge>,
    developer_extras_enabled: Cell<bool>,
    torn_down: bool,
}

impl WebViewHost {
    pub fn new(
        mtm: MainThreadMarker,
        tab_id: TabId,
        ephemeral: bool,
        rule_list: Option<&WKContentRuleList>,
        on_event: impl Fn(TabId, WebViewEvent) + 'static,
    ) -> Self {
        // SAFETY: All WebKit configuration and `WKWebView` construction runs on the main thread
        // as guaranteed by `mtm: MainThreadMarker`.
        let (web_view, user_content_controller) = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            let ucc = WKUserContentController::new(mtm);
            if let Some(rules) = rule_list {
                ucc.addContentRuleList(rules);
            }
            config.setUserContentController(&ucc);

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

        let bridge = WebViewBridge::new(mtm, tab_id, Rc::new(on_event));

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
            torn_down: false,
        }
    }

    pub fn web_view(&self) -> &WKWebView {
        &self.web_view
    }

    pub fn load_url(&self, url: &str) {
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
        // SAFETY: Main-thread `WKWebView` navigation call.
        unsafe {
            let _ = self.web_view.reload();
        }
    }

    pub fn reload_from_origin(&self) {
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
        let script = NSString::from_str(
            "if (window.getSelection) { window.getSelection().removeAllRanges(); }",
        );
        // SAFETY: Main-thread JavaScript evaluation with no completion handler.
        unsafe {
            self.web_view
                .evaluateJavaScript_completionHandler(&script, None);
        }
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

    /// Explicitly unregisters all KVO observers, clears delegates, stops loading and media,
    /// and removes the `WKWebView` from its superview. Idempotent and also enforced by `Drop`.
    pub fn teardown(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        self.bridge.deactivate();

        // SAFETY:
        // - Every key path registered in `new()` with `kvo_context()` is removed exactly once
        //   before `web_view` or `bridge` can deallocate.
        // - Weak delegates are cleared, loading/media are halted, and the view is detached from
        //   AppKit's view hierarchy on the main thread.
        unsafe {
            let observer: &NSObject = &self.bridge;
            let observed: &NSObject = &self.web_view;
            for key_path in KVO_KEY_PATHS {
                let ns_key = NSString::from_str(key_path);
                observed.removeObserver_forKeyPath_context(observer, &ns_key, kvo_context());
            }

            self.web_view.setNavigationDelegate(None);
            self.web_view.setUIDelegate(None);
            self.web_view.stopLoading();
            self.web_view.pauseAllMediaPlaybackWithCompletionHandler(None);
            self.web_view
                .closeAllMediaPresentationsWithCompletionHandler(None);
            self.user_content_controller.removeAllContentRuleLists();
            self.web_view.removeFromSuperview();
        }
    }
}

impl Drop for WebViewHost {
    fn drop(&mut self) {
        self.teardown();
    }
}
