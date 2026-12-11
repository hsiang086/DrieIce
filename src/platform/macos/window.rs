use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSBezelStyle, NSBox, NSBoxType,
    NSButton, NSColor, NSControl, NSControlTextEditingDelegate, NSEvent, NSEventMask,
    NSEventModifierFlags, NSFocusRingType, NSFont, NSFontDescriptorSymbolicTraits,
    NSFontWeightLight, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold,
    NSLineBreakMode, NSTextAlignment, NSTextField, NSTextFieldDelegate, NSTextView,
    NSTitlePosition, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility, NSTitlebarSeparatorStyle,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer,
};
use objc2_web_kit::WKContentRuleList;

use crate::core::blocker::compile_rules_json;
use crate::core::config::{blocklist_path, BrowserConfig};
use crate::core::keymap::{Command, PALETTE_COMMANDS};
use crate::core::omnibar::{display_url, resolve_input};
use crate::core::tabs::{TabId, TabLifecycle, TabManager};
use crate::platform::macos::blocker_bridge::load_or_compile_rules;
use crate::platform::macos::memory::MemorySweeper;
use crate::platform::macos::webview::{WebViewEvent, WebViewHost};

const TOP_BAR_HEIGHT: f64 = 38.0;
const TAB_STRIP_HEIGHT: f64 = 28.0;
const TRAFFIC_LIGHT_INSET: f64 = 76.0;
const PROGRESS_BAR_HEIGHT: f64 = 2.0;
const SWEEP_INTERVAL_SECS: f64 = 15.0;
const STATUS_TOAST_SECS: f64 = 2.8;

const DEFAULT_WIN_WIDTH: f64 = 1200.0;
const DEFAULT_WIN_HEIGHT: f64 = 800.0;
const MIN_WIN_WIDTH: f64 = 640.0;
const MIN_WIN_HEIGHT: f64 = 440.0;

const FIND_BAR_WIDTH: f64 = 304.0;
const FIND_BAR_HEIGHT: f64 = 34.0;

const SWITCHER_WIDTH: f64 = 540.0;
const SWITCHER_INPUT_HEIGHT: f64 = 40.0;
const SWITCHER_ROW_HEIGHT: f64 = 34.0;
const SWITCHER_MAX_ROWS: usize = 8;

const TAG_OMNIBAR: isize = 1;
const TAG_FIND_FIELD: isize = 2;
const TAG_SWITCHER_FIELD: isize = 3;

const KEYCODE_TAB: u16 = 48;
const KEYCODE_ESCAPE: u16 = 53;
const KEYCODE_LEFT_ARROW: u16 = 123;
const KEYCODE_RIGHT_ARROW: u16 = 124;
const KEYCODE_EQUAL: u16 = 24;

const ZOOM_MIN: f64 = 0.5;
const ZOOM_MAX: f64 = 3.0;
const ZOOM_STEP: f64 = 0.1;

enum LiveOrSuspendedTab {
    Live(Rc<RefCell<WebViewHost>>),
    Suspended {
        interaction_state: Option<Retained<AnyObject>>,
    },
}

#[derive(Clone)]
enum SwitcherItem {
    Tab {
        id: TabId,
        title: String,
        subtitle: String,
        badge: String,
    },
    Action(Command),
}

struct UiHandles {
    window: Retained<NSWindow>,
    root_view: Retained<NSView>,

    // Top chrome bar
    top_bar: Retained<NSBox>,
    back_btn: Retained<NSButton>,
    forward_btn: Retained<NSButton>,
    omnibar_box: Retained<NSBox>,
    omnibar: Retained<NSTextField>,
    shield_btn: Retained<NSButton>,
    status_pill: Retained<NSBox>,
    status_label: Retained<NSTextField>,
    progress_bar: Retained<NSBox>,
    top_separator: Retained<NSBox>,

    // Slim tab strip
    tab_strip: Retained<NSBox>,
    tab_strip_separator: Retained<NSBox>,

    // Web content host
    web_container: Retained<NSView>,

    // Inline Find-in-Page overlay
    find_bar: Retained<NSBox>,
    find_field: Retained<NSTextField>,

    // Quick Switcher overlay
    switcher_container: Retained<NSBox>,
    switcher_blur: Retained<NSVisualEffectView>,
    switcher_field: Retained<NSTextField>,
    switcher_divider: Retained<NSBox>,
    switcher_list: Retained<NSView>,
}

struct BrowserState {
    config: BrowserConfig,
    tab_manager: TabManager,
    tabs: HashMap<TabId, LiveOrSuspendedTab>,
    rule_list: Option<Retained<WKContentRuleList>>,
    sweeper: Option<MemorySweeper>,
    key_monitor: Option<Retained<AnyObject>>,
    status_timer: Option<Retained<NSTimer>>,
    status_toast: Option<String>,

    zen_mode: bool,
    zen_omnibar_temp: bool,
    omnibar_editing: bool,

    find_visible: bool,
    switcher_visible: bool,
    switcher_items: Vec<SwitcherItem>,
    switcher_selected: usize,

    current_progress: f64,
    current_loading: bool,
    current_can_go_back: bool,
    current_can_go_forward: bool,

    tab_strip_subviews: Vec<Retained<NSView>>,
    switcher_row_subviews: Vec<Retained<NSView>>,
    is_torn_down: bool,
}

pub struct WindowDelegateIvars {
    controller: Weak<BrowserWindowController>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowDelegateIvars]
    struct WindowDelegateHandler;

    unsafe impl NSObjectProtocol for WindowDelegateHandler {}

    unsafe impl NSWindowDelegate for WindowDelegateHandler {
        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_views();
                ctrl.rebuild_tab_strip();
            }
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.teardown();
            }
        }
    }

    unsafe impl NSControlTextEditingDelegate for WindowDelegateHandler {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, notification: &NSNotification) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            let Some(obj) = notification.object() else {
                return;
            };
            let Some(control) = obj.downcast_ref::<NSControl>() else {
                return;
            };
            match control.tag() {
                TAG_FIND_FIELD => ctrl.on_find_text_changed(),
                TAG_SWITCHER_FIELD => ctrl.on_switcher_query_changed(),
                _ => {}
            }
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn control_text_did_end_editing(&self, notification: &NSNotification) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            let Some(obj) = notification.object() else {
                return;
            };
            let Some(control) = obj.downcast_ref::<NSControl>() else {
                return;
            };
            if control.tag() == TAG_OMNIBAR {
                ctrl.on_omnibar_end_editing();
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        unsafe fn control_text_view_do_command_by_selector(
            &self,
            control: &NSControl,
            _text_view: &NSTextView,
            command_selector: Sel,
        ) -> bool {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_text_field_command(control.tag(), command_selector)
            } else {
                false
            }
        }
    }

    unsafe impl NSTextFieldDelegate for WindowDelegateHandler {}

    impl WindowDelegateHandler {
        #[unsafe(method(onBack:))]
        fn on_back(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::Back);
            }
        }

        #[unsafe(method(onForward:))]
        fn on_forward(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::Forward);
            }
        }

        #[unsafe(method(onShield:))]
        fn on_shield(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::ToggleShield);
            }
        }

        #[unsafe(method(onNewTab:))]
        fn on_new_tab(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::NewTab);
            }
        }

        #[unsafe(method(onSelectTab:))]
        fn on_select_tab(&self, sender: Option<&AnyObject>) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            if let Some(btn) = sender.and_then(|s| s.downcast_ref::<NSControl>()) {
                let raw = btn.tag();
                if raw > 0 {
                    ctrl.activate_tab(TabId(raw as u64));
                }
            }
        }

        #[unsafe(method(onCloseTab:))]
        fn on_close_tab(&self, sender: Option<&AnyObject>) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            if let Some(btn) = sender.and_then(|s| s.downcast_ref::<NSControl>()) {
                let raw = btn.tag();
                if raw > 0 {
                    ctrl.close_tab(TabId(raw as u64));
                }
            }
        }

        #[unsafe(method(onFindPrev:))]
        fn on_find_prev(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.run_find(true);
            }
        }

        #[unsafe(method(onFindNext:))]
        fn on_find_next(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.run_find(false);
            }
        }

        #[unsafe(method(onFindClose:))]
        fn on_find_close(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.dismiss_find_bar();
            }
        }

        #[unsafe(method(onSwitcherRowClick:))]
        fn on_switcher_row_click(&self, sender: Option<&AnyObject>) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            if let Some(btn) = sender.and_then(|s| s.downcast_ref::<NSControl>()) {
                let idx = btn.tag();
                if idx >= 0 {
                    ctrl.execute_switcher_index(idx as usize);
                }
            }
        }
    }
);

impl WindowDelegateHandler {
    fn new(mtm: MainThreadMarker, controller: Weak<BrowserWindowController>) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(WindowDelegateIvars { controller });
        unsafe { objc2::msg_send![super(this), init] }
    }
}

/// Owns the native AppKit browser window, minimal chrome, tab strip, overlays, and tab lifecycle.
pub struct BrowserWindowController {
    mtm: MainThreadMarker,
    ui: UiHandles,
    delegate: Retained<WindowDelegateHandler>,
    state: RefCell<BrowserState>,
}

impl BrowserWindowController {
    pub fn new(mtm: MainThreadMarker, config: BrowserConfig) -> Rc<Self> {
        let controller = Rc::new_cyclic(|weak: &Weak<BrowserWindowController>| {
            let delegate = WindowDelegateHandler::new(mtm, weak.clone());
            let ui = build_ui(mtm, &delegate);
            let tab_manager = TabManager::from_config(&config);

            let state = BrowserState {
                config,
                tab_manager,
                tabs: HashMap::new(),
                rule_list: None,
                sweeper: None,
                key_monitor: None,
                status_timer: None,
                status_toast: None,
                zen_mode: false,
                zen_omnibar_temp: false,
                omnibar_editing: false,
                find_visible: false,
                switcher_visible: false,
                switcher_items: Vec::new(),
                switcher_selected: 0,
                current_progress: 0.0,
                current_loading: false,
                current_can_go_back: false,
                current_can_go_forward: false,
                tab_strip_subviews: Vec::new(),
                switcher_row_subviews: Vec::new(),
                is_torn_down: false,
            };

            Self {
                mtm,
                ui,
                delegate,
                state: RefCell::new(state),
            }
        });

        controller.install_key_monitor();
        controller.start_memory_sweeper();
        controller.start_content_blocker();

        // Open initial tab with configured homepage (or about:blank).
        let (homepage, ephemeral) = {
            let st = controller.state.borrow();
            (st.config.homepage.clone(), st.config.ephemeral_by_default)
        };
        controller.open_tab(&homepage, ephemeral, true);
        controller.layout_views();
        controller.sync_chrome_for_active_tab();

        controller
    }

    pub fn show(&self) {
        self.ui.window.makeKeyAndOrderFront(None);
    }

    /// Tears down timers, event monitors, delegates, and all live `WebViewHost` instances cleanly.
    pub fn teardown(&self) {
        let (sweeper, key_monitor, status_timer, live_hosts) = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.is_torn_down = true;
            let sweeper = st.sweeper.take();
            let key_monitor = st.key_monitor.take();
            let status_timer = st.status_timer.take();
            let mut live_hosts = Vec::new();
            for (_, tab) in st.tabs.drain() {
                if let LiveOrSuspendedTab::Live(host) = tab {
                    live_hosts.push(host);
                }
            }
            st.rule_list = None;
            st.tab_strip_subviews.clear();
            st.switcher_row_subviews.clear();
            (sweeper, key_monitor, status_timer, live_hosts)
        };

        if let Some(mut s) = sweeper {
            s.stop();
        }
        if let Some(timer) = status_timer {
            timer.invalidate();
        }
        if let Some(monitor) = key_monitor {
            unsafe {
                NSEvent::removeMonitor(&monitor);
            }
        }

        self.ui.window.setDelegate(None);
        unsafe {
            self.ui.omnibar.setDelegate(None);
            self.ui.find_field.setDelegate(None);
            self.ui.switcher_field.setDelegate(None);
        }

        for host in live_hosts {
            host.borrow_mut().teardown();
        }
    }

    /// Dispatches high-level keyboard/menu commands.
    pub fn handle_command(self: &Rc<Self>, cmd: Command) {
        if self.state.borrow().is_torn_down {
            return;
        }

        match cmd {
            Command::FocusOmnibar => {
                self.dismiss_switcher(false);
                self.focus_omnibar();
            }
            Command::NewTab => {
                self.dismiss_switcher(false);
                let (homepage, ephemeral) = {
                    let st = self.state.borrow();
                    (st.config.homepage.clone(), st.config.ephemeral_by_default)
                };
                self.open_tab(&homepage, ephemeral, true);
                self.focus_omnibar();
            }
            Command::NewPrivateTab => {
                self.dismiss_switcher(false);
                let homepage = self.state.borrow().config.homepage.clone();
                self.open_tab(&homepage, true, true);
                self.focus_omnibar();
            }
            Command::CloseTab => {
                let active_id = self.state.borrow().tab_manager.active_id();
                if let Some(id) = active_id {
                    self.close_tab(id);
                }
            }
            Command::ReopenClosedTab => {
                self.reopen_closed_tab();
            }
            Command::SwitchToTab(idx) => {
                let target = {
                    let st = self.state.borrow();
                    if idx >= 8 {
                        st.tab_manager.tabs().last().map(|t| t.id)
                    } else {
                        st.tab_manager.tabs().get(idx).map(|t| t.id)
                    }
                };
                if let Some(id) = target {
                    self.activate_tab(id);
                }
            }
            Command::NextTab => {
                let next_id = {
                    let st = self.state.borrow();
                    let len = st.tab_manager.len();
                    if len <= 1 {
                        None
                    } else {
                        let cur = st
                            .tab_manager
                            .active_id()
                            .and_then(|id| st.tab_manager.index_of(id))
                            .unwrap_or(0);
                        st.tab_manager.tabs().get((cur + 1) % len).map(|t| t.id)
                    }
                };
                if let Some(id) = next_id {
                    self.activate_tab(id);
                }
            }
            Command::PrevTab => {
                let prev_id = {
                    let st = self.state.borrow();
                    let len = st.tab_manager.len();
                    if len <= 1 {
                        None
                    } else {
                        let cur = st
                            .tab_manager
                            .active_id()
                            .and_then(|id| st.tab_manager.index_of(id))
                            .unwrap_or(0);
                        let prev_idx = (cur + len - 1) % len;
                        st.tab_manager.tabs().get(prev_idx).map(|t| t.id)
                    }
                };
                if let Some(id) = prev_id {
                    self.activate_tab(id);
                }
            }
            Command::Back => {
                if let Some(host) = self.active_live_host() {
                    host.borrow().go_back();
                }
            }
            Command::Forward => {
                if let Some(host) = self.active_live_host() {
                    host.borrow().go_forward();
                }
            }
            Command::Reload => {
                if let Some(host) = self.active_live_host() {
                    host.borrow().reload();
                }
            }
            Command::ReloadFromOrigin => {
                if let Some(host) = self.active_live_host() {
                    host.borrow().reload_from_origin();
                }
            }
            Command::FindInPage => {
                self.dismiss_switcher(false);
                self.show_find_bar();
            }
            Command::QuickSwitcher => {
                let visible = self.state.borrow().switcher_visible;
                if visible {
                    self.dismiss_switcher(true);
                } else {
                    self.show_switcher();
                }
            }
            Command::ZoomIn => {
                if let Some(host) = self.active_live_host() {
                    let cur = host.borrow().page_zoom();
                    let next = (cur + ZOOM_STEP).min(ZOOM_MAX);
                    host.borrow().set_page_zoom(next);
                    self.show_status_toast(format!("Zoom {}%", (next * 100.0).round() as i32));
                }
            }
            Command::ZoomOut => {
                if let Some(host) = self.active_live_host() {
                    let cur = host.borrow().page_zoom();
                    let next = (cur - ZOOM_STEP).max(ZOOM_MIN);
                    host.borrow().set_page_zoom(next);
                    self.show_status_toast(format!("Zoom {}%", (next * 100.0).round() as i32));
                }
            }
            Command::ZoomReset => {
                if let Some(host) = self.active_live_host() {
                    host.borrow().set_page_zoom(1.0);
                    self.show_status_toast("Zoom 100%".to_string());
                }
            }
            Command::SuspendInactiveTabs => {
                self.suspend_all_inactive_tabs();
            }
            Command::ToggleShield => {
                self.toggle_shield_for_active_tab();
            }
            Command::ToggleChrome => {
                self.toggle_zen_mode();
            }
            Command::ToggleDevTools => {
                if let Some(host) = self.active_live_host() {
                    let next = !host.borrow().developer_extras();
                    host.borrow().set_developer_extras(next);
                    let msg = if next {
                        "Inspector Enabled"
                    } else {
                        "Inspector Disabled"
                    };
                    self.show_status_toast(msg.to_string());
                }
            }
            Command::Escape => {
                self.handle_escape();
            }
        }
    }

    fn install_key_monitor(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event_ptr.as_ref() };
            let Some(ctrl) = weak.upgrade() else {
                return event_ptr.as_ptr();
            };

            let mods = event.modifierFlags()
                & (NSEventModifierFlags::Command
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Shift);
            let key_code = event.keyCode();

            // Ctrl+Tab / Ctrl+Shift+Tab
            if key_code == KEYCODE_TAB && mods.contains(NSEventModifierFlags::Control) {
                if mods.contains(NSEventModifierFlags::Shift) {
                    ctrl.handle_command(Command::PrevTab);
                } else {
                    ctrl.handle_command(Command::NextTab);
                }
                return std::ptr::null_mut();
            }

            // Cmd+Option+Right / Left
            let cmd_opt = NSEventModifierFlags::Command | NSEventModifierFlags::Option;
            if mods == cmd_opt && key_code == KEYCODE_RIGHT_ARROW {
                ctrl.handle_command(Command::NextTab);
                return std::ptr::null_mut();
            }
            if mods == cmd_opt && key_code == KEYCODE_LEFT_ARROW {
                ctrl.handle_command(Command::PrevTab);
                return std::ptr::null_mut();
            }

            // Cmd++ (Shift+=) alias for ZoomIn
            if mods == (NSEventModifierFlags::Command | NSEventModifierFlags::Shift)
                && key_code == KEYCODE_EQUAL
            {
                ctrl.handle_command(Command::ZoomIn);
                return std::ptr::null_mut();
            }

            // Escape closes active browser overlays; otherwise passes through to web content.
            if key_code == KEYCODE_ESCAPE && mods.is_empty() && ctrl.has_dismissible_overlay() {
                ctrl.handle_command(Command::Escape);
                return std::ptr::null_mut();
            }

            event_ptr.as_ptr()
        });

        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        };
        self.state.borrow_mut().key_monitor = monitor;
    }

    fn start_memory_sweeper(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let sweeper = MemorySweeper::start(self.mtm, SWEEP_INTERVAL_SECS, move || {
            if let Some(ctrl) = weak.upgrade() {
                ctrl.run_memory_sweep();
            }
        });
        self.state.borrow_mut().sweeper = Some(sweeper);
    }

    fn start_content_blocker(self: &Rc<Self>) {
        let custom_path = blocklist_path();
        let path_opt = custom_path.exists().then_some(custom_path.as_path());
        let bundle = compile_rules_json(path_opt);

        let weak = Rc::downgrade(self);
        load_or_compile_rules(self.mtm, bundle, move |result| {
            let Some(ctrl) = weak.upgrade() else {
                return;
            };
            if let Ok(rule_list) = result {
                ctrl.on_content_rules_ready(rule_list);
            }
        });
    }

    fn on_content_rules_ready(&self, rule_list: Retained<WKContentRuleList>) {
        let hosts_to_attach: Vec<Rc<RefCell<WebViewHost>>> = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.rule_list = Some(rule_list.clone());
            let mut targets = Vec::new();
            for rec in st.tab_manager.tabs() {
                if rec.is_shield_enabled {
                    if let Some(LiveOrSuspendedTab::Live(host)) = st.tabs.get(&rec.id) {
                        targets.push(host.clone());
                    }
                }
            }
            targets
        };

        for host in hosts_to_attach {
            host.borrow().set_content_rule_list(Some(&rule_list));
        }
    }

    fn create_live_webview(
        self: &Rc<Self>,
        tab_id: TabId,
        ephemeral: bool,
        shield_enabled: bool,
    ) -> Rc<RefCell<WebViewHost>> {
        let rule_list = if shield_enabled {
            self.state.borrow().rule_list.clone()
        } else {
            None
        };

        let weak = Rc::downgrade(self);
        let host = WebViewHost::new(
            self.mtm,
            tab_id,
            ephemeral,
            rule_list.as_deref(),
            move |id, event| {
                if let Some(ctrl) = weak.upgrade() {
                    ctrl.handle_webview_event(id, event);
                }
            },
        );

        let web_view = host.web_view();
        web_view.setFrame(self.ui.web_container.bounds());
        web_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        self.ui.web_container.addSubview(web_view);

        Rc::new(RefCell::new(host))
    }

    fn open_tab(self: &Rc<Self>, url: &str, is_ephemeral: bool, activate: bool) -> TabId {
        let (tab_id, prev_active, shield_enabled) = {
            let mut st = self.state.borrow_mut();
            let prev = st.tab_manager.active_id();
            let id = st.tab_manager.open_tab(url, is_ephemeral, activate);
            let shield = st
                .tab_manager
                .get(id)
                .map(|t| t.is_shield_enabled)
                .unwrap_or(st.config.blocker_enabled);
            (id, prev, shield)
        };

        let host = self.create_live_webview(tab_id, is_ephemeral, shield_enabled);
        let is_now_active = {
            let mut st = self.state.borrow_mut();
            st.tabs
                .insert(tab_id, LiveOrSuspendedTab::Live(host.clone()));
            st.tab_manager.active_id() == Some(tab_id)
        };

        if is_now_active {
            if let Some(prev_id) = prev_active {
                if prev_id != tab_id {
                    self.set_tab_hidden(prev_id, true);
                }
            }
            host.borrow().web_view().setHidden(false);
            self.bring_overlays_to_front();
        } else {
            host.borrow().web_view().setHidden(true);
        }

        if !url.trim().is_empty() && !url.eq_ignore_ascii_case("about:blank") {
            host.borrow().load_url(url);
        }

        self.run_memory_sweep();
        self.layout_views();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();

        if is_now_active {
            self.focus_active_webview();
        }

        tab_id
    }

    fn activate_tab(self: &Rc<Self>, id: TabId) {
        let (prev_active, prev_lifecycle) = {
            let mut st = self.state.borrow_mut();
            let prev_active = st.tab_manager.active_id();
            let prev_lifecycle = st.tab_manager.activate_tab(id);
            (prev_active, prev_lifecycle)
        };

        let Some(prev_lifecycle) = prev_lifecycle else {
            return;
        };

        if let Some(old_id) = prev_active {
            if old_id != id {
                self.set_tab_hidden(old_id, true);
            }
        }

        if prev_lifecycle == TabLifecycle::Suspended {
            self.rehydrate_tab(id);
        } else {
            self.set_tab_hidden(id, false);
        }

        self.bring_overlays_to_front();
        self.run_memory_sweep();
        self.layout_views();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.focus_active_webview();
    }

    fn rehydrate_tab(self: &Rc<Self>, id: TabId) {
        let (saved_state, tab_url, is_ephemeral, is_shield_enabled) = {
            let mut st = self.state.borrow_mut();
            let Some(rec) = st.tab_manager.get(id).cloned() else {
                return;
            };
            let saved = match st.tabs.remove(&id) {
                Some(LiveOrSuspendedTab::Suspended { interaction_state }) => interaction_state,
                Some(LiveOrSuspendedTab::Live(existing)) => {
                    st.tabs.insert(id, LiveOrSuspendedTab::Live(existing));
                    return;
                }
                None => None,
            };
            (saved, rec.url, rec.is_ephemeral, rec.is_shield_enabled)
        };

        let host = self.create_live_webview(id, is_ephemeral, is_shield_enabled);
        host.borrow().web_view().setHidden(false);
        self.state
            .borrow_mut()
            .tabs
            .insert(id, LiveOrSuspendedTab::Live(host.clone()));

        if let Some(interaction_state) = saved_state {
            host.borrow().restore_interaction_state(&interaction_state);
        } else if !tab_url.trim().is_empty() && !tab_url.eq_ignore_ascii_case("about:blank") {
            host.borrow().load_url(&tab_url);
        }
    }

    fn close_tab(self: &Rc<Self>, id: TabId) {
        let (removed_tab, new_active, is_empty) = {
            let mut st = self.state.borrow_mut();
            if st.tab_manager.close_tab(id).is_none() {
                return;
            }
            let removed = st.tabs.remove(&id);
            let new_active = st.tab_manager.active_id();
            let empty = st.tab_manager.is_empty();
            (removed, new_active, empty)
        };

        if let Some(LiveOrSuspendedTab::Live(host)) = removed_tab {
            host.borrow_mut().teardown();
        }

        if is_empty {
            self.ui.window.performClose(None);
            return;
        }

        if let Some(next_id) = new_active {
            let is_suspended = matches!(
                self.state.borrow().tabs.get(&next_id),
                Some(LiveOrSuspendedTab::Suspended { .. }) | None
            );
            if is_suspended {
                self.rehydrate_tab(next_id);
            } else {
                self.set_tab_hidden(next_id, false);
            }
        }

        self.bring_overlays_to_front();
        self.layout_views();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.focus_active_webview();
    }

    fn reopen_closed_tab(self: &Rc<Self>) {
        let (prev_active, reopened_info) = {
            let mut st = self.state.borrow_mut();
            let prev = st.tab_manager.active_id();
            let Some(new_id) = st.tab_manager.reopen_closed_tab() else {
                return;
            };
            let rec = st.tab_manager.get(new_id).cloned();
            (prev, rec)
        };

        let Some(rec) = reopened_info else {
            return;
        };

        if let Some(old_id) = prev_active {
            if old_id != rec.id {
                self.set_tab_hidden(old_id, true);
            }
        }

        let host = self.create_live_webview(rec.id, rec.is_ephemeral, rec.is_shield_enabled);
        host.borrow().web_view().setHidden(false);
        self.state
            .borrow_mut()
            .tabs
            .insert(rec.id, LiveOrSuspendedTab::Live(host.clone()));

        if !rec.url.trim().is_empty() && !rec.url.eq_ignore_ascii_case("about:blank") {
            host.borrow().load_url(&rec.url);
        }

        self.bring_overlays_to_front();
        self.run_memory_sweep();
        self.layout_views();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.focus_active_webview();
    }

    fn suspend_tab_ids(&self, ids: &[TabId]) -> usize {
        let mut count = 0;
        for &id in ids {
            let live_host = {
                let mut st = self.state.borrow_mut();
                match st.tabs.remove(&id) {
                    Some(LiveOrSuspendedTab::Live(host)) => Some(host),
                    Some(other) => {
                        st.tabs.insert(id, other);
                        None
                    }
                    None => None,
                }
            };

            if let Some(host) = live_host {
                let interaction_state = host.borrow().snapshot_interaction_state();
                host.borrow_mut().teardown();
                drop(host);

                let mut st = self.state.borrow_mut();
                st.tabs
                    .insert(id, LiveOrSuspendedTab::Suspended { interaction_state });
                st.tab_manager.mark_suspended(id);
                count += 1;
            }
        }
        count
    }

    fn run_memory_sweep(&self) {
        let due = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
            st.tab_manager.evaluate_suspensions(Instant::now())
        };
        if due.is_empty() {
            return;
        }
        let suspended = self.suspend_tab_ids(&due);
        if suspended > 0 {
            self.rebuild_tab_strip();
            self.update_status_pill();
        }
    }

    fn suspend_all_inactive_tabs(self: &Rc<Self>) {
        let ids = self.state.borrow_mut().tab_manager.suspend_all_inactive();
        let count = self.suspend_tab_ids(&ids);
        self.rebuild_tab_strip();
        let msg = match count {
            0 => "No inactive tabs".to_string(),
            1 => "Suspended 1 tab".to_string(),
            n => format!("Suspended {n} tabs"),
        };
        self.show_status_toast(msg);
    }

    fn toggle_shield_for_active_tab(self: &Rc<Self>) {
        let Some((active_id, enabled, rule_list, host)) = ({
            let mut st = self.state.borrow_mut();
            let active_id = st.tab_manager.active_id();
            active_id.and_then(|id| {
                let enabled = st.tab_manager.toggle_shield(id)?;
                let rules = st.rule_list.clone();
                let host = match st.tabs.get(&id) {
                    Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                    _ => None,
                };
                Some((id, enabled, rules, host))
            })
        }) else {
            return;
        };

        let _ = active_id;
        if let Some(host) = host {
            host.borrow()
                .set_content_rule_list(if enabled { rule_list.as_deref() } else { None });
            host.borrow().reload();
        }

        self.sync_chrome_for_active_tab();
        self.show_status_toast(if enabled {
            "Shield On".to_string()
        } else {
            "Shield Paused".to_string()
        });
    }

    fn toggle_zen_mode(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.zen_mode = !st.zen_mode;
            st.zen_omnibar_temp = false;
        }
        self.layout_views();
        self.focus_active_webview();
    }

    fn handle_webview_event(self: &Rc<Self>, tab_id: TabId, event: WebViewEvent) {
        if self.state.borrow().is_torn_down {
            return;
        }

        match event {
            WebViewEvent::TitleChanged(title) => {
                let is_active = {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager.update_metadata(tab_id, Some(title), None);
                    st.tab_manager.active_id() == Some(tab_id)
                };
                self.rebuild_tab_strip();
                if is_active {
                    self.sync_window_title();
                }
            }
            WebViewEvent::UrlChanged(url) => {
                let is_active = {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager.update_metadata(tab_id, None, Some(url));
                    st.tab_manager.active_id() == Some(tab_id)
                };
                self.rebuild_tab_strip();
                if is_active {
                    self.sync_omnibar_text();
                }
            }
            WebViewEvent::ProgressChanged(progress) => {
                let is_active = {
                    let mut st = self.state.borrow_mut();
                    let active = st.tab_manager.active_id() == Some(tab_id);
                    if active {
                        st.current_progress = progress.clamp(0.0, 1.0);
                    }
                    active
                };
                if is_active {
                    self.update_progress_bar();
                }
            }
            WebViewEvent::LoadingChanged(loading) => {
                let is_active = {
                    let mut st = self.state.borrow_mut();
                    let active = st.tab_manager.active_id() == Some(tab_id);
                    if active {
                        st.current_loading = loading;
                        if !loading {
                            st.current_progress = 0.0;
                        }
                    }
                    active
                };
                if is_active {
                    self.update_progress_bar();
                }
            }
            WebViewEvent::NavStateChanged {
                can_go_back,
                can_go_forward,
            } => {
                let is_active = {
                    let mut st = self.state.borrow_mut();
                    let active = st.tab_manager.active_id() == Some(tab_id);
                    if active {
                        st.current_can_go_back = can_go_back;
                        st.current_can_go_forward = can_go_forward;
                    }
                    active
                };
                if is_active {
                    self.ui.back_btn.setEnabled(can_go_back);
                    self.ui.forward_btn.setEnabled(can_go_forward);
                }
            }
            WebViewEvent::OpenInNewTab { url, background } => {
                let ephemeral = self
                    .state
                    .borrow()
                    .tab_manager
                    .get(tab_id)
                    .map(|t| t.is_ephemeral)
                    .unwrap_or(false);
                self.open_tab(&url, ephemeral, !background);
            }
            WebViewEvent::WindowOpen { url } => {
                let ephemeral = self
                    .state
                    .borrow()
                    .tab_manager
                    .get(tab_id)
                    .map(|t| t.is_ephemeral)
                    .unwrap_or(false);
                self.open_tab(&url, ephemeral, true);
            }
        }
    }

    fn focus_omnibar(&self) {
        let (full_url, needs_layout) = {
            let mut st = self.state.borrow_mut();
            let mut needs_layout = false;
            if st.zen_mode && !st.zen_omnibar_temp {
                st.zen_omnibar_temp = true;
                needs_layout = true;
            }
            st.omnibar_editing = true;
            let url = st
                .tab_manager
                .active_tab()
                .map(|t| {
                    if t.url.eq_ignore_ascii_case("about:blank") {
                        String::new()
                    } else {
                        t.url.clone()
                    }
                })
                .unwrap_or_default();
            (url, needs_layout)
        };

        if needs_layout {
            self.layout_views();
        }

        self.ui
            .omnibar
            .setStringValue(&NSString::from_str(&full_url));
        let _ = self.ui.window.makeFirstResponder(Some(&self.ui.omnibar));
        unsafe {
            self.ui.omnibar.selectText(None);
        }
    }

    fn on_omnibar_end_editing(&self) {
        let needs_layout = {
            let mut st = self.state.borrow_mut();
            st.omnibar_editing = false;
            if st.zen_mode && st.zen_omnibar_temp {
                st.zen_omnibar_temp = false;
                true
            } else {
                false
            }
        };

        self.sync_omnibar_text();
        if needs_layout {
            self.layout_views();
        }
    }

    fn handle_text_field_command(self: &Rc<Self>, tag: isize, cmd: Sel) -> bool {
        match tag {
            TAG_OMNIBAR => {
                if cmd == sel!(insertNewline:) {
                    let raw = self.ui.omnibar.stringValue().to_string();
                    let (resolved, active_id) = {
                        let st = self.state.borrow();
                        let resolved = resolve_input(&raw, &st.config.search_engine_template);
                        (resolved, st.tab_manager.active_id())
                    };
                    if let (Some(id), Some(host)) = (active_id, self.active_live_host()) {
                        self.state.borrow_mut().tab_manager.update_metadata(
                            id,
                            None,
                            Some(resolved.clone()),
                        );
                        host.borrow().load_url(&resolved);
                    }
                    {
                        let mut st = self.state.borrow_mut();
                        st.omnibar_editing = false;
                        if st.zen_mode {
                            st.zen_omnibar_temp = false;
                        }
                    }
                    self.layout_views();
                    self.sync_omnibar_text();
                    self.focus_active_webview();
                    return true;
                }
                if cmd == sel!(cancelOperation:) {
                    {
                        let mut st = self.state.borrow_mut();
                        st.omnibar_editing = false;
                        if st.zen_mode {
                            st.zen_omnibar_temp = false;
                        }
                    }
                    self.layout_views();
                    self.sync_omnibar_text();
                    self.focus_active_webview();
                    return true;
                }
                false
            }
            TAG_FIND_FIELD => {
                if cmd == sel!(insertNewline:) {
                    let app = NSApplication::sharedApplication(self.mtm);
                    let shift_held = app
                        .currentEvent()
                        .map(|e| e.modifierFlags().contains(NSEventModifierFlags::Shift))
                        .unwrap_or(false);
                    self.run_find(shift_held);
                    return true;
                }
                if cmd == sel!(cancelOperation:) {
                    self.dismiss_find_bar();
                    return true;
                }
                false
            }
            TAG_SWITCHER_FIELD => {
                if cmd == sel!(moveDown:) {
                    self.move_switcher_selection(1);
                    return true;
                }
                if cmd == sel!(moveUp:) {
                    self.move_switcher_selection(-1);
                    return true;
                }
                if cmd == sel!(insertNewline:) {
                    let selected = self.state.borrow().switcher_selected;
                    self.execute_switcher_index(selected);
                    return true;
                }
                if cmd == sel!(cancelOperation:) {
                    self.dismiss_switcher(true);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn show_find_bar(&self) {
        self.state.borrow_mut().find_visible = true;
        self.ui.find_bar.setHidden(false);
        self.layout_views();
        self.bring_overlays_to_front();
        let _ = self.ui.window.makeFirstResponder(Some(&self.ui.find_field));
        unsafe {
            self.ui.find_field.selectText(None);
        }
    }

    fn dismiss_find_bar(&self) {
        let was_visible = {
            let mut st = self.state.borrow_mut();
            let was = st.find_visible;
            st.find_visible = false;
            was
        };
        if was_visible {
            self.ui.find_bar.setHidden(true);
            if let Some(host) = self.active_live_host() {
                host.borrow().clear_find();
            }
            self.focus_active_webview();
        }
    }

    fn on_find_text_changed(&self) {
        self.run_find(false);
    }

    fn run_find(&self, backwards: bool) {
        let query = self.ui.find_field.stringValue().to_string();
        if let Some(host) = self.active_live_host() {
            if query.is_empty() {
                host.borrow().clear_find();
            } else {
                host.borrow().find_string(&query, backwards);
            }
        }
    }

    fn show_switcher(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.switcher_visible = true;
            st.switcher_selected = 0;
        }
        self.ui.switcher_field.setStringValue(&NSString::from_str(""));
        self.refresh_switcher_items("");
        self.ui.switcher_container.setHidden(false);
        self.layout_views();
        self.bring_overlays_to_front();
        let _ = self
            .ui
            .window
            .makeFirstResponder(Some(&self.ui.switcher_field));
    }

    fn dismiss_switcher(&self, refocus_web: bool) {
        let was_visible = {
            let mut st = self.state.borrow_mut();
            let was = st.switcher_visible;
            st.switcher_visible = false;
            was
        };
        if was_visible {
            self.ui.switcher_container.setHidden(true);
            if refocus_web {
                self.focus_active_webview();
            }
        }
    }

    fn on_switcher_query_changed(&self) {
        let query = self.ui.switcher_field.stringValue().to_string();
        self.refresh_switcher_items(&query);
        self.layout_views();
    }

    fn refresh_switcher_items(&self, raw_query: &str) {
        let q = raw_query.trim().to_lowercase();
        let mut items = Vec::new();

        {
            let st = self.state.borrow();
            for tab in st.tab_manager.tabs() {
                let subtitle = display_url(&tab.url);
                let matches = q.is_empty()
                    || tab.title.to_lowercase().contains(&q)
                    || tab.url.to_lowercase().contains(&q)
                    || subtitle.to_lowercase().contains(&q);
                if matches {
                    let mut badges = Vec::new();
                    if tab.is_ephemeral {
                        badges.push("Private");
                    }
                    if tab.lifecycle == TabLifecycle::Suspended {
                        badges.push("Suspended");
                    } else if tab.lifecycle == TabLifecycle::Active {
                        badges.push("Active");
                    }
                    items.push(SwitcherItem::Tab {
                        id: tab.id,
                        title: tab.title.clone(),
                        subtitle,
                        badge: badges.join(" · "),
                    });
                }
            }
        }

        for &cmd in PALETTE_COMMANDS {
            let label = cmd.label();
            let hint = cmd.shortcut_hint();
            if q.is_empty() || label.to_lowercase().contains(&q) {
                let _ = hint;
                items.push(SwitcherItem::Action(cmd));
            }
        }

        items.truncate(SWITCHER_MAX_ROWS);

        {
            let mut st = self.state.borrow_mut();
            st.switcher_items = items;
            st.switcher_selected = 0;
        }

        self.rebuild_switcher_rows();
    }

    fn move_switcher_selection(&self, delta: isize) {
        {
            let mut st = self.state.borrow_mut();
            let len = st.switcher_items.len();
            if len == 0 {
                return;
            }
            let next = (st.switcher_selected as isize + delta).rem_euclid(len as isize) as usize;
            st.switcher_selected = next;
        }
        self.rebuild_switcher_rows();
    }

    fn execute_switcher_index(self: &Rc<Self>, idx: usize) {
        let item = self.state.borrow().switcher_items.get(idx).cloned();
        self.dismiss_switcher(false);
        let Some(item) = item else {
            self.focus_active_webview();
            return;
        };
        match item {
            SwitcherItem::Tab { id, .. } => self.activate_tab(id),
            SwitcherItem::Action(cmd) => self.handle_command(cmd),
        }
    }

    fn rebuild_switcher_rows(&self) {
        let (items, selected, old_views) = {
            let mut st = self.state.borrow_mut();
            let old = std::mem::take(&mut st.switcher_row_subviews);
            (st.switcher_items.clone(), st.switcher_selected, old)
        };

        for v in old_views {
            v.removeFromSuperview();
        }

        let row_count = items.len();
        let list_h = (row_count as f64) * SWITCHER_ROW_HEIGHT;
        let list_w = SWITCHER_WIDTH - 16.0;
        let mut new_views = Vec::with_capacity(row_count);

        for (idx, item) in items.iter().enumerate() {
            let y = list_h - ((idx + 1) as f64) * SWITCHER_ROW_HEIGHT;
            let row_frame = NSRect::new(NSPoint::new(8.0, y), NSSize::new(list_w, SWITCHER_ROW_HEIGHT - 2.0));
            let row_box = make_custom_box(self.mtm, row_frame);
            row_box.setCornerRadius(6.0);
            row_box.setBorderWidth(0.0);
            if idx == selected {
                row_box.setFillColor(&NSColor::controlAccentColor().colorWithAlphaComponent(0.22));
            } else {
                row_box.setFillColor(&NSColor::clearColor());
            }

            let (primary, right_text) = match item {
                SwitcherItem::Tab {
                    title,
                    subtitle,
                    badge,
                    ..
                } => {
                    let left = if subtitle.is_empty() || title == subtitle {
                        title.clone()
                    } else {
                        format!("{title}  —  {subtitle}")
                    };
                    (left, badge.clone())
                }
                SwitcherItem::Action(cmd) => {
                    (cmd.label().to_string(), cmd.shortcut_hint().to_string())
                }
            };

            let title_lbl = make_label(
                self.mtm,
                &primary,
                NSRect::new(NSPoint::new(10.0, 7.0), NSSize::new(list_w - 110.0, 18.0)),
                13.0,
                if idx == selected {
                    unsafe { NSFontWeightMedium }
                } else {
                    unsafe { NSFontWeightRegular }
                },
                &NSColor::labelColor(),
            );
            row_box.addSubview(&title_lbl);

            if !right_text.is_empty() {
                let badge_lbl = make_label(
                    self.mtm,
                    &right_text,
                    NSRect::new(NSPoint::new(list_w - 98.0, 7.0), NSSize::new(88.0, 18.0)),
                    11.5,
                    unsafe { NSFontWeightRegular },
                    &NSColor::secondaryLabelColor(),
                );
                badge_lbl.setAlignment(NSTextAlignment::Right);
                row_box.addSubview(&badge_lbl);
            }

            // Full-row transparent click target
            let click_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onSwitcherRowClick:)),
                    self.mtm,
                )
            };
            click_btn.setBordered(false);
            click_btn.setTag(idx as isize);
            click_btn.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(list_w, SWITCHER_ROW_HEIGHT - 2.0),
            ));
            row_box.addSubview(&click_btn);

            self.ui.switcher_list.addSubview(&row_box);
            let as_view: Retained<NSView> = row_box.into_super();
            new_views.push(as_view);
        }

        self.state.borrow_mut().switcher_row_subviews = new_views;
    }

    fn has_dismissible_overlay(&self) -> bool {
        let st = self.state.borrow();
        st.switcher_visible || st.find_visible || (st.zen_mode && st.zen_omnibar_temp)
    }

    fn handle_escape(&self) {
        let (switcher, find, zen_temp) = {
            let st = self.state.borrow();
            (st.switcher_visible, st.find_visible, st.zen_mode && st.zen_omnibar_temp)
        };

        if switcher {
            self.dismiss_switcher(true);
        } else if find {
            self.dismiss_find_bar();
        } else if zen_temp {
            {
                let mut st = self.state.borrow_mut();
                st.zen_omnibar_temp = false;
                st.omnibar_editing = false;
            }
            self.layout_views();
            self.sync_omnibar_text();
            self.focus_active_webview();
        }
    }

    fn show_status_toast(self: &Rc<Self>, message: String) {
        let prev_timer = {
            let mut st = self.state.borrow_mut();
            st.status_toast = Some(message);
            st.status_timer.take()
        };
        if let Some(t) = prev_timer {
            t.invalidate();
        }

        self.update_status_pill();

        let weak = Rc::downgrade(self);
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(ctrl) = weak.upgrade() {
                {
                    let mut st = ctrl.state.borrow_mut();
                    st.status_toast = None;
                    st.status_timer = None;
                }
                ctrl.update_status_pill();
            }
        });

        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(STATUS_TOAST_SECS, false, &block)
        };
        self.state.borrow_mut().status_timer = Some(timer);
    }

    fn update_status_pill(&self) {
        let text = {
            let st = self.state.borrow();
            if let Some(toast) = &st.status_toast {
                Some(toast.clone())
            } else {
                let suspended = st.tab_manager.suspended_count();
                if suspended > 0 {
                    Some(format!("{suspended}z"))
                } else {
                    None
                }
            }
        };

        match text {
            Some(msg) => {
                self.ui
                    .status_label
                    .setStringValue(&NSString::from_str(&msg));
                self.ui.status_pill.setHidden(false);
            }
            None => {
                self.ui.status_pill.setHidden(true);
            }
        }
        self.layout_top_bar_contents();
    }

    fn sync_chrome_for_active_tab(&self) {
        let (shield_enabled, is_ephemeral, host) = {
            let st = self.state.borrow();
            let active = st.tab_manager.active_tab();
            let shield = active.map(|t| t.is_shield_enabled).unwrap_or(true);
            let ephemeral = active.map(|t| t.is_ephemeral).unwrap_or(false);
            let host = active.and_then(|t| match st.tabs.get(&t.id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            });
            (shield, ephemeral, host)
        };

        if let Some(host) = host {
            let h = host.borrow();
            let can_back = h.can_go_back();
            let can_fwd = h.can_go_forward();
            let loading = h.is_loading();
            let progress = h.estimated_progress();
            {
                let mut st = self.state.borrow_mut();
                st.current_can_go_back = can_back;
                st.current_can_go_forward = can_fwd;
                st.current_loading = loading;
                st.current_progress = progress;
            }
            self.ui.back_btn.setEnabled(can_back);
            self.ui.forward_btn.setEnabled(can_fwd);
        } else {
            self.ui.back_btn.setEnabled(false);
            self.ui.forward_btn.setEnabled(false);
        }

        // Shield button styling
        if shield_enabled {
            self.ui.shield_btn.setTitle(&NSString::from_str("● Shield"));
            self.ui
                .shield_btn
                .setContentTintColor(Some(&NSColor::systemGreenColor()));
        } else {
            self.ui.shield_btn.setTitle(&NSString::from_str("○ Paused"));
            self.ui
                .shield_btn
                .setContentTintColor(Some(&NSColor::systemOrangeColor()));
        }

        // Subtle omnibar tint for private/ephemeral tabs
        if is_ephemeral {
            self.ui
                .omnibar_box
                .setBorderColor(&NSColor::systemPurpleColor().colorWithAlphaComponent(0.55));
        } else {
            self.ui
                .omnibar_box
                .setBorderColor(&NSColor::separatorColor().colorWithAlphaComponent(0.55));
        }

        self.sync_omnibar_text();
        self.sync_window_title();
        self.update_progress_bar();
        self.update_status_pill();
    }

    fn sync_omnibar_text(&self) {
        let (editing, formatted) = {
            let st = self.state.borrow();
            if st.omnibar_editing {
                (true, String::new())
            } else {
                let text = st
                    .tab_manager
                    .active_tab()
                    .map(|t| {
                        if t.url.eq_ignore_ascii_case("about:blank") {
                            String::new()
                        } else {
                            display_url(&t.url)
                        }
                    })
                    .unwrap_or_default();
                (false, text)
            }
        };

        if !editing {
            self.ui
                .omnibar
                .setStringValue(&NSString::from_str(&formatted));
        }
    }

    fn sync_window_title(&self) {
        let title = {
            let st = self.state.borrow();
            st.tab_manager
                .active_tab()
                .map(|t| format!("{} — DrieIce", t.title))
                .unwrap_or_else(|| "DrieIce".to_string())
        };
        self.ui.window.setTitle(&NSString::from_str(&title));
    }

    fn update_progress_bar(&self) {
        let (loading, progress) = {
            let st = self.state.borrow();
            (st.current_loading, st.current_progress)
        };

        let top_w = self.ui.top_bar.bounds().size.width;
        if loading && progress > 0.01 && progress < 0.995 {
            self.ui.progress_bar.setHidden(false);
            self.ui.progress_bar.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new((top_w * progress).max(12.0), PROGRESS_BAR_HEIGHT),
            ));
        } else {
            self.ui.progress_bar.setHidden(true);
        }
    }

    fn rebuild_tab_strip(&self) {
        let (tabs, active_id, old_views) = {
            let mut st = self.state.borrow_mut();
            let old = std::mem::take(&mut st.tab_strip_subviews);
            let tabs = st.tab_manager.tabs().to_vec();
            let active = st.tab_manager.active_id();
            (tabs, active, old)
        };

        for v in old_views {
            v.removeFromSuperview();
        }

        let strip_w = self.ui.tab_strip.bounds().size.width;
        if strip_w <= 10.0 || tabs.is_empty() {
            return;
        }

        let plus_w = 26.0;
        let padding_x = 8.0;
        let gap = 4.0;
        let available_w = (strip_w - padding_x * 2.0 - plus_w - gap).max(60.0);
        let tab_count = tabs.len() as f64;
        let raw_tab_w = (available_w - gap * (tab_count - 1.0).max(0.0)) / tab_count;
        let tab_w = raw_tab_w.clamp(78.0, 210.0);

        let mut x = padding_x;
        let mut new_views = Vec::with_capacity(tabs.len() + 1);

        let regular_font = NSFont::systemFontOfSize_weight(11.5, unsafe { NSFontWeightRegular });
        let active_font = NSFont::systemFontOfSize_weight(11.5, unsafe { NSFontWeightMedium });
        let italic_font = make_italic_font(11.5);

        for tab in &tabs {
            let is_active = Some(tab.id) == active_id;
            let is_suspended = tab.lifecycle == TabLifecycle::Suspended;

            let pill = make_custom_box(
                self.mtm,
                NSRect::new(NSPoint::new(x, 3.0), NSSize::new(tab_w, TAB_STRIP_HEIGHT - 6.0)),
            );
            pill.setCornerRadius(6.0);
            if is_active {
                pill.setFillColor(&NSColor::controlBackgroundColor());
                pill.setBorderWidth(1.0);
                if tab.is_ephemeral {
                    pill.setBorderColor(&NSColor::systemPurpleColor().colorWithAlphaComponent(0.55));
                } else {
                    pill.setBorderColor(&NSColor::separatorColor().colorWithAlphaComponent(0.55));
                }
            } else {
                pill.setFillColor(&NSColor::clearColor());
                pill.setBorderWidth(0.0);
            }

            let mut prefix = String::new();
            if tab.is_pinned {
                prefix.push_str("• ");
            }
            if tab.is_ephemeral {
                prefix.push_str("P · ");
            }
            if is_suspended {
                prefix.push_str("z · ");
            }
            let display_title = format!("{prefix}{}", tab.title);

            let close_w = 18.0;
            let label_w = (tab_w - close_w - 10.0).max(20.0);
            let title_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(&display_title),
                    Some(&*self.delegate),
                    Some(sel!(onSelectTab:)),
                    self.mtm,
                )
            };
            title_btn.setBordered(false);
            title_btn.setAlignment(NSTextAlignment::Left);
            title_btn.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            title_btn.setTag(tab.id.0 as isize);
            title_btn.setFrame(NSRect::new(
                NSPoint::new(6.0, 1.0),
                NSSize::new(label_w, TAB_STRIP_HEIGHT - 8.0),
            ));

            if is_suspended {
                title_btn.setFont(Some(&italic_font));
                title_btn.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
            } else if is_active {
                title_btn.setFont(Some(&active_font));
                let tint = if tab.is_ephemeral {
                    NSColor::systemPurpleColor()
                } else {
                    NSColor::labelColor()
                };
                title_btn.setContentTintColor(Some(&tint));
            } else {
                title_btn.setFont(Some(&regular_font));
                let tint = if tab.is_ephemeral {
                    NSColor::systemPurpleColor().colorWithAlphaComponent(0.75)
                } else {
                    NSColor::secondaryLabelColor()
                };
                title_btn.setContentTintColor(Some(&tint));
            }
            pill.addSubview(&title_btn);

            let close_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("×"),
                    Some(&*self.delegate),
                    Some(sel!(onCloseTab:)),
                    self.mtm,
                )
            };
            close_btn.setBordered(false);
            close_btn.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
                NSFontWeightRegular
            })));
            close_btn.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
            close_btn.setTag(tab.id.0 as isize);
            close_btn.setFrame(NSRect::new(
                NSPoint::new(tab_w - close_w - 2.0, 1.0),
                NSSize::new(close_w, TAB_STRIP_HEIGHT - 8.0),
            ));
            pill.addSubview(&close_btn);

            self.ui.tab_strip.addSubview(&pill);
            new_views.push(pill.into_super());
            x += tab_w + gap;
            if x + plus_w > strip_w - padding_x {
                break;
            }
        }

        // Compact "+" new tab button
        let plus_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("+"),
                Some(&*self.delegate),
                Some(sel!(onNewTab:)),
                self.mtm,
            )
        };
        plus_btn.setBordered(false);
        plus_btn.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, unsafe {
            NSFontWeightLight
        })));
        plus_btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        plus_btn.setToolTip(Some(&NSString::from_str("New Tab (⌘T)")));
        plus_btn.setFrame(NSRect::new(
            NSPoint::new(x.min(strip_w - plus_w - 4.0), 3.0),
            NSSize::new(plus_w, TAB_STRIP_HEIGHT - 6.0),
        ));
        self.ui.tab_strip.addSubview(&plus_btn);
        new_views.push(plus_btn.into_super().into_super());

        self.state.borrow_mut().tab_strip_subviews = new_views;
    }

    fn layout_views(&self) {
        let bounds = self.ui.root_view.bounds();
        let w = bounds.size.width;
        let h = bounds.size.height;

        let (show_top_bar, show_tab_strip, find_visible, switcher_visible, switcher_rows) = {
            let st = self.state.borrow();
            let top = !st.zen_mode || st.zen_omnibar_temp;
            let strip = !st.zen_mode && (!st.config.auto_hide_single_tab || st.tab_manager.len() > 1);
            (
                top,
                strip,
                st.find_visible,
                st.switcher_visible,
                st.switcher_items.len(),
            )
        };

        let top_h = if show_top_bar { TOP_BAR_HEIGHT } else { 0.0 };
        let strip_h = if show_tab_strip { TAB_STRIP_HEIGHT } else { 0.0 };

        // Top bar
        self.ui.top_bar.setHidden(!show_top_bar);
        self.ui.top_bar.setFrame(NSRect::new(
            NSPoint::new(0.0, h - top_h),
            NSSize::new(w, top_h),
        ));
        if show_top_bar {
            self.layout_top_bar_contents();
        }

        // Tab strip
        self.ui.tab_strip.setHidden(!show_tab_strip);
        self.ui.tab_strip.setFrame(NSRect::new(
            NSPoint::new(0.0, h - top_h - strip_h),
            NSSize::new(w, strip_h),
        ));
        self.ui.tab_strip_separator.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(w, 1.0),
        ));

        // Web content container
        let web_h = (h - top_h - strip_h).max(0.0);
        self.ui.web_container.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(w, web_h),
        ));

        // Ensure active webview tracks container bounds cleanly
        if let Some(host) = self.active_live_host() {
            host.borrow().web_view().setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(w, web_h),
            ));
        }

        // Find bar overlay (top-right inside web area)
        self.ui.find_bar.setHidden(!find_visible);
        if find_visible {
            let fx = (w - FIND_BAR_WIDTH - 12.0).max(8.0);
            let fy = (web_h - FIND_BAR_HEIGHT - 10.0).max(8.0);
            self.ui.find_bar.setFrame(NSRect::new(
                NSPoint::new(fx, fy),
                NSSize::new(FIND_BAR_WIDTH, FIND_BAR_HEIGHT),
            ));
        }

        // Quick Switcher overlay (centered near top of window)
        self.ui.switcher_container.setHidden(!switcher_visible);
        if switcher_visible {
            let card_w = SWITCHER_WIDTH.min((w - 32.0).max(320.0));
            let list_h = (switcher_rows as f64) * SWITCHER_ROW_HEIGHT;
            let card_h = SWITCHER_INPUT_HEIGHT + if switcher_rows > 0 { list_h + 12.0 } else { 4.0 };
            let sx = ((w - card_w) * 0.5).max(8.0);
            let sy = (h - top_h - card_h - 28.0).max(16.0);

            self.ui.switcher_container.setFrame(NSRect::new(
                NSPoint::new(sx, sy),
                NSSize::new(card_w, card_h),
            ));
            self.ui.switcher_blur.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(card_w, card_h),
            ));
            self.ui.switcher_field.setFrame(NSRect::new(
                NSPoint::new(14.0, card_h - SWITCHER_INPUT_HEIGHT + 8.0),
                NSSize::new(card_w - 28.0, 24.0),
            ));
            self.ui.switcher_divider.setHidden(switcher_rows == 0);
            self.ui.switcher_divider.setFrame(NSRect::new(
                NSPoint::new(0.0, card_h - SWITCHER_INPUT_HEIGHT),
                NSSize::new(card_w, 1.0),
            ));
            self.ui.switcher_list.setFrame(NSRect::new(
                NSPoint::new(0.0, 6.0),
                NSSize::new(card_w, list_h),
            ));
        }

        self.update_progress_bar();
    }

    fn layout_top_bar_contents(&self) {
        let w = self.ui.top_bar.bounds().size.width;
        if w <= 10.0 {
            return;
        }

        let nav_y = 7.0;
        self.ui.back_btn.setFrame(NSRect::new(
            NSPoint::new(TRAFFIC_LIGHT_INSET + 2.0, nav_y),
            NSSize::new(24.0, 24.0),
        ));
        self.ui.forward_btn.setFrame(NSRect::new(
            NSPoint::new(TRAFFIC_LIGHT_INSET + 26.0, nav_y),
            NSSize::new(24.0, 24.0),
        ));

        let mut right_edge = w - 10.0;

        // Shield toggle button on the far right
        let shield_w = 72.0;
        right_edge -= shield_w;
        self.ui.shield_btn.setFrame(NSRect::new(
            NSPoint::new(right_edge, 8.0),
            NSSize::new(shield_w, 22.0),
        ));

        // Optional status / suspended-count pill just left of Shield
        if !self.ui.status_pill.isHidden() {
            let text_len = self.ui.status_label.stringValue().to_string().len();
            let pill_w = ((text_len as f64) * 6.8 + 18.0).clamp(32.0, 152.0);
            right_edge -= pill_w + 6.0;
            self.ui.status_pill.setFrame(NSRect::new(
                NSPoint::new(right_edge, 8.0),
                NSSize::new(pill_w, 22.0),
            ));
            self.ui.status_label.setFrame(NSRect::new(
                NSPoint::new(6.0, 3.0),
                NSSize::new(pill_w - 12.0, 16.0),
            ));
        }

        // Expanding Omnibar pill between Back/Forward and right-side controls
        let omni_x = TRAFFIC_LIGHT_INSET + 58.0;
        let omni_w = (right_edge - omni_x - 8.0).max(120.0);
        self.ui.omnibar_box.setFrame(NSRect::new(
            NSPoint::new(omni_x, 6.0),
            NSSize::new(omni_w, 26.0),
        ));
        self.ui.omnibar.setFrame(NSRect::new(
            NSPoint::new(10.0, 4.0),
            NSSize::new((omni_w - 20.0).max(40.0), 18.0),
        ));

        self.ui.top_separator.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(w, 1.0),
        ));
    }

    fn bring_overlays_to_front(&self) {
        // Re-adding ensures overlays remain above newly inserted WKWebView subviews.
        self.ui.find_bar.removeFromSuperview();
        self.ui.web_container.addSubview(&self.ui.find_bar);

        self.ui.switcher_container.removeFromSuperview();
        self.ui.root_view.addSubview(&self.ui.switcher_container);
    }

    fn active_live_host(&self) -> Option<Rc<RefCell<WebViewHost>>> {
        let st = self.state.borrow();
        let active_id = st.tab_manager.active_id()?;
        match st.tabs.get(&active_id) {
            Some(LiveOrSuspendedTab::Live(host)) => Some(host.clone()),
            _ => None,
        }
    }

    fn set_tab_hidden(&self, id: TabId, hidden: bool) {
        let host = {
            let st = self.state.borrow();
            match st.tabs.get(&id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            }
        };
        if let Some(host) = host {
            host.borrow().web_view().setHidden(hidden);
        }
    }

    fn focus_active_webview(&self) {
        if let Some(host) = self.active_live_host() {
            let h = host.borrow();
            let _ = self.ui.window.makeFirstResponder(Some(h.web_view()));
        }
    }
}

fn build_ui(mtm: MainThreadMarker, delegate: &WindowDelegateHandler) -> UiHandles {
    let rect = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(DEFAULT_WIN_WIDTH, DEFAULT_WIN_HEIGHT),
    );
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            rect,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Prevent AppKit from over-releasing the window on close while `Retained<NSWindow>` owns it.
    unsafe {
        window.setReleasedWhenClosed(false);
    }
    window.setMinSize(NSSize::new(MIN_WIN_WIDTH, MIN_WIN_HEIGHT));
    window.setTitle(&NSString::from_str("DrieIce"));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window.center();

    let root_view = NSView::initWithFrame(mtm.alloc(), rect);
    root_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    window.setContentView(Some(&root_view));

    // Top Chrome Bar
    let top_bar = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT),
            NSSize::new(DEFAULT_WIN_WIDTH, TOP_BAR_HEIGHT),
        ),
    );
    top_bar.setFillColor(&NSColor::windowBackgroundColor());
    top_bar.setBorderWidth(0.0);

    let back_btn = make_nav_button(mtm, "‹", "Back (⌘[)", delegate, sel!(onBack:));
    let forward_btn = make_nav_button(mtm, "›", "Forward (⌘])", delegate, sel!(onForward:));
    back_btn.setEnabled(false);
    forward_btn.setEnabled(false);
    top_bar.addSubview(&back_btn);
    top_bar.addSubview(&forward_btn);

    let omnibar_box = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(140.0, 6.0), NSSize::new(600.0, 26.0)),
    );
    omnibar_box.setCornerRadius(7.0);
    omnibar_box.setBorderWidth(1.0);
    omnibar_box.setBorderColor(&NSColor::separatorColor().colorWithAlphaComponent(0.55));
    omnibar_box.setFillColor(&NSColor::textBackgroundColor().colorWithAlphaComponent(0.75));

    let omnibar = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    omnibar.setPlaceholderString(Some(&NSString::from_str("Search or enter URL")));
    omnibar.setBordered(false);
    omnibar.setBezeled(false);
    omnibar.setDrawsBackground(false);
    omnibar.setEditable(true);
    omnibar.setSelectable(true);
    omnibar.setUsesSingleLineMode(true);
    omnibar.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    omnibar.setFocusRingType(NSFocusRingType::None);
    omnibar.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        NSFontWeightRegular
    })));
    omnibar.setTag(TAG_OMNIBAR);
    unsafe {
        omnibar.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    omnibar_box.addSubview(&omnibar);
    top_bar.addSubview(&omnibar_box);

    let shield_btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("● Shield"),
            Some(delegate),
            Some(sel!(onShield:)),
            mtm,
        )
    };
    shield_btn.setBordered(false);
    shield_btn.setBezelStyle(NSBezelStyle::AccessoryBarAction);
    shield_btn.setFont(Some(&NSFont::systemFontOfSize_weight(11.5, unsafe {
        NSFontWeightMedium
    })));
    shield_btn.setToolTip(Some(&NSString::from_str("Toggle Content Blocker Shield (⇧⌘S)")));
    top_bar.addSubview(&shield_btn);

    let status_pill = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 8.0), NSSize::new(100.0, 22.0)),
    );
    status_pill.setCornerRadius(11.0);
    status_pill.setBorderWidth(0.0);
    status_pill.setFillColor(&NSColor::controlBackgroundColor());
    status_pill.setHidden(true);

    let status_label = make_label(
        mtm,
        "",
        NSRect::new(NSPoint::new(6.0, 3.0), NSSize::new(88.0, 16.0)),
        11.0,
        unsafe { NSFontWeightMedium },
        &NSColor::secondaryLabelColor(),
    );
    status_label.setAlignment(NSTextAlignment::Center);
    status_pill.addSubview(&status_label);
    top_bar.addSubview(&status_pill);

    let top_separator = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(DEFAULT_WIN_WIDTH, 1.0)),
    );
    top_separator.setBorderWidth(0.0);
    top_separator.setFillColor(&NSColor::separatorColor().colorWithAlphaComponent(0.35));
    top_bar.addSubview(&top_separator);

    let progress_bar = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, PROGRESS_BAR_HEIGHT)),
    );
    progress_bar.setBorderWidth(0.0);
    progress_bar.setFillColor(&NSColor::controlAccentColor());
    progress_bar.setHidden(true);
    top_bar.addSubview(&progress_bar);

    root_view.addSubview(&top_bar);

    // Slim Tab Strip
    let tab_strip = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT - TAB_STRIP_HEIGHT),
            NSSize::new(DEFAULT_WIN_WIDTH, TAB_STRIP_HEIGHT),
        ),
    );
    tab_strip.setFillColor(&NSColor::windowBackgroundColor());
    tab_strip.setBorderWidth(0.0);

    let tab_strip_separator = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(DEFAULT_WIN_WIDTH, 1.0)),
    );
    tab_strip_separator.setBorderWidth(0.0);
    tab_strip_separator.setFillColor(&NSColor::separatorColor().colorWithAlphaComponent(0.35));
    tab_strip.addSubview(&tab_strip_separator);
    root_view.addSubview(&tab_strip);

    // Web Content Container
    let web_container = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(DEFAULT_WIN_WIDTH, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT),
        ),
    );
    root_view.addSubview(&web_container);

    // Inline Find-in-Page Overlay Bar
    let find_bar = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(FIND_BAR_WIDTH, FIND_BAR_HEIGHT),
        ),
    );
    find_bar.setCornerRadius(8.0);
    find_bar.setBorderWidth(1.0);
    find_bar.setBorderColor(&NSColor::separatorColor().colorWithAlphaComponent(0.65));
    find_bar.setFillColor(&NSColor::windowBackgroundColor().colorWithAlphaComponent(0.96));
    find_bar.setHidden(true);

    let find_field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    find_field.setPlaceholderString(Some(&NSString::from_str("Find in page…")));
    find_field.setBordered(false);
    find_field.setBezeled(false);
    find_field.setDrawsBackground(false);
    find_field.setEditable(true);
    find_field.setSelectable(true);
    find_field.setUsesSingleLineMode(true);
    find_field.setFocusRingType(NSFocusRingType::None);
    find_field.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, unsafe {
        NSFontWeightRegular
    })));
    find_field.setTag(TAG_FIND_FIELD);
    find_field.setFrame(NSRect::new(
        NSPoint::new(10.0, 7.0),
        NSSize::new(FIND_BAR_WIDTH - 92.0, 20.0),
    ));
    unsafe {
        find_field.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    find_bar.addSubview(&find_field);

    let find_prev_btn = make_nav_button(mtm, "‹", "Previous Match (⇧↩)", delegate, sel!(onFindPrev:));
    find_prev_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 78.0, 5.0),
        NSSize::new(22.0, 24.0),
    ));
    let find_next_btn = make_nav_button(mtm, "›", "Next Match (↩)", delegate, sel!(onFindNext:));
    find_next_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 54.0, 5.0),
        NSSize::new(22.0, 24.0),
    ));
    let find_close_btn = make_nav_button(mtm, "×", "Close Find (⎋)", delegate, sel!(onFindClose:));
    find_close_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 28.0, 5.0),
        NSSize::new(22.0, 24.0),
    ));
    find_bar.addSubview(&find_prev_btn);
    find_bar.addSubview(&find_next_btn);
    find_bar.addSubview(&find_close_btn);
    web_container.addSubview(&find_bar);

    // Quick Tab & Command Switcher Overlay (Cmd+K)
    let switcher_container = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(SWITCHER_WIDTH, SWITCHER_INPUT_HEIGHT),
        ),
    );
    switcher_container.setCornerRadius(11.0);
    switcher_container.setBorderWidth(1.0);
    switcher_container.setBorderColor(&NSColor::separatorColor().colorWithAlphaComponent(0.7));
    switcher_container.setFillColor(&NSColor::windowBackgroundColor().colorWithAlphaComponent(0.92));
    switcher_container.setHidden(true);

    let switcher_blur = NSVisualEffectView::initWithFrame(
        mtm.alloc(),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(SWITCHER_WIDTH, SWITCHER_INPUT_HEIGHT),
        ),
    );
    switcher_blur.setMaterial(NSVisualEffectMaterial::Popover);
    switcher_blur.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    switcher_blur.setState(NSVisualEffectState::Active);
    switcher_container.addSubview(&switcher_blur);

    let switcher_field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    switcher_field.setPlaceholderString(Some(&NSString::from_str(
        "Switch tab or run command…",
    )));
    switcher_field.setBordered(false);
    switcher_field.setBezeled(false);
    switcher_field.setDrawsBackground(false);
    switcher_field.setEditable(true);
    switcher_field.setSelectable(true);
    switcher_field.setUsesSingleLineMode(true);
    switcher_field.setFocusRingType(NSFocusRingType::None);
    switcher_field.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, unsafe {
        NSFontWeightRegular
    })));
    switcher_field.setTag(TAG_SWITCHER_FIELD);
    unsafe {
        switcher_field.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    switcher_container.addSubview(&switcher_field);

    let switcher_divider = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SWITCHER_WIDTH, 1.0)),
    );
    switcher_divider.setBorderWidth(0.0);
    switcher_divider.setFillColor(&NSColor::separatorColor().colorWithAlphaComponent(0.45));
    switcher_container.addSubview(&switcher_divider);

    let switcher_list = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SWITCHER_WIDTH, 0.0)),
    );
    switcher_container.addSubview(&switcher_list);

    root_view.addSubview(&switcher_container);

    UiHandles {
        window,
        root_view,
        top_bar,
        back_btn,
        forward_btn,
        omnibar_box,
        omnibar,
        shield_btn,
        status_pill,
        status_label,
        progress_bar,
        top_separator,
        tab_strip,
        tab_strip_separator,
        web_container,
        find_bar,
        find_field,
        switcher_container,
        switcher_blur,
        switcher_field,
        switcher_divider,
        switcher_list,
    }
}

fn make_custom_box(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(mtm.alloc(), frame);
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setContentViewMargins(NSSize::new(0.0, 0.0));
    b
}

fn make_nav_button(
    mtm: MainThreadMarker,
    title: &str,
    tooltip: &str,
    delegate: &WindowDelegateHandler,
    action: Sel,
) -> Retained<NSButton> {
    let btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(delegate),
            Some(action),
            mtm,
        )
    };
    btn.setBordered(false);
    btn.setFont(Some(&NSFont::systemFontOfSize_weight(16.0, unsafe {
        NSFontWeightSemibold
    })));
    btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    btn.setToolTip(Some(&NSString::from_str(tooltip)));
    btn
}

fn make_label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    size: f64,
    weight: f64,
    color: &NSColor,
) -> Retained<NSTextField> {
    let lbl = NSTextField::textFieldWithString(&NSString::from_str(text), mtm);
    lbl.setEditable(false);
    lbl.setSelectable(false);
    lbl.setBordered(false);
    lbl.setBezeled(false);
    lbl.setDrawsBackground(false);
    lbl.setUsesSingleLineMode(true);
    lbl.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    lbl.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    lbl.setTextColor(Some(color));
    lbl.setFrame(frame);
    lbl
}

fn make_italic_font(size: f64) -> Retained<NSFont> {
    let base = NSFont::systemFontOfSize(size);
    let desc = base
        .fontDescriptor()
        .fontDescriptorWithSymbolicTraits(NSFontDescriptorSymbolicTraits::TraitItalic);
    NSFont::fontWithDescriptor_size(&desc, size).unwrap_or(base)
}
