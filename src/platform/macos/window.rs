use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSAppearanceCustomization, NSApplication,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor, NSControl,
    NSControlTextEditingDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
    NSFocusRingType, NSLineBreakMode, NSPasteboard, NSPasteboardTypeString, NSTextAlignment,
    NSTextField, NSTextFieldDelegate, NSTextView, NSTitlePosition, NSTitlebarSeparatorStyle,
    NSView, NSWindow, NSWindowButton, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer,
};
use objc2_web_kit::WKContentRuleList;
use serde::Serialize;

use crate::core::config::{config_path, Bookmark, BrowserConfig, SearchEngine, ThemePreference};
use crate::core::history::{now_epoch_secs, HistoryEntry, HistoryStore};
use crate::core::keymap::{Command, PALETTE_COMMANDS};
use crate::core::omnibar::{display_url, match_search_engine, resolve_input_with_engines};
use crate::core::reader::{is_safe_reader_url, parse_reader_document, render_reader_folio};
use crate::core::session::SavedSession;
use crate::core::tabs::{SplitPane, TabId, TabLifecycle, TabManager};
use crate::core::updater::{ReleaseInfo, UpdateCheckOutcome, APP_VERSION};
use crate::platform::macos::downloads::{reveal_in_finder, DownloadManager, DownloadState};
use crate::platform::macos::memory::{current_rss_bytes, MemorySweeper};
use crate::platform::macos::scheme_handler::{resolve_public_dir, DrieIceSchemeHandler};
use crate::platform::macos::split_divider::{SplitDividerView, SPLIT_DIVIDER_HIT_WIDTH};
use crate::platform::macos::theme::{
    mono_medium, mono_regular, sans_medium, sans_regular, serif_display, serif_italic,
    tracked_label, tracked_label_aligned, window_appearance, EditorialPalette,
};
use crate::platform::macos::updater_bridge::{
    spawn_swap_and_relaunch, UpdaterBridge, UpdaterEvent,
};
use crate::platform::macos::webview::{WebViewEvent, WebViewHost};

const TOP_BAR_HEIGHT: f64 = 40.0;
const TAB_STRIP_HEIGHT: f64 = 30.0;
const TRAFFIC_LIGHT_INSET: f64 = 80.0;
const FULLSCREEN_LEFT_INSET: f64 = 10.0;
const PROGRESS_BAR_HEIGHT: f64 = 2.0;
const MEDIA_POLL_INTERVAL_SECS: f64 = 3.0;
const SWEEP_EVERY_N_TICKS: u32 = 5;
const STATUS_TOAST_SECS: f64 = 2.8;
const STARTUP_UPDATE_DELAY_SECS: f64 = 3.0;
const FULLSCREEN_EXIT_LAYOUT_DELAY_SECS: f64 = 0.08;

const DEFAULT_WIN_WIDTH: f64 = 1240.0;
const DEFAULT_WIN_HEIGHT: f64 = 820.0;
const MIN_WIN_WIDTH: f64 = 680.0;
const MIN_WIN_HEIGHT: f64 = 460.0;

const FIND_BAR_WIDTH: f64 = 344.0;
const FIND_BAR_HEIGHT: f64 = 34.0;

const SWITCHER_WIDTH: f64 = 560.0;
const SWITCHER_HEADER_HEIGHT: f64 = 34.0;
const SWITCHER_INPUT_HEIGHT: f64 = 40.0;
const SWITCHER_ROW_HEIGHT: f64 = 36.0;
const SWITCHER_MAX_ROWS: usize = 9;

const AUTOCOMPLETE_ROW_HEIGHT: f64 = 32.0;
const AUTOCOMPLETE_MAX_ROWS: usize = 5;

const SYSTEM_HISTORY_URL: &str = "drieice://system#history";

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

const NEWTAB_URL: &str = "drieice://newtab";
const SYSTEM_URL: &str = "drieice://system";
const SETTINGS_URL: &str = "drieice://settings";
const READER_BASE_URL: &str = "drieice://reader";

/// Shared application-wide services owned by `AppDelegate` and referenced by all windows.
pub struct SharedServices {
    pub config: RefCell<BrowserConfig>,
    pub history: RefCell<HistoryStore>,
    pub downloads: DownloadManager,
    pub rule_list: RefCell<Option<Retained<WKContentRuleList>>>,
    pub blocker_rule_count: Cell<usize>,
    pub blocker_cache_id: RefCell<String>,
    pub on_window_closed: Rc<dyn Fn(usize)>,
    pub on_request_new_window: Rc<dyn Fn()>,
    pub on_broadcast_theme: Rc<dyn Fn(ThemePreference)>,
    pub on_broadcast_state: Rc<dyn Fn()>,
}

enum LiveOrSuspendedTab {
    Live(Rc<WebViewHost>),
    Suspended {
        interaction_state: Option<Retained<AnyObject>>,
    },
}

#[derive(Clone)]
enum AutocompleteItem {
    Bookmark {
        label: String,
        url: String,
    },
    History {
        title: String,
        url: String,
        visits: u64,
    },
}

impl AutocompleteItem {
    fn url(&self) -> &str {
        match self {
            Self::Bookmark { url, .. } | Self::History { url, .. } => url,
        }
    }
}

#[derive(Clone)]
enum SwitcherItem {
    Search {
        engine_name: String,
        query: String,
        raw_input: String,
    },
    Tab {
        id: TabId,
        index_label: String,
        title: String,
        subtitle: String,
        badge: String,
    },
    Url {
        kind: &'static str,
        title: String,
        url: String,
        right_label: String,
    },
    Action(Command),
}

#[derive(Clone)]
enum UpdateUiState {
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate {
        latest: String,
    },
    Available(ReleaseInfo),
    Downloading {
        release: ReleaseInfo,
        stage: String,
    },
    Error {
        message: String,
        release: Option<ReleaseInfo>,
    },
}

#[derive(Serialize)]
struct EditorialUpdatePayload {
    status: &'static str,
    latest_version: Option<String>,
    release_url: Option<String>,
    notes: Option<String>,
    message: Option<String>,
}

#[derive(Serialize)]
struct EditorialDownloadPayload {
    id: u64,
    filename: String,
    url: String,
    dest_path: String,
    received_bytes: u64,
    total_bytes: Option<i64>,
    state: &'static str,
    error: Option<String>,
}

#[derive(Serialize)]
struct EditorialConfigPayload {
    search_engine_template: String,
    homepage: String,
    max_warm_tabs: usize,
    idle_suspend_secs: u64,
    blocker_enabled: bool,
    auto_hide_single_tab: bool,
    ephemeral_by_default: bool,
    theme: &'static str,
    bookmarks: Vec<Bookmark>,
    search_engines: Vec<SearchEngine>,
    restore_session: bool,
    record_history: bool,
    auto_check_updates: bool,
    update_repo: String,
    config_path: String,
}

#[derive(Serialize)]
struct EditorialStatePayload {
    version: &'static str,
    theme: &'static str,
    rss_mb: Option<f64>,
    blocker_rule_count: usize,
    blocker_cache_id: String,
    max_warm_tabs: usize,
    idle_suspend_secs: u64,
    bookmarks: Vec<Bookmark>,
    search_engines: Vec<SearchEngine>,
    tabs: Vec<EditorialTabPayload>,
    downloads: Vec<EditorialDownloadPayload>,
    history: Vec<HistoryEntry>,
    update: EditorialUpdatePayload,
    config: EditorialConfigPayload,
}

#[derive(Serialize)]
struct EditorialTabPayload {
    id: u64,
    title: String,
    url: String,
    lifecycle: &'static str,
    is_ephemeral: bool,
    is_pinned: bool,
    is_shield_enabled: bool,
    is_playing_media: bool,
    is_muted: bool,
    is_reader_mode: bool,
    split_pane: Option<&'static str>,
}

struct UiHandles {
    window: Retained<NSWindow>,
    root_view: Retained<NSView>,

    // Top chrome bar (40px Swiss grid)
    top_bar: Retained<NSBox>,
    div_left_1: Retained<NSBox>,
    back_btn: Retained<NSButton>,
    div_left_2: Retained<NSBox>,
    forward_btn: Retained<NSButton>,
    div_left_3: Retained<NSBox>,
    brand_btn: Retained<NSButton>,
    div_left_4: Retained<NSBox>,
    omnibar_box: Retained<NSBox>,
    omnibar: Retained<NSTextField>,
    status_pill: Retained<NSBox>,
    status_label: Retained<NSTextField>,
    div_right_update: Retained<NSBox>,
    update_btn: Retained<NSButton>,
    div_right_1: Retained<NSBox>,
    shield_btn: Retained<NSButton>,
    div_right_2: Retained<NSBox>,
    theme_btn: Retained<NSButton>,
    progress_bar: Retained<NSBox>,
    top_separator: Retained<NSBox>,

    // Editorial Index Tab Strip (30px)
    tab_strip: Retained<NSBox>,
    tab_strip_separator: Retained<NSBox>,

    // Web content host
    web_container: Retained<NSView>,

    // Dual-Folio Split View divider & 2px top focus bars (children of web_container)
    split_divider: Retained<SplitDividerView>,
    split_focus_left: Retained<NSBox>,
    split_focus_right: Retained<NSBox>,

    // Inline Find-in-Page bar (0px opaque Swiss cell)
    find_bar: Retained<NSBox>,
    find_prefix: Retained<NSTextField>,
    find_field: Retained<NSTextField>,
    find_div_1: Retained<NSBox>,
    find_prev_btn: Retained<NSButton>,
    find_div_2: Retained<NSBox>,
    find_next_btn: Retained<NSButton>,
    find_div_3: Retained<NSBox>,
    find_close_btn: Retained<NSButton>,

    // Omnibar Autocomplete Dropdown (0px opaque Swiss box)
    autocomplete_container: Retained<NSBox>,
    autocomplete_list: Retained<NSView>,

    // Command & Tab Switcher (0px opaque Swiss editorial sheet, zero blur)
    switcher_container: Retained<NSBox>,
    switcher_header: Retained<NSBox>,
    switcher_title: Retained<NSTextField>,
    switcher_esc: Retained<NSTextField>,
    switcher_header_rule: Retained<NSBox>,
    switcher_input_box: Retained<NSBox>,
    switcher_prompt: Retained<NSTextField>,
    switcher_field: Retained<NSTextField>,
    switcher_divider: Retained<NSBox>,
    switcher_list: Retained<NSView>,
}

struct BrowserState {
    tab_manager: TabManager,
    tabs: HashMap<TabId, LiveOrSuspendedTab>,
    reader_hosts: HashMap<TabId, Rc<WebViewHost>>,
    hints_active_tab: Option<TabId>,
    sweeper: Option<MemorySweeper>,
    sweep_tick_count: u32,
    updater: Option<UpdaterBridge>,
    update_state: UpdateUiState,
    startup_update_timer: Option<Retained<NSTimer>>,
    key_monitor: Option<Retained<AnyObject>>,
    status_timer: Option<Retained<NSTimer>>,
    fullscreen_exit_layout_timer: Option<Retained<NSTimer>>,
    status_toast: Option<String>,

    zen_mode: bool,
    zen_omnibar_temp: bool,
    omnibar_editing: bool,
    omnibar_engine_badge: Option<String>,

    autocomplete_visible: bool,
    autocomplete_items: Vec<AutocompleteItem>,
    autocomplete_selected: Option<usize>,
    autocomplete_row_subviews: Vec<Retained<NSView>>,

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
                if ctrl.state.borrow().switcher_visible {
                    ctrl.rebuild_switcher_rows();
                }
                if ctrl.state.borrow().autocomplete_visible {
                    ctrl.rebuild_autocomplete_rows();
                }
            }
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_views();
                ctrl.rebuild_tab_strip();
                if ctrl.state.borrow().switcher_visible {
                    ctrl.rebuild_switcher_rows();
                }
            }
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_views();
                ctrl.rebuild_tab_strip();
                if ctrl.state.borrow().switcher_visible {
                    ctrl.rebuild_switcher_rows();
                }
            }
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_traffic_lights();
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_traffic_lights();
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.layout_traffic_lights();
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
        #[unsafe(method(controlTextDidBeginEditing:))]
        fn control_text_did_begin_editing(&self, notification: &NSNotification) {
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
                ctrl.on_omnibar_begin_editing();
            }
        }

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
                TAG_OMNIBAR => ctrl.on_omnibar_text_changed(),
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

        #[unsafe(method(onHome:))]
        fn on_home(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::GoHome);
            }
        }

        #[unsafe(method(onShield:))]
        fn on_shield(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::ToggleShield);
            }
        }

        #[unsafe(method(onToggleTheme:))]
        fn on_toggle_theme(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::ToggleTheme);
            }
        }

        #[unsafe(method(onInstallUpdate:))]
        fn on_install_update(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::InstallUpdate);
            }
        }

        #[unsafe(method(onNewTab:))]
        fn on_new_tab(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::NewTab);
            }
        }

        #[unsafe(method(onPrevTab:))]
        fn on_prev_tab(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::PrevTab);
            }
        }

        #[unsafe(method(onNextTab:))]
        fn on_next_tab(&self, _sender: Option<&AnyObject>) {
            if let Some(ctrl) = self.ivars().controller.upgrade() {
                ctrl.handle_command(Command::NextTab);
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
                    ctrl.run_after_exiting_fullscreen(move |c| c.activate_tab(TabId(raw as u64)));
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
                    ctrl.run_after_exiting_fullscreen(move |c| c.close_tab(TabId(raw as u64)));
                }
            }
        }

        #[unsafe(method(onToggleMuteTab:))]
        fn on_toggle_mute_tab(&self, sender: Option<&AnyObject>) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            if let Some(btn) = sender.and_then(|s| s.downcast_ref::<NSControl>()) {
                let raw = btn.tag();
                if raw > 0 {
                    ctrl.toggle_mute_tab(TabId(raw as u64));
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

        #[unsafe(method(onAutocompleteRowClick:))]
        fn on_autocomplete_row_click(&self, sender: Option<&AnyObject>) {
            let Some(ctrl) = self.ivars().controller.upgrade() else {
                return;
            };
            if let Some(btn) = sender.and_then(|s| s.downcast_ref::<NSControl>()) {
                let idx = btn.tag();
                if idx >= 0 {
                    ctrl.execute_autocomplete_index(idx as usize);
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

/// Owns the native AppKit browser window, Cyber-Classical Editorial chrome, tab strip, overlays,
/// `drieice://` scheme handler, and tab lifecycle.
pub struct BrowserWindowController {
    mtm: MainThreadMarker,
    services: Rc<SharedServices>,
    ui: UiHandles,
    delegate: Retained<WindowDelegateHandler>,
    scheme_handler: Retained<DrieIceSchemeHandler>,
    state: RefCell<BrowserState>,
}

impl BrowserWindowController {
    pub fn new(
        mtm: MainThreadMarker,
        services: Rc<SharedServices>,
        restore_session: bool,
        cascade_origin: Option<NSPoint>,
    ) -> Rc<Self> {
        let controller = Rc::new_cyclic(|weak: &Weak<BrowserWindowController>| {
            let delegate = WindowDelegateHandler::new(mtm, weak.clone());
            let (initial_theme, tab_manager) = {
                let cfg = services.config.borrow();
                (cfg.theme, TabManager::from_config(&cfg))
            };
            let ui = build_ui(mtm, &delegate, weak.clone(), initial_theme);
            if let Some(origin) = cascade_origin {
                ui.window.setFrameOrigin(origin);
            }

            let state_weak = weak.clone();
            let state_provider: Rc<dyn Fn() -> String> = Rc::new(move || {
                state_weak
                    .upgrade()
                    .map(|ctrl| ctrl.build_state_json())
                    .unwrap_or_else(|| "{}".to_string())
            });
            let scheme_handler = DrieIceSchemeHandler::new(mtm, state_provider);

            let state = BrowserState {
                tab_manager,
                tabs: HashMap::new(),
                reader_hosts: HashMap::new(),
                hints_active_tab: None,
                sweeper: None,
                sweep_tick_count: 0,
                updater: None,
                update_state: UpdateUiState::Idle,
                startup_update_timer: None,
                key_monitor: None,
                status_timer: None,
                fullscreen_exit_layout_timer: None,
                status_toast: None,
                zen_mode: false,
                zen_omnibar_temp: false,
                omnibar_editing: false,
                omnibar_engine_badge: None,
                autocomplete_visible: false,
                autocomplete_items: Vec::new(),
                autocomplete_selected: None,
                autocomplete_row_subviews: Vec::new(),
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
                services: services.clone(),
                ui,
                delegate,
                scheme_handler,
                state: RefCell::new(state),
            }
        });

        controller.install_key_monitor();
        controller.start_memory_sweeper();
        controller.init_updater();
        controller.apply_theme();

        let restored = restore_session && controller.restore_saved_session();
        if !restored {
            let (homepage, ephemeral) = {
                let cfg = controller.services.config.borrow();
                (cfg.homepage.clone(), cfg.ephemeral_by_default)
            };
            controller.open_tab(&homepage, ephemeral, true);
        }

        controller.layout_views();
        controller.bring_overlays_to_front();
        controller.rebuild_tab_strip();
        controller.sync_chrome_for_active_tab();

        let auto_check = controller.services.config.borrow().auto_check_updates;
        if auto_check && restore_session {
            controller.schedule_startup_update_check();
        }

        controller
    }

    pub fn window_key(&self) -> usize {
        (&*self.ui.window as *const NSWindow) as usize
    }

    pub fn window_frame(&self) -> NSRect {
        self.ui.window.frame()
    }

    pub fn show(&self) {
        self.ui.window.makeKeyAndOrderFront(None);
        self.layout_traffic_lights();
    }

    /// Saves all non-ephemeral tabs in this window into `~/.config/drieice/session.json`.
    pub fn persist_session(&self) {
        let (tabs, active_id, split_companion_id, split_ratio) = {
            let st = self.state.borrow();
            let split = st.tab_manager.split_state();
            (
                st.tab_manager.tabs().to_vec(),
                st.tab_manager.active_id(),
                split.map(|s| s.companion_tab_id()),
                split.map(|s| s.ratio),
            )
        };
        if let Some(session) = SavedSession::from_tabs_with_split(
            &tabs,
            active_id,
            split_companion_id,
            split_ratio,
            now_epoch_secs(),
        ) {
            let _ = session.save();
        } else {
            let _ = SavedSession::clear();
        }
    }

    /// Opens an external URL delivered via macOS `application:openURLs:` in a new foreground tab.
    pub fn open_external_url(self: &Rc<Self>, url: &str) {
        let target_url = url.to_string();
        self.run_after_exiting_fullscreen(move |ctrl| {
            ctrl.dismiss_switcher(false);
            ctrl.dismiss_autocomplete();
            let ephemeral = ctrl.services.config.borrow().ephemeral_by_default;
            ctrl.open_tab(&target_url, ephemeral, true);
        });
    }

    /// Repaints this window when another window toggles Parchment / Obsidian theme.
    pub fn on_external_theme_changed(&self, theme: ThemePreference) {
        if self.state.borrow().is_torn_down {
            return;
        }
        self.apply_theme();
        self.push_theme_to_internal_pages(theme);
    }

    /// Updates live status pill and internal folios when shared downloads/history/bookmarks/config change.
    pub fn on_shared_state_changed(&self) {
        if self.state.borrow().is_torn_down {
            return;
        }
        let (max_warm, idle_secs, blocker_enabled) = {
            let cfg = self.services.config.borrow();
            (cfg.max_warm_tabs, cfg.idle_suspend_secs, cfg.blocker_enabled)
        };
        {
            let mut st = self.state.borrow_mut();
            st.tab_manager.set_limits(max_warm, idle_secs);
            st.tab_manager.set_default_shield_enabled(blocker_enabled);
        }
        self.layout_views();
        self.update_status_pill();
        self.notify_internal_pages_state_changed();
    }

    /// Restores saved session pre-suspended: ONLY `active_index` (plus optional split companion)
    /// instantiates a live `WKWebView`; all other restored tabs start `TabLifecycle::Suspended`
    /// for `<50 ms` startup!
    fn restore_saved_session(self: &Rc<Self>) -> bool {
        let Some(session) = SavedSession::load() else {
            return false;
        };
        if session.tabs.is_empty() {
            return false;
        }
        if session.tabs.len() == 1 && is_newtab_url(&session.tabs[0].url) {
            return false;
        }

        let active_idx = session.active_index.min(session.tabs.len() - 1);
        let companion_idx = session
            .split_companion_index
            .filter(|&idx| idx < session.tabs.len() && idx != active_idx);
        let mut active_tab_info: Option<(TabId, String, bool)> = None;
        let mut companion_tab_info: Option<(TabId, String, bool)> = None;
        let mut suspended_ids: Vec<TabId> = Vec::with_capacity(session.tabs.len().saturating_sub(1));

        {
            let mut st = self.state.borrow_mut();
            for (idx, saved) in session.tabs.iter().enumerate() {
                let is_active = idx == active_idx;
                let is_companion = companion_idx == Some(idx);
                let id = st.tab_manager.open_tab(&saved.url, false, is_active);
                st.tab_manager
                    .update_metadata(id, Some(saved.title.clone()), Some(saved.url.clone()));
                if saved.is_pinned {
                    st.tab_manager.toggle_pin(id);
                }
                if let Some(rec) = st.tab_manager.get(id) {
                    if rec.is_shield_enabled != saved.is_shield_enabled {
                        st.tab_manager.toggle_shield(id);
                    }
                }
                if is_active {
                    active_tab_info = Some((id, saved.url.clone(), saved.is_shield_enabled));
                } else if is_companion {
                    companion_tab_info = Some((id, saved.url.clone(), saved.is_shield_enabled));
                } else {
                    suspended_ids.push(id);
                }
            }
            if let (Some((active_id, _, _)), Some((comp_id, _, _))) =
                (&active_tab_info, &companion_tab_info)
            {
                st.tab_manager
                    .enter_split(*active_id, *comp_id, SplitPane::Left);
                if let Some(ratio) = session.split_ratio {
                    st.tab_manager.set_split_ratio(ratio);
                }
            }
            // Mark all non-visible restored tabs suspended AFTER `active_idx` (and split companion)
            // are active so tab 0 (which `open_tab` initially activated when `active_id` was None)
            // transitions cleanly to `TabLifecycle::Suspended`.
            for id in suspended_ids {
                st.tab_manager.mark_suspended(id);
                st.tabs.insert(
                    id,
                    LiveOrSuspendedTab::Suspended {
                        interaction_state: None,
                    },
                );
            }
        }

        if let Some((active_id, url, shield_enabled)) = active_tab_info {
            let host = self.create_live_webview(active_id, false, shield_enabled);
            self.state
                .borrow_mut()
                .tabs
                .insert(active_id, LiveOrSuspendedTab::Live(host.clone()));
            if !url.trim().is_empty() && !url.eq_ignore_ascii_case("about:blank") {
                host.load_url(&url);
            }

            if let Some((comp_id, comp_url, comp_shield)) = companion_tab_info {
                let comp_host = self.create_live_webview(comp_id, false, comp_shield);
                self.state
                    .borrow_mut()
                    .tabs
                    .insert(comp_id, LiveOrSuspendedTab::Live(comp_host.clone()));
                if !comp_url.trim().is_empty() && !comp_url.eq_ignore_ascii_case("about:blank") {
                    comp_host.load_url(&comp_url);
                }
            }

            self.sync_visible_webviews();
            self.bring_overlays_to_front();
            self.focus_active_webview();
            return true;
        }
        false
    }

    /// Tears down timers, event monitors, delegates, and all live `WebViewHost` instances cleanly.
    pub fn teardown(&self) {
        let (
            sweeper,
            updater,
            startup_timer,
            key_monitor,
            status_timer,
            fs_layout_timer,
            live_hosts,
        ) = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            // Persist non-ephemeral tabs (and optional split companion) before tearing down.
            let tabs_snapshot = st.tab_manager.tabs().to_vec();
            let active_snapshot = st.tab_manager.active_id();
            let split_snapshot = st.tab_manager.split_state();
            if let Some(session) = SavedSession::from_tabs_with_split(
                &tabs_snapshot,
                active_snapshot,
                split_snapshot.map(|s| s.companion_tab_id()),
                split_snapshot.map(|s| s.ratio),
                now_epoch_secs(),
            ) {
                let _ = session.save();
            }

            st.is_torn_down = true;
            st.hints_active_tab = None;
            let sweeper = st.sweeper.take();
            let updater = st.updater.take();
            let startup_timer = st.startup_update_timer.take();
            let key_monitor = st.key_monitor.take();
            let status_timer = st.status_timer.take();
            let fs_layout_timer = st.fullscreen_exit_layout_timer.take();
            let mut live_hosts = Vec::new();
            for (_, tab) in st.tabs.drain() {
                if let LiveOrSuspendedTab::Live(host) = tab {
                    live_hosts.push(host);
                }
            }
            for (_, reader_host) in st.reader_hosts.drain() {
                live_hosts.push(reader_host);
            }
            st.tab_strip_subviews.clear();
            st.switcher_row_subviews.clear();
            st.autocomplete_row_subviews.clear();
            (
                sweeper,
                updater,
                startup_timer,
                key_monitor,
                status_timer,
                fs_layout_timer,
                live_hosts,
            )
        };

        if let Some(mut s) = sweeper {
            s.stop();
        }
        if let Some(mut u) = updater {
            u.stop();
        }
        if let Some(timer) = startup_timer {
            timer.invalidate();
        }
        if let Some(timer) = status_timer {
            timer.invalidate();
        }
        if let Some(timer) = fs_layout_timer {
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
            host.teardown();
        }

        (self.services.on_window_closed)(self.window_key());
    }

    /// Runs `action` immediately if no visible tab (including split panes) is in HTML5 Element
    /// Fullscreen; otherwise cleanly dismisses WebKit's fullscreen presentation first so switching,
    /// opening, closing, or overlaying tabs never strands a black fullscreen backdrop.
    fn run_after_exiting_fullscreen(self: &Rc<Self>, action: impl FnOnce(Rc<Self>) + 'static) {
        if self.state.borrow().is_torn_down {
            return;
        }
        let visible_hosts: Vec<Rc<WebViewHost>> = {
            let st = self.state.borrow();
            let mut ids = Vec::with_capacity(2);
            if let Some(split) = st.tab_manager.split_state() {
                ids.push(split.left_id);
                ids.push(split.right_id);
            } else if let Some(aid) = st.tab_manager.active_id() {
                ids.push(aid);
            }
            let mut hosts = Vec::with_capacity(ids.len() * 2);
            for id in ids {
                if let Some(LiveOrSuspendedTab::Live(h)) = st.tabs.get(&id) {
                    hosts.push(h.clone());
                }
                if let Some(r) = st.reader_hosts.get(&id) {
                    hosts.push(r.clone());
                }
            }
            hosts
        };
        for host in visible_hosts {
            let in_fullscreen = host.is_in_fullscreen();
            if in_fullscreen {
                let weak = Rc::downgrade(self);
                host.exit_fullscreen_then(move || {
                    if let Some(ctrl) = weak.upgrade() {
                        if !ctrl.state.borrow().is_torn_down {
                            ctrl.layout_views();
                            action(ctrl);
                        }
                    }
                });
                return;
            }
        }
        action(Rc::clone(self));
    }

    /// Dispatches high-level keyboard/menu commands.
    pub fn handle_command(self: &Rc<Self>, cmd: Command) {
        if self.state.borrow().is_torn_down {
            return;
        }

        match cmd {
            Command::NewWindow => {
                (self.services.on_request_new_window)();
            }
            Command::CloseWindow => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.ui.window.performClose(None);
                });
            }
            Command::OpenHistory => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    let existing = {
                        let st = ctrl.state.borrow();
                        st.tab_manager
                            .tabs()
                            .iter()
                            .find(|t| is_system_url(&t.url))
                            .map(|t| t.id)
                    };
                    if let Some(id) = existing {
                        ctrl.activate_tab(id);
                        ctrl.navigate_active_tab(SYSTEM_HISTORY_URL);
                    } else {
                        let ephemeral = ctrl.services.config.borrow().ephemeral_by_default;
                        ctrl.open_tab(SYSTEM_HISTORY_URL, ephemeral, true);
                    }
                });
            }
            Command::FocusOmnibar => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_find_bar_with_focus(false);
                    ctrl.focus_omnibar();
                });
            }
            Command::NewTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_find_bar_with_focus(false);
                    let (homepage, ephemeral) = {
                        let cfg = ctrl.services.config.borrow();
                        (cfg.homepage.clone(), cfg.ephemeral_by_default)
                    };
                    ctrl.open_tab(&homepage, ephemeral, true);
                    ctrl.focus_omnibar();
                });
            }
            Command::NewPrivateTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_find_bar_with_focus(false);
                    let homepage = ctrl.services.config.borrow().homepage.clone();
                    ctrl.open_tab(&homepage, true, true);
                    ctrl.focus_omnibar();
                });
            }
            Command::CloseTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    let active_id = ctrl.state.borrow().tab_manager.active_id();
                    if let Some(id) = active_id {
                        ctrl.close_tab(id);
                    }
                });
            }
            Command::ReopenClosedTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.reopen_closed_tab();
                });
            }
            Command::SwitchToTab(idx) => {
                self.run_after_exiting_fullscreen(move |ctrl| {
                    let target = {
                        let st = ctrl.state.borrow();
                        if idx >= 8 {
                            st.tab_manager.tabs().last().map(|t| t.id)
                        } else {
                            st.tab_manager.tabs().get(idx).map(|t| t.id)
                        }
                    };
                    if let Some(id) = target {
                        ctrl.activate_tab(id);
                    }
                });
            }
            Command::NextTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    let next_id = {
                        let st = ctrl.state.borrow();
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
                        ctrl.activate_tab(id);
                    }
                });
            }
            Command::PrevTab => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    let prev_id = {
                        let st = ctrl.state.borrow();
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
                        ctrl.activate_tab(id);
                    }
                });
            }
            Command::Back => {
                if let Some(host) = self.active_live_host() {
                    host.go_back();
                }
            }
            Command::Forward => {
                if let Some(host) = self.active_live_host() {
                    host.go_forward();
                }
            }
            Command::Reload => {
                if let Some(host) = self.active_live_host() {
                    host.reload();
                }
            }
            Command::ReloadFromOrigin => {
                if let Some(host) = self.active_live_host() {
                    host.reload_from_origin();
                }
            }
            Command::FindInPage => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.show_find_bar();
                });
            }
            Command::QuickSwitcher => {
                let visible = self.state.borrow().switcher_visible;
                if visible {
                    self.dismiss_switcher(true);
                } else {
                    self.run_after_exiting_fullscreen(|ctrl| {
                        ctrl.dismiss_find_bar_with_focus(false);
                        ctrl.show_switcher();
                    });
                }
            }
            Command::ZoomIn => {
                if let Some(host) = self.active_visible_host() {
                    let cur = host.page_zoom();
                    let next = (cur + ZOOM_STEP).min(ZOOM_MAX);
                    host.set_page_zoom(next);
                    self.show_status_toast(format!("ZOOM {}%", (next * 100.0).round() as i32));
                }
            }
            Command::ZoomOut => {
                if let Some(host) = self.active_visible_host() {
                    let cur = host.page_zoom();
                    let next = (cur - ZOOM_STEP).max(ZOOM_MIN);
                    host.set_page_zoom(next);
                    self.show_status_toast(format!("ZOOM {}%", (next * 100.0).round() as i32));
                }
            }
            Command::ZoomReset => {
                if let Some(host) = self.active_visible_host() {
                    host.set_page_zoom(1.0);
                    self.show_status_toast("ZOOM 100%".to_string());
                }
            }
            Command::SuspendInactiveTabs => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.suspend_all_inactive_tabs();
                });
            }
            Command::ToggleShield => {
                self.toggle_shield_for_active_tab();
            }
            Command::ToggleChrome => {
                self.toggle_zen_mode();
            }
            Command::ToggleDevTools => {
                if let Some(host) = self.active_live_host() {
                    let next = !host.developer_extras();
                    host.set_developer_extras(next);
                    let msg = if next {
                        "INSPECTOR ON"
                    } else {
                        "INSPECTOR OFF"
                    };
                    self.show_status_toast(msg.to_string());
                }
            }
            Command::ToggleTheme => {
                let (next_theme, cfg_to_save) = {
                    let mut cfg = self.services.config.borrow_mut();
                    cfg.theme = cfg.theme.toggled();
                    (cfg.theme, cfg.clone())
                };
                let _ = cfg_to_save.save();
                (self.services.on_broadcast_theme)(next_theme);
                self.show_status_toast(match next_theme {
                    ThemePreference::Parchment => "PARCHMENT".to_string(),
                    ThemePreference::Obsidian => "OBSIDIAN".to_string(),
                });
            }
            Command::OpenSystemLedger => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    let existing = {
                        let st = ctrl.state.borrow();
                        st.tab_manager
                            .tabs()
                            .iter()
                            .find(|t| is_system_url(&t.url))
                            .map(|t| t.id)
                    };
                    if let Some(id) = existing {
                        ctrl.activate_tab(id);
                    } else {
                        let ephemeral = ctrl.services.config.borrow().ephemeral_by_default;
                        ctrl.open_tab(SYSTEM_URL, ephemeral, true);
                    }
                });
            }
            Command::ToggleBookmark => {
                enum BookmarkAttempt {
                    Updated(bool, BrowserConfig),
                    InternalFolio,
                    None,
                }
                let active = {
                    let st = self.state.borrow();
                    st.tab_manager
                        .active_tab()
                        .map(|t| (t.title.clone(), t.url.clone()))
                };
                let outcome = match active {
                    Some((_, url))
                        if url.trim().is_empty()
                            || url.eq_ignore_ascii_case("about:blank")
                            || is_internal_url(&url) =>
                    {
                        BookmarkAttempt::InternalFolio
                    }
                    Some((title, url)) => {
                        let mut cfg = self.services.config.borrow_mut();
                        let added = cfg.toggle_bookmark(title, url);
                        BookmarkAttempt::Updated(added, cfg.clone())
                    }
                    None => BookmarkAttempt::None,
                };
                match outcome {
                    BookmarkAttempt::Updated(added, cfg) => {
                        let _ = cfg.save();
                        (self.services.on_broadcast_state)();
                        self.show_status_toast(if added {
                            "BOOKMARKED".to_string()
                        } else {
                            "BOOKMARK REMOVED".to_string()
                        });
                    }
                    BookmarkAttempt::InternalFolio => {
                        self.show_status_toast("FOLIO NOT BOOKMARKED".to_string());
                    }
                    BookmarkAttempt::None => {}
                }
            }
            Command::CopyCurrentUrl => {
                let url = self
                    .state
                    .borrow()
                    .tab_manager
                    .active_tab()
                    .map(|t| t.url.clone());
                if let Some(url) = url {
                    let pb = NSPasteboard::generalPasteboard();
                    pb.clearContents();
                    let _ = pb.setString_forType(&NSString::from_str(&url), unsafe {
                        NSPasteboardTypeString
                    });
                    self.show_status_toast("URL COPIED".to_string());
                }
            }
            Command::TogglePinTab => {
                let pinned = {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager
                        .active_id()
                        .and_then(|id| st.tab_manager.toggle_pin(id))
                };
                if let Some(is_pinned) = pinned {
                    self.persist_session();
                    self.rebuild_tab_strip();
                    self.notify_internal_pages_state_changed();
                    self.show_status_toast(if is_pinned {
                        "TAB PINNED".to_string()
                    } else {
                        "TAB UNPINNED".to_string()
                    });
                }
            }
            Command::GoHome => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.navigate_active_tab(NEWTAB_URL);
                });
            }
            Command::CheckForUpdates => {
                self.start_update_check(true);
            }
            Command::InstallUpdate => {
                self.prompt_and_install_update();
            }
            Command::OpenSettings => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_autocomplete();
                    let existing = {
                        let st = ctrl.state.borrow();
                        st.tab_manager
                            .tabs()
                            .iter()
                            .find(|t| is_settings_url(&t.url))
                            .map(|t| t.id)
                    };
                    if let Some(id) = existing {
                        ctrl.activate_tab(id);
                    } else {
                        let ephemeral = ctrl.services.config.borrow().ephemeral_by_default;
                        ctrl.open_tab(SETTINGS_URL, ephemeral, true);
                    }
                });
            }
            Command::ToggleReaderMode => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_autocomplete();
                    ctrl.dismiss_link_hints();
                    let active_info = {
                        let st = ctrl.state.borrow();
                        st.tab_manager.active_tab().map(|t| {
                            let has_reader = st.reader_hosts.contains_key(&t.id);
                            let host = match st.tabs.get(&t.id) {
                                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                                _ => None,
                            };
                            (t.id, has_reader, t.url.clone(), host)
                        })
                    };
                    let Some((active_id, has_reader, url, host_opt)) = active_info else {
                        return;
                    };
                    if has_reader {
                        ctrl.exit_reader_mode(active_id);
                        ctrl.show_status_toast("READER OFF".to_string());
                    } else if is_http_url(&url) {
                        if let Some(host) = host_opt {
                            let script_path = resolve_public_dir().join("scripts/reader.js");
                            match fs::read_to_string(&script_path) {
                                Ok(script) => {
                                    host.evaluate_js_in_client_world(&script);
                                }
                                Err(_) => {
                                    ctrl.show_status_toast("READER UNAVAILABLE".to_string());
                                }
                            }
                        } else {
                            ctrl.show_status_toast("READER UNAVAILABLE".to_string());
                        }
                    } else {
                        ctrl.show_status_toast("READER UNAVAILABLE".to_string());
                    }
                });
            }
            Command::ToggleLinkHints => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_find_bar_with_focus(false);
                    ctrl.dismiss_autocomplete();
                    ctrl.focus_active_webview();
                    let Some(host) = ctrl.active_visible_host() else {
                        return;
                    };
                    let theme = ctrl.services.config.borrow().theme.as_str();
                    let script_path = resolve_public_dir().join("scripts/hints.js");
                    if let Ok(script) = fs::read_to_string(&script_path) {
                        let combined = format!(
                            "{script}\n; window.__drieiceHints && window.__drieiceHints.toggle(\"{theme}\");"
                        );
                        host.evaluate_js_in_client_world(&combined);
                    }
                });
            }
            Command::ToggleSplitView => {
                self.run_after_exiting_fullscreen(|ctrl| {
                    ctrl.dismiss_switcher(false);
                    ctrl.dismiss_autocomplete();
                    ctrl.dismiss_link_hints();

                    let already_split = ctrl.state.borrow().tab_manager.split_state().is_some();
                    if already_split {
                        let demoted = ctrl.state.borrow_mut().tab_manager.exit_split();
                        if let Some(comp_id) = demoted {
                            ctrl.set_tab_hidden(comp_id, true);
                        }
                        ctrl.sync_visible_webviews();
                        ctrl.layout_views();
                        ctrl.sync_chrome_for_active_tab();
                        ctrl.rebuild_tab_strip();
                        ctrl.persist_session();
                        ctrl.notify_internal_pages_state_changed();
                        ctrl.focus_active_webview();
                        ctrl.show_status_toast("SPLIT OFF".to_string());
                        return;
                    }

                    let split_plan = {
                        let st = ctrl.state.borrow();
                        let tabs = st.tab_manager.tabs();
                        if tabs.len() >= 2 {
                            let active_idx = st
                                .tab_manager
                                .active_id()
                                .and_then(|aid| st.tab_manager.index_of(aid))
                                .unwrap_or(0);
                            let active_id = tabs[active_idx].id;
                            let comp_idx = (active_idx + 1) % tabs.len();
                            let comp_id = tabs[comp_idx].id;
                            let comp_needs_rehydrate = tabs[comp_idx].lifecycle
                                == TabLifecycle::Suspended
                                || matches!(
                                    st.tabs.get(&comp_id),
                                    Some(LiveOrSuspendedTab::Suspended { .. }) | None
                                );
                            Some((active_id, Some((comp_id, comp_needs_rehydrate))))
                        } else if tabs.len() == 1 {
                            Some((tabs[0].id, None))
                        } else {
                            None
                        }
                    };

                    match split_plan {
                        Some((active_id, Some((comp_id, comp_needs_rehydrate)))) => {
                            if comp_needs_rehydrate {
                                ctrl.rehydrate_tab(comp_id);
                            }
                            ctrl.state.borrow_mut().tab_manager.enter_split(
                                active_id,
                                comp_id,
                                SplitPane::Left,
                            );
                            ctrl.sync_visible_webviews();
                            ctrl.layout_views();
                            ctrl.bring_overlays_to_front();
                            ctrl.sync_chrome_for_active_tab();
                            ctrl.rebuild_tab_strip();
                            ctrl.persist_session();
                            ctrl.notify_internal_pages_state_changed();
                            ctrl.focus_active_webview();
                            ctrl.show_status_toast("SPLIT FOLIO".to_string());
                        }
                        Some((existing_id, None)) => {
                            let (homepage, ephemeral) = {
                                let cfg = ctrl.services.config.borrow();
                                (cfg.homepage.clone(), cfg.ephemeral_by_default)
                            };
                            let new_id = ctrl.open_tab(&homepage, ephemeral, false);
                            ctrl.state.borrow_mut().tab_manager.enter_split(
                                existing_id,
                                new_id,
                                SplitPane::Right,
                            );
                            ctrl.sync_visible_webviews();
                            ctrl.layout_views();
                            ctrl.bring_overlays_to_front();
                            ctrl.sync_chrome_for_active_tab();
                            ctrl.rebuild_tab_strip();
                            ctrl.persist_session();
                            ctrl.notify_internal_pages_state_changed();
                            ctrl.focus_omnibar();
                            ctrl.show_status_toast("SPLIT FOLIO".to_string());
                        }
                        None => {}
                    }
                });
            }
            Command::SwitchSplitPane => {
                self.dismiss_link_hints();
                let switched = self.state.borrow_mut().tab_manager.switch_split_pane();
                if switched.is_some() {
                    self.update_split_focus_colors();
                    self.sync_chrome_for_active_tab();
                    self.rebuild_tab_strip();
                    self.persist_session();
                    self.notify_internal_pages_state_changed();
                    self.focus_active_webview();
                }
            }
            Command::ToggleMuteTab => {
                let active_id = self.state.borrow().tab_manager.active_id();
                if let Some(id) = active_id {
                    self.toggle_mute_tab(id);
                }
            }
            Command::Escape => {
                self.handle_escape();
            }
        }
    }

    fn build_state_json(&self) -> String {
        let st = self.state.borrow();
        let cfg = self.services.config.borrow();
        let rss_mb = current_rss_bytes().map(|bytes| {
            let mb = bytes as f64 / (1024.0 * 1024.0);
            (mb * 10.0).round() / 10.0
        });
        let split_state = st.tab_manager.split_state();
        let tabs = st
            .tab_manager
            .tabs()
            .iter()
            .map(|t| EditorialTabPayload {
                id: t.id.0,
                title: t.title.clone(),
                url: t.url.clone(),
                lifecycle: match t.lifecycle {
                    TabLifecycle::Active => "active",
                    TabLifecycle::Warm => "warm",
                    TabLifecycle::Suspended => "suspended",
                },
                is_ephemeral: t.is_ephemeral,
                is_pinned: t.is_pinned,
                is_shield_enabled: t.is_shield_enabled,
                is_playing_media: t.is_playing_media,
                is_muted: t.is_muted,
                is_reader_mode: st.reader_hosts.contains_key(&t.id),
                split_pane: split_state.and_then(|s| s.pane_for(t.id)).map(|p| match p {
                    SplitPane::Left => "left",
                    SplitPane::Right => "right",
                }),
            })
            .collect();

        let downloads: Vec<EditorialDownloadPayload> = self
            .services
            .downloads
            .records()
            .into_iter()
            .map(|r| {
                let (state_str, error) = match r.state {
                    DownloadState::InProgress => ("in_progress", None),
                    DownloadState::Completed => ("completed", None),
                    DownloadState::Failed(msg) => ("failed", Some(msg)),
                };
                EditorialDownloadPayload {
                    id: r.id,
                    filename: r.filename,
                    url: r.url,
                    dest_path: r.dest_path,
                    received_bytes: r.received_bytes,
                    total_bytes: r.total_bytes,
                    state: state_str,
                    error,
                }
            })
            .collect();

        let history: Vec<HistoryEntry> = self
            .services
            .history
            .borrow()
            .recent(30)
            .into_iter()
            .cloned()
            .collect();

        let update = match &st.update_state {
            UpdateUiState::Idle => EditorialUpdatePayload {
                status: "idle",
                latest_version: None,
                release_url: None,
                notes: None,
                message: None,
            },
            UpdateUiState::Checking { .. } => EditorialUpdatePayload {
                status: "checking",
                latest_version: None,
                release_url: None,
                notes: None,
                message: Some("Checking GitHub releases…".to_string()),
            },
            UpdateUiState::UpToDate { latest } => EditorialUpdatePayload {
                status: "up_to_date",
                latest_version: Some(latest.clone()),
                release_url: None,
                notes: None,
                message: Some(format!("Up to date (v{APP_VERSION})")),
            },
            UpdateUiState::Available(info) => EditorialUpdatePayload {
                status: "available",
                latest_version: Some(info.version.clone()),
                release_url: Some(info.html_url.clone()),
                notes: Some(info.notes.clone()),
                message: Some(format!("New release available: v{}", info.version)),
            },
            UpdateUiState::Downloading { release, stage } => EditorialUpdatePayload {
                status: "downloading",
                latest_version: Some(release.version.clone()),
                release_url: Some(release.html_url.clone()),
                notes: Some(release.notes.clone()),
                message: Some(stage.clone()),
            },
            UpdateUiState::Error { message, release } => EditorialUpdatePayload {
                status: "error",
                latest_version: release.as_ref().map(|r| r.version.clone()),
                release_url: release.as_ref().map(|r| r.html_url.clone()),
                notes: release.as_ref().map(|r| r.notes.clone()),
                message: Some(message.clone()),
            },
        };

        let config = EditorialConfigPayload {
            search_engine_template: cfg.search_engine_template.clone(),
            homepage: cfg.homepage.clone(),
            max_warm_tabs: cfg.max_warm_tabs,
            idle_suspend_secs: cfg.idle_suspend_secs,
            blocker_enabled: cfg.blocker_enabled,
            auto_hide_single_tab: cfg.auto_hide_single_tab,
            ephemeral_by_default: cfg.ephemeral_by_default,
            theme: cfg.theme.as_str(),
            bookmarks: cfg.bookmarks.clone(),
            search_engines: cfg.search_engines.clone(),
            restore_session: cfg.restore_session,
            record_history: cfg.record_history,
            auto_check_updates: cfg.auto_check_updates,
            update_repo: cfg.update_repo.clone(),
            config_path: config_path().to_string_lossy().to_string(),
        };

        let payload = EditorialStatePayload {
            version: APP_VERSION,
            theme: cfg.theme.as_str(),
            rss_mb,
            blocker_rule_count: self.services.blocker_rule_count.get(),
            blocker_cache_id: self.services.blocker_cache_id.borrow().clone(),
            max_warm_tabs: cfg.max_warm_tabs,
            idle_suspend_secs: cfg.idle_suspend_secs,
            bookmarks: cfg.bookmarks.clone(),
            search_engines: cfg.search_engines.clone(),
            tabs,
            downloads,
            history,
            update,
            config,
        };
        serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string())
    }

    fn init_updater(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let bridge = UpdaterBridge::new(self.mtm, move |event| {
            if let Some(ctrl) = weak.upgrade() {
                ctrl.handle_updater_event(event);
            }
        });
        self.state.borrow_mut().updater = Some(bridge);
    }

    fn schedule_startup_update_check(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(ctrl) = weak.upgrade() {
                ctrl.state.borrow_mut().startup_update_timer = None;
                if !ctrl.state.borrow().is_torn_down {
                    ctrl.start_update_check(false);
                }
            }
        });
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                STARTUP_UPDATE_DELAY_SECS,
                false,
                &block,
            )
        };
        self.state.borrow_mut().startup_update_timer = Some(timer);
    }

    fn start_update_check(self: &Rc<Self>, manual: bool) {
        let start_result = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            if matches!(st.update_state, UpdateUiState::Downloading { .. }) {
                return;
            }
            let repo = self.services.config.borrow().update_repo.clone();
            let res = st
                .updater
                .as_mut()
                .ok_or_else(|| "Updater not initialized".to_string())
                .and_then(|u| u.check_for_updates(repo));
            if res.is_ok() {
                st.update_state = UpdateUiState::Checking { manual };
            }
            res
        };

        match start_result {
            Ok(()) => {
                if manual {
                    self.show_status_toast("CHECKING UPDATES…".to_string());
                }
                self.notify_internal_pages_state_changed();
            }
            Err(err) => {
                if manual {
                    self.show_status_toast(err.to_uppercase());
                }
            }
        }
    }

    fn handle_updater_event(self: &Rc<Self>, event: UpdaterEvent) {
        if self.state.borrow().is_torn_down {
            return;
        }

        match event {
            UpdaterEvent::CheckFinished(result) => {
                let was_manual = matches!(
                    self.state.borrow().update_state,
                    UpdateUiState::Checking { manual: true }
                );
                match result {
                    Ok(UpdateCheckOutcome::UpToDate { latest, .. }) => {
                        self.state.borrow_mut().update_state = UpdateUiState::UpToDate { latest };
                        self.update_top_bar_update_cell();
                        self.notify_internal_pages_state_changed();
                        if was_manual {
                            self.show_status_toast(format!("UP TO DATE (v{APP_VERSION})"));
                        }
                    }
                    Ok(UpdateCheckOutcome::Available(info)) => {
                        self.state.borrow_mut().update_state = UpdateUiState::Available(info);
                        self.update_top_bar_update_cell();
                        self.notify_internal_pages_state_changed();
                        if was_manual {
                            self.prompt_and_install_update();
                        }
                    }
                    Err(err) => {
                        self.state.borrow_mut().update_state = UpdateUiState::Error {
                            message: err,
                            release: None,
                        };
                        self.update_top_bar_update_cell();
                        self.notify_internal_pages_state_changed();
                        if was_manual {
                            self.show_status_toast("UPDATE CHECK FAILED".to_string());
                        }
                    }
                }
            }
            UpdaterEvent::DownloadProgress(stage) => {
                {
                    let mut st = self.state.borrow_mut();
                    if let UpdateUiState::Downloading { stage: ref mut s, .. } = st.update_state {
                        *s = stage.clone();
                    }
                }
                self.show_status_toast(stage);
                self.notify_internal_pages_state_changed();
            }
            UpdaterEvent::ReadyToRelaunch(result) => match result {
                Ok(staged_app) => match spawn_swap_and_relaunch(&staged_app) {
                    Ok(_) => {
                        let app = NSApplication::sharedApplication(self.mtm);
                        app.terminate(None);
                    }
                    Err(err) => {
                        {
                            let mut st = self.state.borrow_mut();
                            let release = match &st.update_state {
                                UpdateUiState::Downloading { release, .. } => Some(release.clone()),
                                _ => None,
                            };
                            st.update_state = UpdateUiState::Error {
                                message: err,
                                release,
                            };
                        }
                        self.update_top_bar_update_cell();
                        self.notify_internal_pages_state_changed();
                        self.show_status_toast("UPGRADE FAILED".to_string());
                    }
                },
                Err(err) => {
                    {
                        let mut st = self.state.borrow_mut();
                        let release = match &st.update_state {
                            UpdateUiState::Downloading { release, .. } => Some(release.clone()),
                            _ => None,
                        };
                        st.update_state = UpdateUiState::Error {
                            message: err,
                            release,
                        };
                    }
                    self.update_top_bar_update_cell();
                    self.notify_internal_pages_state_changed();
                    self.show_status_toast("UPDATE FAILED".to_string());
                }
            },
        }
    }

    fn prompt_and_install_update(self: &Rc<Self>) {
        let maybe_release = {
            let st = self.state.borrow();
            match &st.update_state {
                UpdateUiState::Available(info) => Some(info.clone()),
                UpdateUiState::Error {
                    release: Some(info),
                    ..
                } => Some(info.clone()),
                UpdateUiState::Downloading { .. } => return,
                _ => None,
            }
        };

        let Some(release) = maybe_release else {
            self.start_update_check(true);
            return;
        };

        let alert = NSAlert::new(self.mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str("DrieIce Update Available"));

        let trimmed_notes = trim_release_notes(&release.notes, 480);
        let body = if trimmed_notes.is_empty() {
            format!(
                "DrieIce v{APP_VERSION} → v{}\n\nReady to download, verify SHA-256, and relaunch.",
                release.version
            )
        } else {
            format!(
                "DrieIce v{APP_VERSION} → v{}\n\n{trimmed_notes}",
                release.version
            )
        };
        alert.setInformativeText(&NSString::from_str(&body));
        alert.addButtonWithTitle(&NSString::from_str("Upgrade & Relaunch"));
        alert.addButtonWithTitle(&NSString::from_str("Later"));

        let response = alert.runModal();
        if response != NSAlertFirstButtonReturn {
            return;
        }

        let start_res = {
            let mut st = self.state.borrow_mut();
            let res = st
                .updater
                .as_mut()
                .ok_or_else(|| "Updater not initialized".to_string())
                .and_then(|u| u.download_and_stage_update(release.clone()));
            if res.is_ok() {
                st.update_state = UpdateUiState::Downloading {
                    stage: format!("DOWNLOADING v{}…", release.version),
                    release: release.clone(),
                };
            }
            res
        };

        match start_res {
            Ok(()) => {
                self.update_top_bar_update_cell();
                self.show_status_toast(format!("DOWNLOADING v{}…", release.version));
                self.notify_internal_pages_state_changed();
            }
            Err(err) => {
                self.state.borrow_mut().update_state = UpdateUiState::Error {
                    message: err.clone(),
                    release: Some(release),
                };
                self.update_top_bar_update_cell();
                self.show_status_toast("UPDATE FAILED".to_string());
                self.notify_internal_pages_state_changed();
            }
        }
    }

    fn update_top_bar_update_cell(&self) {
        let theme = self.services.config.borrow().theme;
        let label_opt = {
            let st = self.state.borrow();
            match &st.update_state {
                UpdateUiState::Available(info) => Some(format!("[UPDATE v{}]", info.version)),
                _ => None,
            }
        };

        let p = EditorialPalette::for_theme(theme);
        match label_opt {
            Some(label) => {
                self.ui.update_btn.setAttributedTitle(&tracked_label_aligned(
                    &label,
                    &mono_medium(10.5),
                    &p.accent_cobalt,
                    0.8,
                    NSTextAlignment::Center,
                    NSLineBreakMode::ByClipping,
                ));
                self.ui.update_btn.setHidden(false);
                self.ui.div_right_update.setHidden(false);
            }
            None => {
                self.ui.update_btn.setHidden(true);
                self.ui.div_right_update.setHidden(true);
            }
        }
        self.layout_top_bar_contents();
    }

    fn push_theme_to_internal_pages(&self, theme: ThemePreference) {
        let script = format!(
            "window.__drieiceSetTheme && window.__drieiceSetTheme(\"{}\");",
            theme.as_str()
        );
        self.eval_js_on_internal_tabs(&script);

        let reader_hosts: Vec<Rc<WebViewHost>> = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
            st.reader_hosts.values().cloned().collect()
        };
        for host in reader_hosts {
            host.evaluate_js(&script);
        }
    }

    fn notify_internal_pages_state_changed(&self) {
        self.eval_js_on_internal_tabs(
            "window.__drieiceRefreshState && window.__drieiceRefreshState();",
        );
    }

    fn eval_js_on_internal_tabs(&self, script: &str) {
        let internal_hosts: Vec<Rc<WebViewHost>> = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
            st.tab_manager
                .tabs()
                .iter()
                .filter(|t| is_internal_url(&t.url))
                .filter_map(|t| match st.tabs.get(&t.id) {
                    Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                    _ => None,
                })
                .collect()
        };

        for host in internal_hosts {
            host.evaluate_js(script);
        }
    }

    fn apply_theme(&self) {
        let (theme, blocker_default) = {
            let cfg = self.services.config.borrow();
            (cfg.theme, cfg.blocker_enabled)
        };
        let (omnibar_editing, can_back, can_fwd, shield_enabled) = {
            let st = self.state.borrow();
            let shield = st
                .tab_manager
                .active_tab()
                .map(|t| t.is_shield_enabled)
                .unwrap_or(blocker_default);
            (
                st.omnibar_editing,
                st.current_can_go_back,
                st.current_can_go_forward,
                shield,
            )
        };
        let p = EditorialPalette::for_theme(theme);

        // Window appearance & chrome backdrop
        self.ui.window.setAppearance(window_appearance(theme).as_deref());
        self.ui.window.setBackgroundColor(Some(&p.bg_base));

        // Top chrome bar & Swiss grid hairlines
        self.ui.top_bar.setFillColor(&p.bg_base);
        self.ui.top_separator.setFillColor(&p.rule_strong);
        self.ui.progress_bar.setFillColor(&p.accent_cobalt);

        for div in [
            &self.ui.div_left_1,
            &self.ui.div_left_2,
            &self.ui.div_left_3,
            &self.ui.div_left_4,
            &self.ui.div_right_update,
            &self.ui.div_right_1,
            &self.ui.div_right_2,
        ] {
            div.setFillColor(&p.rule_hairline);
        }

        // Nav arrows & Didone DRIEICE stamp
        let nav_font = mono_medium(13.0);
        let back_color = if can_back { &p.ink_primary } else { &p.ink_muted };
        let fwd_color = if can_fwd { &p.ink_primary } else { &p.ink_muted };
        self.ui.back_btn.setAttributedTitle(&tracked_label_aligned(
            "←",
            &nav_font,
            back_color,
            0.0,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));
        self.ui
            .forward_btn
            .setAttributedTitle(&tracked_label_aligned(
                "→",
                &nav_font,
                fwd_color,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));

        let brand_font = serif_display(14.0);
        self.ui.brand_btn.setAttributedTitle(&tracked_label_aligned(
            "DRIEICE",
            &brand_font,
            &p.ink_primary,
            2.0,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));

        // Omnibar cell
        self.ui.omnibar_box.setFillColor(&p.bg_paper);
        self.apply_omnibar_border(&p, omnibar_editing);
        self.ui.omnibar.setTextColor(Some(&p.ink_primary));
        self.ui
            .omnibar
            .setPlaceholderAttributedString(Some(&tracked_label(
                "ENTER URL OR QUERY — ⌘L",
                &mono_regular(11.0),
                &p.ink_muted,
                1.0,
            )));

        // Status cell
        self.ui.status_pill.setFillColor(&p.bg_recessed);
        self.ui.status_pill.setBorderColor(&p.rule_hairline);
        self.ui.status_label.setTextColor(Some(&p.ink_muted));

        // Shield cell
        self.apply_shield_button_style(&p, shield_enabled);

        // Theme toggle cell ([☾] in Parchment, [☀] in Obsidian)
        let theme_glyph = match theme {
            ThemePreference::Parchment => "[☾]",
            ThemePreference::Obsidian => "[☀]",
        };
        self.ui.theme_btn.setAttributedTitle(&tracked_label_aligned(
            theme_glyph,
            &mono_medium(11.5),
            &p.ink_primary,
            0.5,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));

        // Tab strip
        self.ui.tab_strip.setFillColor(&p.bg_base);
        self.ui.tab_strip_separator.setFillColor(&p.rule_strong);

        // Inline Find Bar
        self.ui.find_bar.setFillColor(&p.bg_base);
        self.ui.find_bar.setBorderColor(&p.rule_strong);
        self.ui
            .find_prefix
            .setAttributedStringValue(&tracked_label(
                "FIND /",
                &mono_medium(10.5),
                &p.accent_cobalt,
                1.0,
            ));
        self.ui.find_field.setTextColor(Some(&p.ink_primary));
        self.ui
            .find_field
            .setPlaceholderAttributedString(Some(&tracked_label(
                "SEARCH PAGE...",
                &mono_regular(11.0),
                &p.ink_muted,
                0.8,
            )));
        for div in [&self.ui.find_div_1, &self.ui.find_div_2, &self.ui.find_div_3] {
            div.setFillColor(&p.rule_hairline);
        }
        let find_btn_font = mono_medium(12.0);
        self.ui
            .find_prev_btn
            .setAttributedTitle(&tracked_label_aligned(
                "←",
                &find_btn_font,
                &p.ink_primary,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
        self.ui
            .find_next_btn
            .setAttributedTitle(&tracked_label_aligned(
                "→",
                &find_btn_font,
                &p.ink_primary,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
        self.ui
            .find_close_btn
            .setAttributedTitle(&tracked_label_aligned(
                "×",
                &find_btn_font,
                &p.ink_muted,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));

        // Quick Switcher (opaque 0px Swiss sheet)
        self.ui.switcher_container.setFillColor(&p.bg_base);
        self.ui.switcher_container.setBorderColor(&p.rule_strong);
        self.ui.switcher_header.setFillColor(&p.bg_recessed);
        self.ui.switcher_header_rule.setFillColor(&p.rule_hairline);
        self.ui
            .switcher_title
            .setAttributedStringValue(&tracked_label(
                "Index & Commands",
                &serif_display(16.0),
                &p.ink_primary,
                -0.2,
            ));
        self.ui
            .switcher_esc
            .setAttributedStringValue(&tracked_label_aligned(
                "ESC",
                &mono_medium(10.0),
                &p.ink_muted,
                1.2,
                NSTextAlignment::Right,
                NSLineBreakMode::ByClipping,
            ));
        self.ui.switcher_input_box.setFillColor(&p.bg_paper);
        self.ui.switcher_prompt.setTextColor(Some(&p.accent_cobalt));
        self.ui.switcher_field.setTextColor(Some(&p.ink_primary));
        self.ui
            .switcher_field
            .setPlaceholderAttributedString(Some(&tracked_label(
                "FILTER TABS OR COMMANDS...",
                &mono_regular(11.5),
                &p.ink_muted,
                1.0,
            )));
        self.ui.switcher_divider.setFillColor(&p.rule_strong);

        self.ui.autocomplete_container.setFillColor(&p.bg_base);
        self.ui
            .autocomplete_container
            .setBorderColor(&p.rule_strong);

        self.update_split_focus_colors();
        self.rebuild_tab_strip();
        self.rebuild_switcher_rows();
        self.rebuild_autocomplete_rows();
        self.update_top_bar_update_cell();
        self.update_status_pill();
    }

    fn apply_omnibar_border(&self, p: &EditorialPalette, focused: bool) {
        if focused {
            self.ui.omnibar_box.setBorderWidth(1.5);
            self.ui.omnibar_box.setBorderColor(&p.accent_cobalt);
        } else {
            self.ui.omnibar_box.setBorderWidth(1.0);
            self.ui.omnibar_box.setBorderColor(&p.rule_hairline);
        }
    }

    fn apply_shield_button_style(&self, p: &EditorialPalette, enabled: bool) {
        let (label, color) = if enabled {
            ("[SHIELD: ON]", &p.accent_cobalt)
        } else {
            ("[SHIELD: OFF]", &p.ink_muted)
        };
        self.ui.shield_btn.setAttributedTitle(&tracked_label_aligned(
            label,
            &mono_medium(10.5),
            color,
            0.8,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));
    }

    fn install_key_monitor(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event_ptr.as_ref() };
            let Some(ctrl) = weak.upgrade() else {
                return event_ptr.as_ptr();
            };

            // Dismiss Quick Switcher or Omnibar Autocomplete, cleanly focus omnibar before
            // field-editor `insertText:` transactions, or focus the clicked split pane.
            if event.r#type() == NSEventType::LeftMouseDown {
                if let Some(ev_win) = event.window(ctrl.mtm) {
                    let ev_key = (&*ev_win as *const NSWindow) as usize;
                    if ev_key != ctrl.window_key() {
                        return event_ptr.as_ptr();
                    }
                }
                let pt = event.locationInWindow();
                let had_switcher = ctrl.state.borrow().switcher_visible;
                if had_switcher {
                    let frame = ctrl.ui.switcher_container.frame();
                    let inside = pt.x >= frame.origin.x
                        && pt.x <= frame.origin.x + frame.size.width
                        && pt.y >= frame.origin.y
                        && pt.y <= frame.origin.y + frame.size.height;
                    if !inside {
                        ctrl.dismiss_switcher(false);
                    }
                }

                let top_visible = !ctrl.ui.top_bar.isHidden();
                let inside_omni = if top_visible {
                    let omni_pt = ctrl.ui.omnibar_box.convertPoint_fromView(pt, None);
                    let b = ctrl.ui.omnibar_box.bounds();
                    omni_pt.x >= 0.0
                        && omni_pt.x <= b.size.width
                        && omni_pt.y >= 0.0
                        && omni_pt.y <= b.size.height
                } else {
                    false
                };

                let had_autocomplete = ctrl.state.borrow().autocomplete_visible;
                if had_autocomplete {
                    let ac_frame = ctrl.ui.autocomplete_container.frame();
                    let inside_ac = pt.x >= ac_frame.origin.x
                        && pt.x <= ac_frame.origin.x + ac_frame.size.width
                        && pt.y >= ac_frame.origin.y
                        && pt.y <= ac_frame.origin.y + ac_frame.size.height;
                    if !inside_ac && !inside_omni {
                        ctrl.dismiss_autocomplete();
                    }
                }

                // Clicking an unfocused omnibar swaps to the full URL and selects all BEFORE
                // AppKit starts a field-editor `insertText:` transaction (prevents NSRangeException).
                if !had_switcher && inside_omni && ctrl.ui.omnibar.currentEditor().is_none() {
                    ctrl.focus_omnibar();
                    return std::ptr::null_mut();
                }

                // In Dual-Folio Split View, clicking the unfocused half switches focus cleanly
                // while letting the mouse event pass through untouched to the webpage.
                if !had_switcher && !had_autocomplete {
                    let (split_opt, find_visible) = {
                        let st = ctrl.state.borrow();
                        (st.tab_manager.split_state(), st.find_visible)
                    };
                    if let Some(split) = split_opt {
                        let web_pt = ctrl.ui.web_container.convertPoint_fromView(pt, None);
                        let web_bounds = ctrl.ui.web_container.bounds();
                        let inside_web = web_pt.x >= 0.0
                            && web_pt.x <= web_bounds.size.width
                            && web_pt.y >= 0.0
                            && web_pt.y <= web_bounds.size.height;
                        let inside_find = if find_visible {
                            let f = ctrl.ui.find_bar.frame();
                            web_pt.x >= f.origin.x
                                && web_pt.x <= f.origin.x + f.size.width
                                && web_pt.y >= f.origin.y
                                && web_pt.y <= f.origin.y + f.size.height
                        } else {
                            false
                        };
                        let div_frame = ctrl.ui.split_divider.frame();
                        let inside_divider = web_pt.x >= div_frame.origin.x
                            && web_pt.x <= div_frame.origin.x + div_frame.size.width
                            && web_pt.y >= div_frame.origin.y
                            && web_pt.y <= div_frame.origin.y + div_frame.size.height;

                        if inside_web && !inside_find && !inside_divider {
                            let w = web_bounds.size.width;
                            let left_w = ((w - 1.0) * split.ratio)
                                .round()
                                .clamp(160.0, (w - 161.0).max(160.0));
                            if (web_pt.x - left_w).abs() > SPLIT_DIVIDER_HIT_WIDTH * 0.5 {
                                let clicked_pane = if web_pt.x < left_w {
                                    SplitPane::Left
                                } else {
                                    SplitPane::Right
                                };
                                if clicked_pane != split.focused_pane {
                                    ctrl.focus_split_pane(clicked_pane);
                                }
                            }
                        }
                    }
                }

                return event_ptr.as_ptr();
            }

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
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::LeftMouseDown,
                &block,
            )
        };
        self.state.borrow_mut().key_monitor = monitor;
    }

    fn start_memory_sweeper(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let sweeper = MemorySweeper::start(self.mtm, MEDIA_POLL_INTERVAL_SECS, move || {
            if let Some(ctrl) = weak.upgrade() {
                ctrl.on_periodic_tick();
            }
        });
        self.state.borrow_mut().sweeper = Some(sweeper);
    }

    fn on_periodic_tick(self: &Rc<Self>) {
        let run_sweep = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.sweep_tick_count = st.sweep_tick_count.wrapping_add(1);
            st.sweep_tick_count.is_multiple_of(SWEEP_EVERY_N_TICKS)
        };
        self.poll_media_playback_states();
        if run_sweep {
            self.run_memory_sweep();
        }
    }

    fn poll_media_playback_states(self: &Rc<Self>) {
        let live_tabs: Vec<(TabId, Rc<WebViewHost>)> = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
            st.tabs
                .iter()
                .filter_map(|(&id, tab)| match tab {
                    LiveOrSuspendedTab::Live(h) => Some((id, h.clone())),
                    LiveOrSuspendedTab::Suspended { .. } => None,
                })
                .collect()
        };

        for (tab_id, host) in live_tabs {
            if host.is_in_fullscreen() {
                continue;
            }
            let weak = Rc::downgrade(self);
            host.request_media_playback_state(move |playing| {
                let Some(ctrl) = weak.upgrade() else {
                    return;
                };
                let changed = {
                    let mut st = ctrl.state.borrow_mut();
                    if st.is_torn_down {
                        return;
                    }
                    st.tab_manager
                        .set_media_playing(tab_id, playing)
                        .unwrap_or(false)
                };
                if changed {
                    ctrl.rebuild_tab_strip();
                    ctrl.notify_internal_pages_state_changed();
                }
            });
        }
    }

    pub fn on_content_rules_ready(&self, rule_list: Retained<WKContentRuleList>) {
        let hosts_to_attach: Vec<Rc<WebViewHost>> = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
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
            host.set_content_rule_list(Some(&rule_list));
        }
        self.notify_internal_pages_state_changed();
    }

    fn create_live_webview(
        self: &Rc<Self>,
        tab_id: TabId,
        ephemeral: bool,
        shield_enabled: bool,
    ) -> Rc<WebViewHost> {
        let rule_list = if shield_enabled {
            self.services.rule_list.borrow().clone()
        } else {
            None
        };

        let weak = Rc::downgrade(self);
        let host = WebViewHost::new(
            self.mtm,
            tab_id,
            ephemeral,
            rule_list.as_deref(),
            Some(&self.scheme_handler),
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

        Rc::new(host)
    }

    fn create_reader_webview(self: &Rc<Self>, tab_id: TabId) -> Rc<WebViewHost> {
        let weak = Rc::downgrade(self);
        let host = WebViewHost::new(
            self.mtm,
            tab_id,
            true,
            None,
            Some(&self.scheme_handler),
            move |id, event| {
                if let Some(ctrl) = weak.upgrade() {
                    ctrl.handle_reader_webview_event(id, event);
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

        Rc::new(host)
    }

    fn navigate_active_tab(self: &Rc<Self>, url: &str) {
        let active_id = self.state.borrow().tab_manager.active_id();
        if let Some(id) = active_id {
            self.navigate_tab(id, url);
        }
    }

    fn navigate_tab(self: &Rc<Self>, id: TabId, url: &str) {
        self.exit_reader_mode(id);
        let host = {
            let st = self.state.borrow();
            match st.tabs.get(&id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            }
        };
        if let Some(host) = host {
            let is_active = {
                let mut st = self.state.borrow_mut();
                st.tab_manager
                    .update_metadata(id, None, Some(url.to_string()));
                if st.hints_active_tab == Some(id) {
                    st.hints_active_tab = None;
                }
                st.tab_manager.active_id() == Some(id)
            };
            host.load_url(url);
            if is_active {
                self.sync_omnibar_text();
                self.focus_active_webview();
            }
            self.rebuild_tab_strip();
        }
    }

    fn open_tab(self: &Rc<Self>, url: &str, is_ephemeral: bool, activate: bool) -> TabId {
        if activate {
            self.dismiss_link_hints();
        }
        let blocker_default = self.services.config.borrow().blocker_enabled;
        let (tab_id, shield_enabled) = {
            let mut st = self.state.borrow_mut();
            let id = st.tab_manager.open_tab(url, is_ephemeral, activate);
            let shield = st
                .tab_manager
                .get(id)
                .map(|t| t.is_shield_enabled)
                .unwrap_or(blocker_default);
            (id, shield)
        };

        let host = self.create_live_webview(tab_id, is_ephemeral, shield_enabled);
        let (is_now_active, is_now_visible) = {
            let mut st = self.state.borrow_mut();
            st.tabs
                .insert(tab_id, LiveOrSuspendedTab::Live(host.clone()));
            (
                st.tab_manager.active_id() == Some(tab_id),
                st.tab_manager.is_visible_tab(tab_id),
            )
        };

        self.sync_visible_webviews();

        if !url.trim().is_empty() && !url.eq_ignore_ascii_case("about:blank") {
            host.load_url(url);
        }

        self.run_memory_sweep();
        self.persist_session();
        self.layout_views();
        if is_now_visible {
            self.bring_overlays_to_front();
        }
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.notify_internal_pages_state_changed();

        if is_now_active {
            self.focus_active_webview();
        }

        tab_id
    }

    fn activate_tab(self: &Rc<Self>, id: TabId) {
        self.dismiss_link_hints();
        let prev_lifecycle = {
            let mut st = self.state.borrow_mut();
            st.tab_manager.activate_tab(id)
        };

        let Some(prev_lifecycle) = prev_lifecycle else {
            return;
        };

        let needs_rehydrate = prev_lifecycle == TabLifecycle::Suspended
            || matches!(
                self.state.borrow().tabs.get(&id),
                Some(LiveOrSuspendedTab::Suspended { .. }) | None
            );
        if needs_rehydrate {
            self.rehydrate_tab(id);
        }

        self.sync_visible_webviews();
        self.run_memory_sweep();
        self.persist_session();
        self.layout_views();
        self.bring_overlays_to_front();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.notify_internal_pages_state_changed();
        self.focus_active_webview();
    }

    fn rehydrate_tab(self: &Rc<Self>, id: TabId) {
        let (saved_state, tab_url, is_ephemeral, is_shield_enabled, is_muted) = {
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
            (
                saved,
                rec.url,
                rec.is_ephemeral,
                rec.is_shield_enabled,
                rec.is_muted,
            )
        };

        let host = self.create_live_webview(id, is_ephemeral, is_shield_enabled);
        if is_muted {
            host.set_muted(true);
        }
        self.state
            .borrow_mut()
            .tabs
            .insert(id, LiveOrSuspendedTab::Live(host.clone()));

        if let Some(interaction_state) = saved_state {
            host.restore_interaction_state(&interaction_state);
        } else if !tab_url.trim().is_empty() && !tab_url.eq_ignore_ascii_case("about:blank") {
            host.load_url(&tab_url);
        }
    }

    fn close_tab(self: &Rc<Self>, id: TabId) {
        let (removed_tab, removed_reader, new_active, is_empty) = {
            let mut st = self.state.borrow_mut();
            if st.tab_manager.close_tab(id).is_none() {
                return;
            }
            if st.hints_active_tab == Some(id) {
                st.hints_active_tab = None;
            }
            let removed = st.tabs.remove(&id);
            let removed_reader = st.reader_hosts.remove(&id);
            let new_active = st.tab_manager.active_id();
            let empty = st.tab_manager.is_empty();
            (removed, removed_reader, new_active, empty)
        };

        if let Some(reader_host) = removed_reader {
            reader_host.teardown();
        }
        if let Some(LiveOrSuspendedTab::Live(host)) = removed_tab {
            host.teardown();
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
            }
        }

        self.sync_visible_webviews();
        self.persist_session();
        self.layout_views();
        self.bring_overlays_to_front();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.notify_internal_pages_state_changed();
        self.focus_active_webview();
    }

    fn reopen_closed_tab(self: &Rc<Self>) {
        self.dismiss_link_hints();
        let reopened_info = {
            let mut st = self.state.borrow_mut();
            let Some(new_id) = st.tab_manager.reopen_closed_tab() else {
                return;
            };
            st.tab_manager.get(new_id).cloned()
        };

        let Some(rec) = reopened_info else {
            return;
        };

        let host = self.create_live_webview(rec.id, rec.is_ephemeral, rec.is_shield_enabled);
        self.state
            .borrow_mut()
            .tabs
            .insert(rec.id, LiveOrSuspendedTab::Live(host.clone()));

        if !rec.url.trim().is_empty() && !rec.url.eq_ignore_ascii_case("about:blank") {
            host.load_url(&rec.url);
        }

        self.sync_visible_webviews();
        self.run_memory_sweep();
        self.persist_session();
        self.layout_views();
        self.bring_overlays_to_front();
        self.rebuild_tab_strip();
        self.sync_chrome_for_active_tab();
        self.notify_internal_pages_state_changed();
        self.focus_active_webview();
    }

    fn suspend_tab_ids(&self, ids: &[TabId]) -> usize {
        let mut count = 0;
        for &id in ids {
            let (live_host, reader_host) = {
                let mut st = self.state.borrow_mut();
                let Some(rec) = st.tab_manager.get(id) else {
                    continue;
                };
                if st.tab_manager.is_visible_tab(id)
                    || rec.is_pinned
                    || (rec.is_playing_media && !rec.is_muted)
                {
                    continue;
                }
                let live = match st.tabs.remove(&id) {
                    Some(LiveOrSuspendedTab::Live(host)) => Some(host),
                    Some(other) => {
                        st.tabs.insert(id, other);
                        None
                    }
                    None => None,
                };
                let reader = if live.is_some() {
                    if st.hints_active_tab == Some(id) {
                        st.hints_active_tab = None;
                    }
                    st.reader_hosts.remove(&id)
                } else {
                    None
                };
                (live, reader)
            };

            if let Some(reader) = reader_host {
                reader.teardown();
            }

            if let Some(host) = live_host {
                let interaction_state = host.snapshot_interaction_state();
                host.teardown();
                drop(host);

                let mut st = self.state.borrow_mut();
                st.tabs
                    .insert(id, LiveOrSuspendedTab::Suspended { interaction_state });
                st.tab_manager.mark_suspended(id);
                st.tab_manager.set_media_playing(id, false);
                count += 1;
            }
        }
        count
    }

    fn run_memory_sweep(self: &Rc<Self>) {
        let candidates: Vec<(TabId, Rc<WebViewHost>)> = {
            let st = self.state.borrow();
            if st.is_torn_down {
                return;
            }
            st.tab_manager
                .evaluate_suspensions(Instant::now())
                .into_iter()
                .filter_map(|id| match st.tabs.get(&id) {
                    Some(LiveOrSuspendedTab::Live(h)) => Some((id, h.clone())),
                    _ => None,
                })
                .collect()
        };
        if candidates.is_empty() {
            return;
        }

        for (tab_id, host) in candidates {
            let weak = Rc::downgrade(self);
            host.request_media_playback_state(move |playing| {
                let Some(ctrl) = weak.upgrade() else {
                    return;
                };
                let (should_suspend, media_changed) = {
                    let mut st = ctrl.state.borrow_mut();
                    if st.is_torn_down {
                        return;
                    }
                    let changed = st
                        .tab_manager
                        .set_media_playing(tab_id, playing)
                        .unwrap_or(false);
                    let Some(rec) = st.tab_manager.get(tab_id) else {
                        return;
                    };
                    let eligible = !st.tab_manager.is_visible_tab(tab_id)
                        && !rec.is_pinned
                        && rec.lifecycle != TabLifecycle::Suspended
                        && (!playing || rec.is_muted);
                    (eligible, changed)
                };

                if should_suspend {
                    let suspended = ctrl.suspend_tab_ids(&[tab_id]);
                    if suspended > 0 {
                        ctrl.rebuild_tab_strip();
                        ctrl.update_status_pill();
                        ctrl.notify_internal_pages_state_changed();
                        return;
                    }
                }
                if media_changed {
                    ctrl.rebuild_tab_strip();
                    ctrl.notify_internal_pages_state_changed();
                }
            });
        }
    }

    fn suspend_all_inactive_tabs(self: &Rc<Self>) {
        let ids = self.state.borrow_mut().tab_manager.suspend_all_inactive();
        let count = self.suspend_tab_ids(&ids);
        self.rebuild_tab_strip();
        self.notify_internal_pages_state_changed();
        let msg = match count {
            0 => "NO INACTIVE TABS".to_string(),
            1 => "SUSPENDED 1 TAB".to_string(),
            n => format!("SUSPENDED {n} TABS"),
        };
        self.show_status_toast(msg);
    }

    fn toggle_shield_for_active_tab(self: &Rc<Self>) {
        let rules = self.services.rule_list.borrow().clone();
        let Some((enabled, host)) = ({
            let mut st = self.state.borrow_mut();
            let active_id = st.tab_manager.active_id();
            active_id.and_then(|id| {
                let enabled = st.tab_manager.toggle_shield(id)?;
                let host = match st.tabs.get(&id) {
                    Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                    _ => None,
                };
                Some((enabled, host))
            })
        }) else {
            return;
        };

        if let Some(host) = host {
            host.set_content_rule_list(if enabled { rules.as_deref() } else { None });
            host.reload();
        }

        self.persist_session();
        self.sync_chrome_for_active_tab();
        self.notify_internal_pages_state_changed();
        self.show_status_toast(if enabled {
            "SHIELD ON".to_string()
        } else {
            "SHIELD PAUSED".to_string()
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
                self.persist_session();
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
                let theme = self.services.config.borrow().theme;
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
                    self.update_nav_buttons(theme, can_go_back, can_go_forward);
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
            WebViewEvent::InternalAction(payload) => {
                self.handle_internal_action(&payload);
            }
            WebViewEvent::ReaderAction(payload) => {
                self.handle_reader_action(tab_id, &payload);
            }
            WebViewEvent::ClientAction(payload) => {
                self.handle_client_action(tab_id, &payload);
            }
            WebViewEvent::NavigationStarted => {
                let had_reader = self.state.borrow().reader_hosts.contains_key(&tab_id);
                if had_reader {
                    self.exit_reader_mode(tab_id);
                }
                let mut st = self.state.borrow_mut();
                if st.hints_active_tab == Some(tab_id) {
                    st.hints_active_tab = None;
                }
            }
            WebViewEvent::FullscreenChanged(in_fullscreen) => {
                if in_fullscreen {
                    self.cancel_post_fullscreen_layout();
                } else {
                    self.schedule_post_fullscreen_layout();
                }
            }
            WebViewEvent::NavigationCommitted { url, title } => {
                let (is_ephemeral, is_active) = {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager
                        .update_metadata(tab_id, Some(title.clone()), Some(url.clone()));
                    let eph = st
                        .tab_manager
                        .get(tab_id)
                        .map(|t| t.is_ephemeral)
                        .unwrap_or(false);
                    (eph, st.tab_manager.active_id() == Some(tab_id))
                };
                self.persist_session();
                self.rebuild_tab_strip();
                if is_active {
                    self.sync_window_title();
                    self.sync_omnibar_text();
                }
                let record_history = self.services.config.borrow().record_history;
                if !is_ephemeral && record_history {
                    let recorded = self.services.history.borrow_mut().record_visit(
                        &url,
                        &title,
                        now_epoch_secs(),
                    );
                    if recorded {
                        let _ = self.services.history.borrow().save();
                        (self.services.on_broadcast_state)();
                    }
                }
            }
            WebViewEvent::DownloadStarted(download) => {
                self.services.downloads.attach_download(download);
                self.show_status_toast("DOWNLOADING…".to_string());
            }
        }
    }

    fn handle_reader_webview_event(self: &Rc<Self>, tab_id: TabId, event: WebViewEvent) {
        if self.state.borrow().is_torn_down {
            return;
        }
        match event {
            WebViewEvent::ReaderAction(payload) => {
                self.handle_reader_action(tab_id, &payload);
            }
            WebViewEvent::ClientAction(payload) => {
                self.handle_client_action(tab_id, &payload);
            }
            WebViewEvent::OpenInNewTab { url, background } => {
                if is_safe_reader_url(&url) {
                    let ephemeral = self
                        .state
                        .borrow()
                        .tab_manager
                        .get(tab_id)
                        .map(|t| t.is_ephemeral)
                        .unwrap_or(false);
                    self.open_tab(&url, ephemeral, !background);
                }
            }
            WebViewEvent::FullscreenChanged(in_fullscreen) => {
                if in_fullscreen {
                    self.cancel_post_fullscreen_layout();
                } else {
                    self.schedule_post_fullscreen_layout();
                }
            }
            _ => {}
        }
    }

    fn cancel_post_fullscreen_layout(&self) {
        let prev_timer = self
            .state
            .borrow_mut()
            .fullscreen_exit_layout_timer
            .take();
        if let Some(t) = prev_timer {
            t.invalidate();
        }
    }

    /// Defers post-fullscreen layout and visible-overlay reconciliation out of WebKit's
    /// synchronous `fullscreenState` KVO callback so `[CATransaction commit]`,
    /// `updateRenderingWithForcedRepaint`, and `_webViewPlaceholder` teardown finish
    /// undisturbed.
    fn schedule_post_fullscreen_layout(self: &Rc<Self>) {
        let prev_timer = {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.fullscreen_exit_layout_timer.take()
        };
        if let Some(t) = prev_timer {
            t.invalidate();
        }

        let weak = Rc::downgrade(self);
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            let Some(ctrl) = weak.upgrade() else {
                return;
            };
            let is_torn_down = {
                let mut st = ctrl.state.borrow_mut();
                st.fullscreen_exit_layout_timer = None;
                st.is_torn_down
            };
            if !is_torn_down {
                ctrl.layout_views();
                ctrl.bring_overlays_to_front();
            }
        });

        // SAFETY: Main-thread one-shot `NSTimer` holding only a `Weak` controller reference
        // (zero retain cycles) and invalidated on teardown or re-schedule.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                FULLSCREEN_EXIT_LAYOUT_DELAY_SECS,
                false,
                &block,
            )
        };
        self.state.borrow_mut().fullscreen_exit_layout_timer = Some(timer);
    }

    fn handle_reader_action(self: &Rc<Self>, tab_id: TabId, payload: &str) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        let Some(action) = val.get("action").and_then(|v| v.as_str()) else {
            return;
        };
        match action {
            "reader_exit" => {
                if self.exit_reader_mode(tab_id) {
                    self.show_status_toast("READER OFF".to_string());
                }
            }
            "reader_navigate" => {
                let Some(url) = val.get("url").and_then(|v| v.as_str()) else {
                    return;
                };
                if !is_safe_reader_url(url) {
                    return;
                }
                let background = val
                    .get("background")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if background {
                    let ephemeral = self
                        .state
                        .borrow()
                        .tab_manager
                        .get(tab_id)
                        .map(|t| t.is_ephemeral)
                        .unwrap_or(false);
                    self.open_tab(url, ephemeral, false);
                } else {
                    self.navigate_tab(tab_id, url);
                }
            }
            "toggle_theme" => {
                self.handle_command(Command::ToggleTheme);
            }
            _ => {}
        }
    }

    fn handle_client_action(self: &Rc<Self>, tab_id: TabId, payload: &str) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        let Some(action) = val.get("action").and_then(|v| v.as_str()) else {
            return;
        };

        match action {
            "reader_extracted" => {
                let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let doc_val = val.get("document");
                if !ok {
                    self.show_status_toast("NO ARTICLE FOUND".to_string());
                    return;
                }
                let Some(doc_val) = doc_val else {
                    self.show_status_toast("NO ARTICLE FOUND".to_string());
                    return;
                };
                let tab_is_live = {
                    let st = self.state.borrow();
                    matches!(st.tabs.get(&tab_id), Some(LiveOrSuspendedTab::Live(_)))
                        && st.tab_manager.get(tab_id).is_some()
                };
                if !tab_is_live {
                    return;
                }
                let Ok(doc_json) = serde_json::to_string(doc_val) else {
                    self.show_status_toast("NO ARTICLE FOUND".to_string());
                    return;
                };
                match parse_reader_document(&doc_json) {
                    Ok(doc) => {
                        let theme = self.services.config.borrow().theme;
                        let html = render_reader_folio(&doc, theme);
                        let reader_host = self.create_reader_webview(tab_id);
                        reader_host.load_html_string(&html, READER_BASE_URL);

                        let old_reader = {
                            let mut st = self.state.borrow_mut();
                            if st.is_torn_down {
                                Some(reader_host)
                            } else {
                                st.reader_hosts.insert(tab_id, reader_host)
                            }
                        };
                        if let Some(old) = old_reader {
                            old.teardown();
                        }
                        if self.state.borrow().is_torn_down {
                            return;
                        }

                        self.sync_visible_webviews();
                        self.layout_views();
                        self.bring_overlays_to_front();
                        if self.state.borrow().tab_manager.active_id() == Some(tab_id) {
                            self.focus_active_webview();
                        }
                        self.rebuild_tab_strip();
                        self.notify_internal_pages_state_changed();
                        self.show_status_toast("READER ON".to_string());
                    }
                    Err(_) => {
                        self.show_status_toast("NO ARTICLE FOUND".to_string());
                    }
                }
            }
            "hint_state" => {
                let active = val.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
                let mut st = self.state.borrow_mut();
                if active {
                    st.hints_active_tab = Some(tab_id);
                } else if st.hints_active_tab == Some(tab_id) {
                    st.hints_active_tab = None;
                }
            }
            "hint_open_tab" => {
                if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                    if is_safe_reader_url(url) || is_internal_url(url) {
                        let background = val
                            .get("background")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let ephemeral = self
                            .state
                            .borrow()
                            .tab_manager
                            .get(tab_id)
                            .map(|t| t.is_ephemeral)
                            .unwrap_or(false);
                        self.open_tab(url, ephemeral, !background);
                    }
                }
            }
            "hint_copy" => {
                if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                    let pb = NSPasteboard::generalPasteboard();
                    pb.clearContents();
                    let _ = pb.setString_forType(&NSString::from_str(url), unsafe {
                        NSPasteboardTypeString
                    });
                    self.show_status_toast("LINK COPIED".to_string());
                }
            }
            "hint_toast" => {
                if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
                    let trimmed = msg.trim();
                    if !trimmed.is_empty() {
                        self.show_status_toast(trimmed.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    fn exit_reader_mode(&self, tab_id: TabId) -> bool {
        let reader_host = {
            let mut st = self.state.borrow_mut();
            let host = st.reader_hosts.remove(&tab_id);
            if host.is_some() && st.hints_active_tab == Some(tab_id) {
                st.hints_active_tab = None;
            }
            host
        };
        let Some(reader_host) = reader_host else {
            return false;
        };
        reader_host.teardown();
        self.sync_visible_webviews();
        self.layout_views();
        self.bring_overlays_to_front();
        self.rebuild_tab_strip();
        self.notify_internal_pages_state_changed();
        if self.state.borrow().tab_manager.active_id() == Some(tab_id) {
            self.focus_active_webview();
        }
        true
    }

    fn dismiss_link_hints(&self) {
        let target_host = {
            let mut st = self.state.borrow_mut();
            let Some(tab_id) = st.hints_active_tab.take() else {
                return;
            };
            if let Some(reader) = st.reader_hosts.get(&tab_id) {
                Some(reader.clone())
            } else {
                match st.tabs.get(&tab_id) {
                    Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                    _ => None,
                }
            }
        };
        if let Some(host) = target_host {
            host.evaluate_js_in_client_world(
                "window.__drieiceHints && window.__drieiceHints.dismiss();",
            );
        }
    }

    fn toggle_mute_tab(self: &Rc<Self>, id: TabId) {
        let (muted, host) = {
            let mut st = self.state.borrow_mut();
            let Some(new_muted) = st.tab_manager.toggle_mute(id) else {
                return;
            };
            let host = match st.tabs.get(&id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            };
            (new_muted, host)
        };
        if let Some(host) = host {
            host.set_muted(muted);
        }
        self.rebuild_tab_strip();
        self.notify_internal_pages_state_changed();
        self.show_status_toast(if muted {
            "TAB MUTED".to_string()
        } else {
            "TAB UNMUTED".to_string()
        });
    }

    fn focus_split_pane(&self, pane: SplitPane) {
        self.dismiss_link_hints();
        let focused = self.state.borrow_mut().tab_manager.focus_split_pane(pane);
        if focused.is_some() {
            self.update_split_focus_colors();
            self.sync_chrome_for_active_tab();
            self.rebuild_tab_strip();
            self.persist_session();
            self.notify_internal_pages_state_changed();
        }
    }

    fn on_split_divider_dragged(&self, ratio: f64) {
        {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.tab_manager.set_split_ratio(ratio);
        }
        self.layout_views();
    }

    fn on_split_divider_reset(&self) {
        {
            let mut st = self.state.borrow_mut();
            if st.is_torn_down {
                return;
            }
            st.tab_manager.set_split_ratio(0.5);
        }
        self.layout_views();
        self.persist_session();
    }

    fn update_split_focus_colors(&self) {
        let theme = self.services.config.borrow().theme;
        let focused_pane = self
            .state
            .borrow()
            .tab_manager
            .split_state()
            .map(|s| s.focused_pane);
        let p = EditorialPalette::for_theme(theme);
        self.ui.split_divider.set_hairline_color(&p.rule_strong);
        match focused_pane {
            Some(SplitPane::Left) => {
                self.ui.split_focus_left.setFillColor(&p.accent_cobalt);
                self.ui.split_focus_right.setFillColor(&p.rule_hairline);
            }
            Some(SplitPane::Right) => {
                self.ui.split_focus_left.setFillColor(&p.rule_hairline);
                self.ui.split_focus_right.setFillColor(&p.accent_cobalt);
            }
            None => {
                self.ui.split_focus_left.setFillColor(&p.rule_hairline);
                self.ui.split_focus_right.setFillColor(&p.rule_hairline);
            }
        }
    }

    fn handle_internal_action(self: &Rc<Self>, payload: &str) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) else {
            return;
        };
        let Some(action) = val.get("action").and_then(|v| v.as_str()) else {
            return;
        };

        match action {
            "navigate" => {
                if let Some(input) = val.get("input").and_then(|v| v.as_str()) {
                    let resolved = {
                        let cfg = self.services.config.borrow();
                        resolve_input_with_engines(
                            input,
                            &cfg.search_engine_template,
                            &cfg.search_engines,
                        )
                    };
                    self.navigate_active_tab(&resolved);
                }
            }
            "switch_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.run_after_exiting_fullscreen(move |ctrl| ctrl.activate_tab(TabId(id)));
                }
            }
            "close_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.run_after_exiting_fullscreen(move |ctrl| ctrl.close_tab(TabId(id)));
                }
            }
            "suspend_tab" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    let count = self.suspend_tab_ids(&[TabId(id)]);
                    if count > 0 {
                        self.rebuild_tab_strip();
                        self.update_status_pill();
                        self.notify_internal_pages_state_changed();
                        self.show_status_toast("SUSPENDED 1 TAB".to_string());
                    }
                }
            }
            "toggle_pin" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    let pinned = self.state.borrow_mut().tab_manager.toggle_pin(TabId(id));
                    if let Some(is_pinned) = pinned {
                        self.rebuild_tab_strip();
                        self.notify_internal_pages_state_changed();
                        self.show_status_toast(if is_pinned {
                            "TAB PINNED".to_string()
                        } else {
                            "TAB UNPINNED".to_string()
                        });
                    }
                }
            }
            "suspend_inactive" => self.handle_command(Command::SuspendInactiveTabs),
            "toggle_theme" => self.handle_command(Command::ToggleTheme),
            "toggle_shield" => self.handle_command(Command::ToggleShield),
            "toggle_zen" => self.handle_command(Command::ToggleChrome),
            "new_private_tab" => self.handle_command(Command::NewPrivateTab),
            "open_system" => self.handle_command(Command::OpenSystemLedger),
            "open_settings" => self.handle_command(Command::OpenSettings),
            "toggle_mute" => {
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    self.toggle_mute_tab(TabId(id));
                }
            }
            "save_settings" => {
                let Some(incoming) = val.get("config") else {
                    return;
                };
                let merged_cfg: Option<BrowserConfig> = {
                    let existing = self.services.config.borrow().clone();
                    match (serde_json::to_value(&existing), incoming.as_object()) {
                        (Ok(serde_json::Value::Object(mut base)), Some(patch)) => {
                            for (k, v) in patch {
                                base.insert(k.clone(), v.clone());
                            }
                            serde_json::from_value::<BrowserConfig>(serde_json::Value::Object(base))
                                .ok()
                        }
                        _ => serde_json::from_value::<BrowserConfig>(incoming.clone()).ok(),
                    }
                };
                let Some(parsed) = merged_cfg else {
                    return;
                };
                let sanitized = parsed.sanitized();
                let (theme_changed, next_theme, max_warm, idle_secs, blocker_enabled) = {
                    let mut cfg_guard = self.services.config.borrow_mut();
                    let old_theme = cfg_guard.theme;
                    *cfg_guard = sanitized.clone();
                    (
                        old_theme != sanitized.theme,
                        sanitized.theme,
                        sanitized.max_warm_tabs,
                        sanitized.idle_suspend_secs,
                        sanitized.blocker_enabled,
                    )
                };
                let _ = sanitized.save();
                {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager.set_limits(max_warm, idle_secs);
                    st.tab_manager.set_default_shield_enabled(blocker_enabled);
                }
                if theme_changed {
                    (self.services.on_broadcast_theme)(next_theme);
                }
                self.layout_views();
                self.rebuild_tab_strip();
                (self.services.on_broadcast_state)();
                self.show_status_toast("SETTINGS SAVED".to_string());
            }
            "reset_settings" => {
                let defaults = BrowserConfig::default().sanitized();
                let (theme_changed, next_theme, max_warm, idle_secs, blocker_enabled) = {
                    let mut cfg_guard = self.services.config.borrow_mut();
                    let old_theme = cfg_guard.theme;
                    *cfg_guard = defaults.clone();
                    (
                        old_theme != defaults.theme,
                        defaults.theme,
                        defaults.max_warm_tabs,
                        defaults.idle_suspend_secs,
                        defaults.blocker_enabled,
                    )
                };
                let _ = defaults.save();
                {
                    let mut st = self.state.borrow_mut();
                    st.tab_manager.set_limits(max_warm, idle_secs);
                    st.tab_manager.set_default_shield_enabled(blocker_enabled);
                }
                if theme_changed {
                    (self.services.on_broadcast_theme)(next_theme);
                }
                self.layout_views();
                self.rebuild_tab_strip();
                (self.services.on_broadcast_state)();
                self.show_status_toast("DEFAULTS RESTORED".to_string());
            }
            "check_updates" => self.handle_command(Command::CheckForUpdates),
            "install_update" => self.handle_command(Command::InstallUpdate),
            "reveal_download" => {
                if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                    if !reveal_in_finder(path) {
                        self.show_status_toast("FILE NOT FOUND".to_string());
                    }
                }
            }
            "clear_downloads" => {
                self.services.downloads.clear_finished();
            }
            "clear_history" => {
                self.services.history.borrow_mut().clear();
                let _ = self.services.history.borrow().save();
                (self.services.on_broadcast_state)();
                self.show_status_toast("HISTORY CLEARED".to_string());
            }
            "remove_history" => {
                if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                    if self.services.history.borrow_mut().remove_url(url) {
                        let _ = self.services.history.borrow().save();
                        (self.services.on_broadcast_state)();
                    }
                }
            }
            _ => {}
        }
    }

    fn update_nav_buttons(&self, theme: ThemePreference, can_back: bool, can_fwd: bool) {
        let p = EditorialPalette::for_theme(theme);
        let nav_font = mono_medium(13.0);
        self.ui.back_btn.setEnabled(can_back);
        self.ui.forward_btn.setEnabled(can_fwd);
        self.ui.back_btn.setAttributedTitle(&tracked_label_aligned(
            "←",
            &nav_font,
            if can_back { &p.ink_primary } else { &p.ink_muted },
            0.0,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));
        self.ui
            .forward_btn
            .setAttributedTitle(&tracked_label_aligned(
                "→",
                &nav_font,
                if can_fwd { &p.ink_primary } else { &p.ink_muted },
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
    }

    fn focus_omnibar(&self) {
        self.dismiss_link_hints();
        if self.ui.omnibar.currentEditor().is_some() {
            let _ = self.ui.window.makeFirstResponder(None);
        }
        let theme = self.services.config.borrow().theme;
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
                    if t.url.eq_ignore_ascii_case("about:blank") || is_newtab_url(&t.url) {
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

        let p = EditorialPalette::for_theme(theme);
        self.apply_omnibar_border(&p, true);

        if self.ui.omnibar.currentEditor().is_none() {
            self.ui
                .omnibar
                .setStringValue(&NSString::from_str(&full_url));
        }
        let _ = self.ui.window.makeFirstResponder(Some(&self.ui.omnibar));
        unsafe {
            self.ui.omnibar.selectText(None);
        }
    }

    fn on_omnibar_begin_editing(&self) {
        // NEVER mutate `omnibar.setStringValue` or call `selectText:` here: AppKit fires
        // `controlTextDidBeginEditing:` synchronously inside `-[NSTextView _insertText:replacementRange:]`,
        // where replacing text storage corrupts `NSMutableRLEArray` and crashes layout.
        let theme = self.services.config.borrow().theme;
        self.state.borrow_mut().omnibar_editing = true;
        let p = EditorialPalette::for_theme(theme);
        self.apply_omnibar_border(&p, true);
    }

    fn on_omnibar_text_changed(&self) {
        let raw = self.ui.omnibar.stringValue().to_string();
        let next_badge = {
            let cfg = self.services.config.borrow();
            match_search_engine(&raw, &cfg.search_engines)
                .map(|m| format!("[@{}]", m.engine.trigger.to_uppercase()))
        };
        let changed = {
            let mut st = self.state.borrow_mut();
            if st.omnibar_engine_badge != next_badge {
                st.omnibar_engine_badge = next_badge;
                true
            } else {
                false
            }
        };
        if changed {
            self.update_status_pill();
        }
        self.refresh_autocomplete(&raw);
    }

    fn on_omnibar_end_editing(self: &Rc<Self>) {
        let theme = self.services.config.borrow().theme;
        let (needs_layout, had_badge) = {
            let mut st = self.state.borrow_mut();
            st.omnibar_editing = false;
            let had_badge = st.omnibar_engine_badge.take().is_some();
            let collapse = if st.zen_mode && st.zen_omnibar_temp {
                st.zen_omnibar_temp = false;
                true
            } else {
                false
            };
            (collapse, had_badge)
        };

        self.dismiss_autocomplete();
        let p = EditorialPalette::for_theme(theme);
        self.apply_omnibar_border(&p, false);
        if self.ui.omnibar.currentEditor().is_some() {
            let weak = Rc::downgrade(self);
            let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
                if let Some(ctrl) = weak.upgrade() {
                    if !ctrl.state.borrow().is_torn_down {
                        ctrl.sync_omnibar_text();
                    }
                }
            });
            let _ = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block)
            };
        } else {
            self.sync_omnibar_text();
        }
        if had_badge {
            self.update_status_pill();
        }
        if needs_layout {
            self.layout_views();
        }
    }

    fn refresh_autocomplete(&self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('@') {
            self.dismiss_autocomplete();
            return;
        }

        let q = trimmed.to_lowercase();
        let mut items: Vec<AutocompleteItem> = Vec::with_capacity(AUTOCOMPLETE_MAX_ROWS);
        let mut seen: HashSet<String> = HashSet::new();

        {
            let cfg = self.services.config.borrow();
            for b in &cfg.bookmarks {
                if items.len() >= AUTOCOMPLETE_MAX_ROWS {
                    break;
                }
                if b.label.to_lowercase().contains(&q) || b.url.to_lowercase().contains(&q) {
                    let key = b.url.trim_end_matches('/').to_ascii_lowercase();
                    if seen.insert(key) {
                        items.push(AutocompleteItem::Bookmark {
                            label: b.label.clone(),
                            url: b.url.clone(),
                        });
                    }
                }
            }
        }

        if items.len() < AUTOCOMPLETE_MAX_ROWS {
            let hist = self.services.history.borrow();
            for entry in hist.search(trimmed, AUTOCOMPLETE_MAX_ROWS * 2) {
                if items.len() >= AUTOCOMPLETE_MAX_ROWS {
                    break;
                }
                let key = entry.url.trim_end_matches('/').to_ascii_lowercase();
                if seen.insert(key) {
                    items.push(AutocompleteItem::History {
                        title: entry.title.clone(),
                        url: entry.url.clone(),
                        visits: entry.visit_count,
                    });
                }
            }
        }

        if items.is_empty() {
            self.dismiss_autocomplete();
            return;
        }

        {
            let mut st = self.state.borrow_mut();
            st.autocomplete_items = items;
            st.autocomplete_selected = None;
            st.autocomplete_visible = true;
        }
        self.rebuild_autocomplete_rows();
        self.ui.autocomplete_container.setHidden(false);
        self.layout_views();
        self.bring_overlays_to_front();
    }

    fn dismiss_autocomplete(&self) {
        let was_visible = {
            let mut st = self.state.borrow_mut();
            let was = st.autocomplete_visible;
            st.autocomplete_visible = false;
            st.autocomplete_selected = None;
            st.autocomplete_items.clear();
            was
        };
        if was_visible {
            self.ui.autocomplete_container.setHidden(true);
            let old = std::mem::take(&mut self.state.borrow_mut().autocomplete_row_subviews);
            for v in old {
                v.removeFromSuperview();
            }
        }
    }

    fn move_autocomplete_selection(&self, delta: isize) -> bool {
        let moved = {
            let mut st = self.state.borrow_mut();
            if !st.autocomplete_visible || st.autocomplete_items.is_empty() {
                return false;
            }
            let len = st.autocomplete_items.len();
            let next = match st.autocomplete_selected {
                None => {
                    if delta > 0 {
                        Some(0)
                    } else {
                        Some(len - 1)
                    }
                }
                Some(idx) => {
                    let raw = idx as isize + delta;
                    if raw < 0 || raw >= len as isize {
                        None
                    } else {
                        Some(raw as usize)
                    }
                }
            };
            st.autocomplete_selected = next;
            true
        };
        if moved {
            self.rebuild_autocomplete_rows();
        }
        moved
    }

    fn execute_autocomplete_index(self: &Rc<Self>, idx: usize) {
        let maybe_url = self
            .state
            .borrow()
            .autocomplete_items
            .get(idx)
            .map(|item| item.url().to_string());
        self.dismiss_autocomplete();
        let theme = self.services.config.borrow().theme;
        {
            let mut st = self.state.borrow_mut();
            st.omnibar_editing = false;
            st.omnibar_engine_badge = None;
            if st.zen_mode {
                st.zen_omnibar_temp = false;
            }
        }
        let p = EditorialPalette::for_theme(theme);
        self.apply_omnibar_border(&p, false);
        self.focus_active_webview();
        if self.ui.omnibar.currentEditor().is_some() {
            let _ = self.ui.window.makeFirstResponder(None);
        }
        if let Some(url) = maybe_url {
            self.navigate_active_tab(&url);
        }
        self.layout_views();
        self.sync_omnibar_text();
        self.update_status_pill();
    }

    fn rebuild_autocomplete_rows(&self) {
        let theme = self.services.config.borrow().theme;
        let (items, selected, old_views) = {
            let mut st = self.state.borrow_mut();
            let old = std::mem::take(&mut st.autocomplete_row_subviews);
            (
                st.autocomplete_items.clone(),
                st.autocomplete_selected,
                old,
            )
        };
        for v in old_views {
            v.removeFromSuperview();
        }
        if items.is_empty() {
            return;
        }

        let p = EditorialPalette::for_theme(theme);
        let row_count = items.len();
        let list_h = (row_count as f64) * AUTOCOMPLETE_ROW_HEIGHT;
        let omni_w = self.ui.omnibar_box.frame().size.width.max(240.0);
        let list_w = (omni_w - 2.0).max(238.0);
        let mut new_views = Vec::with_capacity(row_count);

        let title_font = sans_regular(12.0);
        let title_sel_font = sans_medium(12.0);
        let meta_font = mono_medium(10.0);

        for (idx, item) in items.iter().enumerate() {
            let is_sel = selected == Some(idx);
            let y = list_h - ((idx + 1) as f64) * AUTOCOMPLETE_ROW_HEIGHT;
            let row_box = make_custom_box(
                self.mtm,
                NSRect::new(NSPoint::new(0.0, y), NSSize::new(list_w, AUTOCOMPLETE_ROW_HEIGHT)),
            );
            row_box.setBorderWidth(0.0);
            if is_sel {
                row_box.setFillColor(&p.accent_cobalt);
            } else {
                row_box.setFillColor(&p.bg_base);
            }

            let (kind, primary, right_text) = match item {
                AutocompleteItem::Bookmark { label, url } => (
                    "BMK",
                    format!("{label}  /  {}", display_url(url)),
                    "SAVED".to_string(),
                ),
                AutocompleteItem::History { title, url, visits } => (
                    "HIST",
                    format!("{title}  /  {}", display_url(url)),
                    format!("×{visits}"),
                ),
            };

            let kind_color = if is_sel {
                &p.accent_fg
            } else if kind == "BMK" {
                &p.accent_cobalt
            } else {
                &p.ink_muted
            };
            let text_color = if is_sel { &p.accent_fg } else { &p.ink_primary };
            let right_color = if is_sel { &p.accent_fg } else { &p.ink_muted };

            let kind_lbl = make_attributed_label(
                self.mtm,
                &tracked_label(kind, &meta_font, kind_color, 0.8),
                NSRect::new(NSPoint::new(10.0, 8.0), NSSize::new(38.0, 16.0)),
            );
            row_box.addSubview(&kind_lbl);

            let title_lbl = make_attributed_label(
                self.mtm,
                &tracked_label(
                    &primary,
                    if is_sel { &title_sel_font } else { &title_font },
                    text_color,
                    0.0,
                ),
                NSRect::new(
                    NSPoint::new(50.0, 8.0),
                    NSSize::new((list_w - 116.0).max(80.0), 16.0),
                ),
            );
            row_box.addSubview(&title_lbl);

            let right_lbl = make_attributed_label(
                self.mtm,
                &tracked_label_aligned(
                    &right_text,
                    &meta_font,
                    right_color,
                    0.8,
                    NSTextAlignment::Right,
                    NSLineBreakMode::ByClipping,
                ),
                NSRect::new(NSPoint::new(list_w - 60.0, 8.0), NSSize::new(50.0, 16.0)),
            );
            row_box.addSubview(&right_lbl);

            if idx + 1 < row_count {
                let rule = make_custom_box(
                    self.mtm,
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(list_w, 1.0)),
                );
                rule.setBorderWidth(0.0);
                rule.setFillColor(&p.rule_hairline);
                row_box.addSubview(&rule);
            }

            let click_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onAutocompleteRowClick:)),
                    self.mtm,
                )
            };
            click_btn.setBordered(false);
            click_btn.setTag(idx as isize);
            click_btn.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(list_w, AUTOCOMPLETE_ROW_HEIGHT),
            ));
            row_box.addSubview(&click_btn);

            self.ui.autocomplete_list.addSubview(&row_box);
            new_views.push(row_box.into_super());
        }

        self.state.borrow_mut().autocomplete_row_subviews = new_views;
    }

    fn handle_text_field_command(self: &Rc<Self>, tag: isize, cmd: Sel) -> bool {
        match tag {
            TAG_OMNIBAR => {
                if cmd == sel!(moveDown:) {
                    return self.move_autocomplete_selection(1);
                }
                if cmd == sel!(moveUp:) {
                    return self.move_autocomplete_selection(-1);
                }
                if cmd == sel!(insertNewline:) {
                    let selected_ac = {
                        let st = self.state.borrow();
                        if st.autocomplete_visible {
                            st.autocomplete_selected
                        } else {
                            None
                        }
                    };
                    if let Some(idx) = selected_ac {
                        self.execute_autocomplete_index(idx);
                        return true;
                    }
                    self.dismiss_autocomplete();
                    let raw = self.ui.omnibar.stringValue().to_string();
                    let theme = self.services.config.borrow().theme;
                    {
                        let mut st = self.state.borrow_mut();
                        st.omnibar_editing = false;
                        st.omnibar_engine_badge = None;
                        if st.zen_mode {
                            st.zen_omnibar_temp = false;
                        }
                    }
                    let p = EditorialPalette::for_theme(theme);
                    self.apply_omnibar_border(&p, false);
                    self.focus_active_webview();
                    if self.ui.omnibar.currentEditor().is_some() {
                        let _ = self.ui.window.makeFirstResponder(None);
                    }
                    if !raw.trim().is_empty() {
                        let resolved = {
                            let cfg = self.services.config.borrow();
                            resolve_input_with_engines(
                                &raw,
                                &cfg.search_engine_template,
                                &cfg.search_engines,
                            )
                        };
                        self.navigate_active_tab(&resolved);
                    }
                    self.layout_views();
                    self.sync_omnibar_text();
                    self.update_status_pill();
                    return true;
                }
                if cmd == sel!(cancelOperation:) {
                    self.dismiss_autocomplete();
                    let theme = self.services.config.borrow().theme;
                    {
                        let mut st = self.state.borrow_mut();
                        st.omnibar_editing = false;
                        st.omnibar_engine_badge = None;
                        if st.zen_mode {
                            st.zen_omnibar_temp = false;
                        }
                    }
                    let p = EditorialPalette::for_theme(theme);
                    self.apply_omnibar_border(&p, false);
                    self.focus_active_webview();
                    if self.ui.omnibar.currentEditor().is_some() {
                        let _ = self.ui.window.makeFirstResponder(None);
                    }
                    self.layout_views();
                    self.sync_omnibar_text();
                    self.update_status_pill();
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
        self.dismiss_link_hints();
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
        self.dismiss_find_bar_with_focus(true);
    }

    fn dismiss_find_bar_with_focus(&self, refocus_web: bool) {
        let was_visible = {
            let mut st = self.state.borrow_mut();
            let was = st.find_visible;
            st.find_visible = false;
            was
        };
        if was_visible {
            self.ui.find_bar.setHidden(true);
            if let Some(host) = self.active_visible_host() {
                host.clear_find();
            }
            if refocus_web {
                self.focus_active_webview();
            }
        }
    }

    fn on_find_text_changed(&self) {
        self.run_find(false);
    }

    fn run_find(&self, backwards: bool) {
        let query = self.ui.find_field.stringValue().to_string();
        if let Some(host) = self.active_visible_host() {
            if query.is_empty() {
                host.clear_find();
            } else {
                host.find_string(&query, backwards);
            }
        }
    }

    fn show_switcher(&self) {
        self.dismiss_link_hints();
        if self.ui.switcher_field.currentEditor().is_some() {
            let _ = self.ui.window.makeFirstResponder(None);
        }
        {
            let mut st = self.state.borrow_mut();
            st.switcher_visible = true;
            st.switcher_selected = 0;
        }
        if self.ui.switcher_field.currentEditor().is_none() {
            self.ui.switcher_field.setStringValue(&NSString::from_str(""));
        }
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
        let mut seen_urls: HashSet<String> = HashSet::new();

        {
            let cfg = self.services.config.borrow();
            if let Some(matched) = match_search_engine(raw_query, &cfg.search_engines) {
                items.push(SwitcherItem::Search {
                    engine_name: matched.engine.name.clone(),
                    query: matched.query.trim().to_string(),
                    raw_input: raw_query.to_string(),
                });
            }
        }

        {
            let st = self.state.borrow();
            if let UpdateUiState::Available(ref info) = st.update_state {
                let matches_update = q.is_empty()
                    || "upgrade drieice update relaunch".contains(&q)
                    || info.version.to_lowercase().contains(&q);
                if matches_update {
                    items.push(SwitcherItem::Action(Command::InstallUpdate));
                }
            }
            let split_state = st.tab_manager.split_state();
            for (idx, tab) in st.tab_manager.tabs().iter().enumerate() {
                let subtitle = display_url(&tab.url);
                let matches = q.is_empty()
                    || tab.title.to_lowercase().contains(&q)
                    || tab.url.to_lowercase().contains(&q)
                    || subtitle.to_lowercase().contains(&q);
                if matches {
                    seen_urls.insert(tab.url.trim_end_matches('/').to_ascii_lowercase());
                    let mut badges = Vec::new();
                    if tab.is_ephemeral {
                        badges.push("PRIV");
                    }
                    if split_state.and_then(|s| s.pane_for(tab.id)).is_some() {
                        badges.push("SPLIT");
                    }
                    if tab.is_muted {
                        badges.push("MUTED");
                    } else if tab.is_playing_media {
                        badges.push("AUDIO");
                    }
                    if tab.lifecycle == TabLifecycle::Suspended {
                        badges.push("ZZZ");
                    } else if tab.lifecycle == TabLifecycle::Active {
                        badges.push("ACTIVE");
                    }
                    items.push(SwitcherItem::Tab {
                        id: tab.id,
                        index_label: format!("{:02}", idx + 1),
                        title: tab.title.clone(),
                        subtitle,
                        badge: badges.join(" · "),
                    });
                }
            }
        }

        // Blend matching bookmarks [BMK]
        if !q.is_empty() {
            let cfg = self.services.config.borrow();
            for b in &cfg.bookmarks {
                if b.label.to_lowercase().contains(&q) || b.url.to_lowercase().contains(&q) {
                    let key = b.url.trim_end_matches('/').to_ascii_lowercase();
                    if seen_urls.insert(key) {
                        items.push(SwitcherItem::Url {
                            kind: "BMK",
                            title: b.label.clone(),
                            url: b.url.clone(),
                            right_label: "BMK".to_string(),
                        });
                    }
                }
            }
        }

        // Blend frecency-ranked local history [HIST]
        if !q.is_empty() {
            let hist = self.services.history.borrow();
            for entry in hist.search(raw_query.trim(), 5) {
                let key = entry.url.trim_end_matches('/').to_ascii_lowercase();
                if seen_urls.insert(key) {
                    items.push(SwitcherItem::Url {
                        kind: "HIST",
                        title: entry.title.clone(),
                        url: entry.url.clone(),
                        right_label: format!("×{}", entry.visit_count),
                    });
                }
            }
        }

        for &cmd in PALETTE_COMMANDS {
            let label = cmd.label();
            if q.is_empty() || label.to_lowercase().contains(&q) {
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
            SwitcherItem::Search { raw_input, .. } => {
                let resolved = {
                    let cfg = self.services.config.borrow();
                    resolve_input_with_engines(
                        &raw_input,
                        &cfg.search_engine_template,
                        &cfg.search_engines,
                    )
                };
                self.navigate_active_tab(&resolved);
            }
            SwitcherItem::Tab { id, .. } => self.activate_tab(id),
            SwitcherItem::Url { url, .. } => self.navigate_active_tab(&url),
            SwitcherItem::Action(cmd) => self.handle_command(cmd),
        }
    }

    fn rebuild_switcher_rows(&self) {
        let theme = self.services.config.borrow().theme;
        let (items, selected, old_views) = {
            let mut st = self.state.borrow_mut();
            let old = std::mem::take(&mut st.switcher_row_subviews);
            (st.switcher_items.clone(), st.switcher_selected, old)
        };

        for v in old_views {
            v.removeFromSuperview();
        }

        let p = EditorialPalette::for_theme(theme);
        let row_count = items.len();
        let list_h = (row_count as f64) * SWITCHER_ROW_HEIGHT;
        let root_w = self.ui.root_view.bounds().size.width;
        let card_w = SWITCHER_WIDTH.min((root_w - 32.0).max(340.0));
        let list_w = (card_w - 2.0).max(338.0);
        let mut new_views = Vec::with_capacity(row_count);

        let title_font = sans_regular(12.5);
        let title_selected_font = sans_medium(12.5);
        let meta_font = mono_medium(10.5);

        for (idx, item) in items.iter().enumerate() {
            let is_selected = idx == selected;
            let y = list_h - ((idx + 1) as f64) * SWITCHER_ROW_HEIGHT;
            let row_frame = NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(list_w, SWITCHER_ROW_HEIGHT),
            );
            let row_box = make_custom_box(self.mtm, row_frame);
            row_box.setBorderWidth(0.0);
            if is_selected {
                row_box.setFillColor(&p.accent_cobalt);
            } else {
                row_box.setFillColor(&p.bg_base);
            }

            let (prefix, primary, right_text) = match item {
                SwitcherItem::Search {
                    engine_name, query, ..
                } => {
                    let label = if query.is_empty() {
                        format!("OPEN {} · HOME", engine_name.to_uppercase())
                    } else {
                        format!("SEARCH {} · \"{}\"", engine_name.to_uppercase(), query)
                    };
                    ("@".to_string(), label, "↩".to_string())
                }
                SwitcherItem::Tab {
                    index_label,
                    title,
                    subtitle,
                    badge,
                    ..
                } => {
                    let left = if subtitle.is_empty() || title == subtitle {
                        title.clone()
                    } else {
                        format!("{title}  /  {subtitle}")
                    };
                    (index_label.clone(), left, badge.clone())
                }
                SwitcherItem::Url {
                    kind,
                    title,
                    url,
                    right_label,
                } => {
                    let sub = display_url(url);
                    let left = if sub.is_empty() || title == &sub {
                        title.clone()
                    } else {
                        format!("{title}  /  {sub}")
                    };
                    ((*kind).to_string(), left, right_label.clone())
                }
                SwitcherItem::Action(cmd) => (
                    "CMD".to_string(),
                    cmd.label().to_string(),
                    cmd.shortcut_hint().to_string(),
                ),
            };

            let prefix_color = if is_selected {
                &p.accent_fg
            } else {
                &p.accent_cobalt
            };
            let primary_color = if is_selected {
                &p.accent_fg
            } else {
                &p.ink_primary
            };
            let right_color = if is_selected {
                &p.accent_fg
            } else {
                &p.ink_muted
            };

            let prefix_lbl = make_attributed_label(
                self.mtm,
                &tracked_label(&prefix, &meta_font, prefix_color, 0.8),
                NSRect::new(NSPoint::new(14.0, 9.0), NSSize::new(36.0, 18.0)),
            );
            row_box.addSubview(&prefix_lbl);

            let title_lbl = make_attributed_label(
                self.mtm,
                &tracked_label(
                    &primary,
                    if is_selected {
                        &title_selected_font
                    } else {
                        &title_font
                    },
                    primary_color,
                    0.0,
                ),
                NSRect::new(
                    NSPoint::new(54.0, 9.0),
                    NSSize::new((list_w - 170.0).max(80.0), 18.0),
                ),
            );
            row_box.addSubview(&title_lbl);

            if !right_text.is_empty() {
                let badge_lbl = make_attributed_label(
                    self.mtm,
                    &tracked_label_aligned(
                        &right_text.to_uppercase(),
                        &meta_font,
                        right_color,
                        1.0,
                        NSTextAlignment::Right,
                        NSLineBreakMode::ByTruncatingTail,
                    ),
                    NSRect::new(NSPoint::new(list_w - 110.0, 9.0), NSSize::new(96.0, 18.0)),
                );
                row_box.addSubview(&badge_lbl);
            }

            // 1px horizontal divider along bottom edge of each row
            if idx + 1 < row_count {
                let rule = make_custom_box(
                    self.mtm,
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(list_w, 1.0)),
                );
                rule.setBorderWidth(0.0);
                rule.setFillColor(&p.rule_hairline);
                row_box.addSubview(&rule);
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
                NSSize::new(list_w, SWITCHER_ROW_HEIGHT),
            ));
            row_box.addSubview(&click_btn);

            self.ui.switcher_list.addSubview(&row_box);
            new_views.push(row_box.into_super());
        }

        self.state.borrow_mut().switcher_row_subviews = new_views;
    }

    fn has_dismissible_overlay(&self) -> bool {
        let st = self.state.borrow();
        st.switcher_visible
            || st.find_visible
            || st.autocomplete_visible
            || st.hints_active_tab.is_some()
            || (st.zen_mode && st.zen_omnibar_temp)
    }

    fn handle_escape(&self) {
        let theme = self.services.config.borrow().theme;
        let (switcher, find, autocomplete, hints_active, zen_temp) = {
            let st = self.state.borrow();
            (
                st.switcher_visible,
                st.find_visible,
                st.autocomplete_visible,
                st.hints_active_tab.is_some(),
                st.zen_mode && st.zen_omnibar_temp,
            )
        };

        if switcher {
            self.dismiss_switcher(true);
        } else if autocomplete {
            self.dismiss_autocomplete();
        } else if find {
            self.dismiss_find_bar();
        } else if hints_active {
            self.dismiss_link_hints();
        } else if zen_temp {
            {
                let mut st = self.state.borrow_mut();
                st.zen_omnibar_temp = false;
                st.omnibar_editing = false;
                st.omnibar_engine_badge = None;
            }
            let p = EditorialPalette::for_theme(theme);
            self.apply_omnibar_border(&p, false);
            self.focus_active_webview();
            if self.ui.omnibar.currentEditor().is_some() {
                let _ = self.ui.window.makeFirstResponder(None);
            }
            self.layout_views();
            self.sync_omnibar_text();
            self.update_status_pill();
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
        let theme = self.services.config.borrow().theme;
        let active_downloads = self.services.downloads.active_count();
        let (text, highlight_cobalt) = {
            let st = self.state.borrow();
            if st.omnibar_editing && st.omnibar_engine_badge.is_some() {
                (st.omnibar_engine_badge.clone(), true)
            } else if let Some(toast) = &st.status_toast {
                (Some(format!("[{}]", toast.to_uppercase())), true)
            } else if active_downloads > 0 {
                (Some(format!("[DL: {active_downloads}]")), true)
            } else {
                let suspended = st.tab_manager.suspended_count();
                if suspended > 0 {
                    (Some(format!("[{:02} ZZZ]", suspended)), false)
                } else {
                    (None, false)
                }
            }
        };

        let p = EditorialPalette::for_theme(theme);
        match text {
            Some(msg) => {
                let color = if highlight_cobalt {
                    &p.accent_cobalt
                } else {
                    &p.ink_muted
                };
                self.ui
                    .status_label
                    .setAttributedStringValue(&tracked_label_aligned(
                        &msg,
                        &mono_medium(10.0),
                        color,
                        0.8,
                        NSTextAlignment::Center,
                        NSLineBreakMode::ByTruncatingTail,
                    ));
                self.ui.status_pill.setHidden(false);
            }
            None => {
                self.ui.status_pill.setHidden(true);
            }
        }
        self.layout_top_bar_contents();
    }

    fn sync_chrome_for_active_tab(&self) {
        let (theme, blocker_default) = {
            let cfg = self.services.config.borrow();
            (cfg.theme, cfg.blocker_enabled)
        };
        let (shield_enabled, host) = {
            let st = self.state.borrow();
            let active = st.tab_manager.active_tab();
            let shield = active
                .map(|t| t.is_shield_enabled)
                .unwrap_or(blocker_default);
            let host = active.and_then(|t| match st.tabs.get(&t.id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            });
            (shield, host)
        };

        if let Some(host) = host {
            let can_back = host.can_go_back();
            let can_fwd = host.can_go_forward();
            let loading = host.is_loading();
            let progress = host.estimated_progress();
            {
                let mut st = self.state.borrow_mut();
                st.current_can_go_back = can_back;
                st.current_can_go_forward = can_fwd;
                st.current_loading = loading;
                st.current_progress = progress;
            }
            self.update_nav_buttons(theme, can_back, can_fwd);
        } else {
            self.update_nav_buttons(theme, false, false);
        }

        let p = EditorialPalette::for_theme(theme);
        self.apply_shield_button_style(&p, shield_enabled);

        self.sync_omnibar_text();
        self.sync_window_title();
        self.update_progress_bar();
        self.update_status_pill();
    }

    fn sync_omnibar_text(&self) {
        if self.ui.omnibar.currentEditor().is_some() {
            return;
        }
        let (editing, formatted) = {
            let st = self.state.borrow();
            if st.omnibar_editing {
                (true, String::new())
            } else {
                let text = st
                    .tab_manager
                    .active_tab()
                    .map(|t| display_url(&t.url))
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
                .map(|t| format!("{} — DRIEICE", t.title))
                .unwrap_or_else(|| "DRIEICE".to_string())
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
                NSSize::new((top_w * progress).max(16.0), PROGRESS_BAR_HEIGHT),
            ));
        } else {
            self.ui.progress_bar.setHidden(true);
        }
    }

    fn rebuild_tab_strip(&self) {
        let theme = self.services.config.borrow().theme;
        let (tabs, active_id, split_state, old_views) = {
            let mut st = self.state.borrow_mut();
            let old = std::mem::take(&mut st.tab_strip_subviews);
            let tabs = st.tab_manager.tabs().to_vec();
            let active = st.tab_manager.active_id();
            let split = st.tab_manager.split_state();
            (tabs, active, split, old)
        };

        for v in old_views {
            v.removeFromSuperview();
        }

        let strip_w = self.ui.tab_strip.bounds().size.width;
        if strip_w <= 10.0 || tabs.is_empty() {
            return;
        }

        let p = EditorialPalette::for_theme(theme);
        let plus_w = 38.0;
        let overflow_btn_w = 24.0;
        let min_tab_w = 88.0;
        let max_tab_w = 240.0;

        let total_tabs = tabs.len();
        let active_idx = active_id
            .and_then(|aid| tabs.iter().position(|t| t.id == aid))
            .unwrap_or(0);

        // Compute visible tab slice anchored around `active_idx` so active tab is ALWAYS visible.
        let full_avail = (strip_w - plus_w).max(min_tab_w);
        let (start_idx, end_idx, show_left_more, show_right_more, tab_w) =
            if (total_tabs as f64) * min_tab_w <= full_avail {
                let w = (full_avail / (total_tabs as f64)).clamp(min_tab_w, max_tab_w);
                (0, total_tabs, false, false, w)
            } else {
                let avail_with_nav = (strip_w - plus_w - overflow_btn_w * 2.0).max(min_tab_w);
                let max_visible = ((avail_with_nav / min_tab_w).floor() as usize).max(1);
                let half = max_visible / 2;
                let mut start = active_idx.saturating_sub(half);
                let end = (start + max_visible).min(total_tabs);
                if end - start < max_visible {
                    start = end.saturating_sub(max_visible);
                }
                let has_left = start > 0;
                let has_right = end < total_tabs;
                let nav_reserved =
                    (if has_left { overflow_btn_w } else { 0.0 })
                        + (if has_right { overflow_btn_w } else { 0.0 });
                let count = (end - start).max(1) as f64;
                let w = ((strip_w - plus_w - nav_reserved).max(min_tab_w) / count)
                    .clamp(min_tab_w, max_tab_w);
                (start, end, has_left, has_right, w)
            };

        let mut x = 0.0;
        let mut new_views = Vec::with_capacity((end_idx - start_idx) + 3);

        let idx_font = mono_medium(10.0);
        let regular_font = sans_regular(11.5);
        let active_font = sans_medium(11.5);
        let suspended_font = serif_italic(13.0);
        let badge_font = mono_medium(9.0);
        let close_font = mono_regular(12.0);

        // Left overflow indicator cell "«"
        if show_left_more {
            let nav_cell = make_custom_box(
                self.mtm,
                NSRect::new(
                    NSPoint::new(x, 1.0),
                    NSSize::new(overflow_btn_w, TAB_STRIP_HEIGHT - 1.0),
                ),
            );
            nav_cell.setBorderWidth(0.0);
            nav_cell.setFillColor(&p.bg_recessed);

            let right_rule = make_custom_box(
                self.mtm,
                NSRect::new(
                    NSPoint::new(overflow_btn_w - 1.0, 0.0),
                    NSSize::new(1.0, TAB_STRIP_HEIGHT - 1.0),
                ),
            );
            right_rule.setBorderWidth(0.0);
            right_rule.setFillColor(&p.rule_hairline);
            nav_cell.addSubview(&right_rule);

            let btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onPrevTab:)),
                    self.mtm,
                )
            };
            btn.setBordered(false);
            btn.setAttributedTitle(&tracked_label_aligned(
                "«",
                &mono_medium(12.0),
                &p.ink_muted,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
            btn.setToolTip(Some(&NSString::from_str("Previous Tab (⌃⇧⇥)")));
            btn.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(overflow_btn_w - 1.0, TAB_STRIP_HEIGHT - 1.0),
            ));
            nav_cell.addSubview(&btn);

            self.ui.tab_strip.addSubview(&nav_cell);
            new_views.push(nav_cell.into_super());
            x += overflow_btn_w;
        }

        for (i, tab) in tabs.iter().enumerate().take(end_idx).skip(start_idx) {
            let is_active = Some(tab.id) == active_id;
            let is_suspended = tab.lifecycle == TabLifecycle::Suspended;
            let split_pane = split_state.and_then(|s| s.pane_for(tab.id));
            let is_split_companion = split_pane.is_some() && !is_active;

            // Flush edge-to-edge 0px cell resting on top of the 1px bottom rule
            let cell = make_custom_box(
                self.mtm,
                NSRect::new(NSPoint::new(x, 1.0), NSSize::new(tab_w, TAB_STRIP_HEIGHT - 1.0)),
            );
            cell.setBorderWidth(0.0);
            if is_active {
                cell.setFillColor(&p.bg_paper);
            } else if is_suspended {
                cell.setFillColor(&p.bg_recessed);
            } else {
                cell.setFillColor(&p.bg_base);
            }

            // Crisp 2px top rule: electric cobalt for focused/active tab, rule_strong for split companion
            if is_active || is_split_companion {
                let top_rule = make_custom_box(
                    self.mtm,
                    NSRect::new(
                        NSPoint::new(0.0, TAB_STRIP_HEIGHT - 3.0),
                        NSSize::new(tab_w, 2.0),
                    ),
                );
                top_rule.setBorderWidth(0.0);
                if is_active {
                    top_rule.setFillColor(&p.accent_cobalt);
                } else {
                    top_rule.setFillColor(&p.rule_strong);
                }
                cell.addSubview(&top_rule);
            }

            // 1px vertical hairline divider on right edge of cell
            let right_rule = make_custom_box(
                self.mtm,
                NSRect::new(
                    NSPoint::new(tab_w - 1.0, 0.0),
                    NSSize::new(1.0, TAB_STRIP_HEIGHT - 1.0),
                ),
            );
            right_rule.setBorderWidth(0.0);
            right_rule.setFillColor(&p.rule_hairline);
            cell.addSubview(&right_rule);

            // Archival mono index "01", "02", ...
            let idx_text = format!("{:02}", i + 1);
            let idx_color = if is_active {
                &p.accent_cobalt
            } else {
                &p.ink_muted
            };
            let idx_lbl = make_attributed_label(
                self.mtm,
                &tracked_label(&idx_text, &idx_font, idx_color, 0.8),
                NSRect::new(NSPoint::new(8.0, 6.0), NSSize::new(22.0, 16.0)),
            );
            cell.addSubview(&idx_lbl);

            let mut content_x = 30.0;

            // Dual-Folio Split View [L] / [R] badge
            if let Some(pane) = split_pane {
                if tab_w >= 104.0 {
                    let split_w = 22.0;
                    let split_box = make_custom_box(
                        self.mtm,
                        NSRect::new(NSPoint::new(content_x, 6.0), NSSize::new(split_w, 16.0)),
                    );
                    split_box.setBorderWidth(1.0);
                    split_box.setBorderColor(if is_active {
                        &p.accent_cobalt
                    } else {
                        &p.rule_strong
                    });
                    split_box.setFillColor(&p.bg_paper);
                    let pane_label = match pane {
                        SplitPane::Left => "L",
                        SplitPane::Right => "R",
                    };
                    let split_lbl = make_attributed_label(
                        self.mtm,
                        &tracked_label_aligned(
                            pane_label,
                            &badge_font,
                            if is_active {
                                &p.accent_cobalt
                            } else {
                                &p.ink_primary
                            },
                            0.6,
                            NSTextAlignment::Center,
                            NSLineBreakMode::ByClipping,
                        ),
                        NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(split_w, 14.0)),
                    );
                    split_box.addSubview(&split_lbl);
                    cell.addSubview(&split_box);
                    content_x += split_w + 5.0;
                }
            }

            // Archival [PIN] badge for pinned tabs
            if tab.is_pinned && tab_w >= 112.0 && content_x + 34.0 + 48.0 < tab_w {
                let pin_w = 34.0;
                let pin_box = make_custom_box(
                    self.mtm,
                    NSRect::new(NSPoint::new(content_x, 6.0), NSSize::new(pin_w, 16.0)),
                );
                pin_box.setBorderWidth(1.0);
                pin_box.setBorderColor(&p.rule_strong);
                pin_box.setFillColor(&p.bg_paper);
                let pin_lbl = make_attributed_label(
                    self.mtm,
                    &tracked_label_aligned(
                        "PIN",
                        &badge_font,
                        &p.accent_cobalt,
                        0.8,
                        NSTextAlignment::Center,
                        NSLineBreakMode::ByClipping,
                    ),
                    NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(pin_w, 14.0)),
                );
                pin_box.addSubview(&pin_lbl);
                cell.addSubview(&pin_box);
                content_x += pin_w + 5.0;
            }

            // Sharp inverted [PRIV] badge for ephemeral tabs
            if tab.is_ephemeral && tab_w >= 118.0 && content_x + 40.0 + 48.0 < tab_w {
                let priv_w = 40.0;
                let priv_box = make_custom_box(
                    self.mtm,
                    NSRect::new(NSPoint::new(content_x, 6.0), NSSize::new(priv_w, 16.0)),
                );
                priv_box.setBorderWidth(0.0);
                priv_box.setFillColor(&p.inv_bg);
                let priv_lbl = make_attributed_label(
                    self.mtm,
                    &tracked_label_aligned(
                        "PRIV",
                        &badge_font,
                        &p.inv_fg,
                        0.8,
                        NSTextAlignment::Center,
                        NSLineBreakMode::ByClipping,
                    ),
                    NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(priv_w, 14.0)),
                );
                priv_box.addSubview(&priv_lbl);
                cell.addSubview(&priv_box);
                content_x += priv_w + 5.0;
            }

            let close_w = 22.0;
            let show_audio = (tab.is_playing_media || tab.is_muted) && tab_w >= 116.0;
            let audio_w = if show_audio { 48.0 } else { 0.0 };
            let audio_reserve = if show_audio { audio_w + 4.0 } else { 0.0 };
            let zzz_w = if is_suspended && !show_audio && tab_w >= 120.0 {
                38.0
            } else {
                0.0
            };
            let title_w = (tab_w - content_x - close_w - audio_reserve - zzz_w - 4.0).max(16.0);

            let title_text = tab.title.clone();

            let title_attr = if is_suspended {
                tracked_label(&title_text, &suspended_font, &p.ink_muted, 0.1)
            } else if is_active || is_split_companion {
                tracked_label(&title_text, &active_font, &p.ink_primary, 0.0)
            } else {
                tracked_label(&title_text, &regular_font, &p.ink_muted, 0.0)
            };

            let title_lbl = make_attributed_label(
                self.mtm,
                &title_attr,
                NSRect::new(NSPoint::new(content_x, 6.0), NSSize::new(title_w, 17.0)),
            );
            cell.addSubview(&title_lbl);

            // [ZZZ] mono indicator for suspended tabs
            if zzz_w > 0.0 {
                let zzz_lbl = make_attributed_label(
                    self.mtm,
                    &tracked_label_aligned(
                        "[ZZZ]",
                        &badge_font,
                        &p.ink_muted,
                        0.6,
                        NSTextAlignment::Right,
                        NSLineBreakMode::ByClipping,
                    ),
                    NSRect::new(
                        NSPoint::new(tab_w - close_w - zzz_w - 2.0, 6.0),
                        NSSize::new(zzz_w, 16.0),
                    ),
                );
                cell.addSubview(&zzz_lbl);
            }

            // Full-cell transparent select button (excluding clickable audio badge & close button)
            let select_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onSelectTab:)),
                    self.mtm,
                )
            };
            select_btn.setBordered(false);
            select_btn.setTag(tab.id.0 as isize);
            select_btn.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new((tab_w - close_w - audio_reserve).max(12.0), TAB_STRIP_HEIGHT - 1.0),
            ));
            cell.addSubview(&select_btn);

            // Clickable [AUDIO] / [MUTED] badge right before "×" (toggles mute without switching tab)
            if show_audio {
                let audio_x = tab_w - close_w - audio_w - 3.0;
                let audio_box = make_custom_box(
                    self.mtm,
                    NSRect::new(NSPoint::new(audio_x, 6.0), NSSize::new(audio_w, 16.0)),
                );
                audio_box.setBorderWidth(1.0);
                if tab.is_muted {
                    audio_box.setBorderColor(&p.ink_muted);
                    audio_box.setFillColor(&p.bg_recessed);
                } else {
                    audio_box.setBorderColor(&p.accent_cobalt);
                    audio_box.setFillColor(&p.bg_paper);
                }
                let audio_lbl = make_attributed_label(
                    self.mtm,
                    &tracked_label_aligned(
                        if tab.is_muted { "MUTED" } else { "AUDIO" },
                        &badge_font,
                        if tab.is_muted {
                            &p.ink_muted
                        } else {
                            &p.accent_cobalt
                        },
                        0.6,
                        NSTextAlignment::Center,
                        NSLineBreakMode::ByClipping,
                    ),
                    NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(audio_w, 14.0)),
                );
                audio_box.addSubview(&audio_lbl);
                cell.addSubview(&audio_box);

                let audio_btn = unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &NSString::from_str(""),
                        Some(&*self.delegate),
                        Some(sel!(onToggleMuteTab:)),
                        self.mtm,
                    )
                };
                audio_btn.setBordered(false);
                audio_btn.setTag(tab.id.0 as isize);
                audio_btn.setToolTip(Some(&NSString::from_str(if tab.is_muted {
                    "Unmute Tab (⌘M)"
                } else {
                    "Mute Tab (⌘M)"
                })));
                audio_btn.setFrame(NSRect::new(
                    NSPoint::new(audio_x, 2.0),
                    NSSize::new(audio_w, TAB_STRIP_HEIGHT - 4.0),
                ));
                cell.addSubview(&audio_btn);
            }

            // Close button "×"
            let close_btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onCloseTab:)),
                    self.mtm,
                )
            };
            close_btn.setBordered(false);
            close_btn.setAttributedTitle(&tracked_label_aligned(
                "×",
                &close_font,
                &p.ink_muted,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
            close_btn.setTag(tab.id.0 as isize);
            close_btn.setFrame(NSRect::new(
                NSPoint::new(tab_w - close_w - 1.0, 2.0),
                NSSize::new(close_w, TAB_STRIP_HEIGHT - 4.0),
            ));
            cell.addSubview(&close_btn);

            self.ui.tab_strip.addSubview(&cell);
            new_views.push(cell.into_super());
            x += tab_w;
        }

        // Right overflow indicator cell "»"
        if show_right_more {
            let nav_cell = make_custom_box(
                self.mtm,
                NSRect::new(
                    NSPoint::new(x, 1.0),
                    NSSize::new(overflow_btn_w, TAB_STRIP_HEIGHT - 1.0),
                ),
            );
            nav_cell.setBorderWidth(0.0);
            nav_cell.setFillColor(&p.bg_recessed);

            let right_rule = make_custom_box(
                self.mtm,
                NSRect::new(
                    NSPoint::new(overflow_btn_w - 1.0, 0.0),
                    NSSize::new(1.0, TAB_STRIP_HEIGHT - 1.0),
                ),
            );
            right_rule.setBorderWidth(0.0);
            right_rule.setFillColor(&p.rule_hairline);
            nav_cell.addSubview(&right_rule);

            let btn = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(""),
                    Some(&*self.delegate),
                    Some(sel!(onNextTab:)),
                    self.mtm,
                )
            };
            btn.setBordered(false);
            btn.setAttributedTitle(&tracked_label_aligned(
                "»",
                &mono_medium(12.0),
                &p.ink_muted,
                0.0,
                NSTextAlignment::Center,
                NSLineBreakMode::ByClipping,
            ));
            btn.setToolTip(Some(&NSString::from_str("Next Tab (⌃⇥)")));
            btn.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(overflow_btn_w - 1.0, TAB_STRIP_HEIGHT - 1.0),
            ));
            nav_cell.addSubview(&btn);

            self.ui.tab_strip.addSubview(&nav_cell);
            new_views.push(nav_cell.into_super());
            x += overflow_btn_w;
        }

        // Flush [ + ] grid cell on the right
        let plus_x = x.min((strip_w - plus_w).max(0.0));
        let plus_cell = make_custom_box(
            self.mtm,
            NSRect::new(
                NSPoint::new(plus_x, 1.0),
                NSSize::new(plus_w, TAB_STRIP_HEIGHT - 1.0),
            ),
        );
        plus_cell.setBorderWidth(0.0);
        plus_cell.setFillColor(&p.bg_base);

        let plus_right_rule = make_custom_box(
            self.mtm,
            NSRect::new(
                NSPoint::new(plus_w - 1.0, 0.0),
                NSSize::new(1.0, TAB_STRIP_HEIGHT - 1.0),
            ),
        );
        plus_right_rule.setBorderWidth(0.0);
        plus_right_rule.setFillColor(&p.rule_hairline);
        plus_cell.addSubview(&plus_right_rule);

        let plus_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(""),
                Some(&*self.delegate),
                Some(sel!(onNewTab:)),
                self.mtm,
            )
        };
        plus_btn.setBordered(false);
        plus_btn.setAttributedTitle(&tracked_label_aligned(
            "+",
            &mono_medium(13.0),
            &p.ink_primary,
            0.0,
            NSTextAlignment::Center,
            NSLineBreakMode::ByClipping,
        ));
        plus_btn.setToolTip(Some(&NSString::from_str("New Tab (⌘T)")));
        plus_btn.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(plus_w - 1.0, TAB_STRIP_HEIGHT - 1.0),
        ));
        plus_cell.addSubview(&plus_btn);

        self.ui.tab_strip.addSubview(&plus_cell);
        new_views.push(plus_cell.into_super());

        self.state.borrow_mut().tab_strip_subviews = new_views;
    }

    fn layout_views(&self) {
        let bounds = self.ui.root_view.bounds();
        let w = bounds.size.width;
        let h = bounds.size.height;

        let auto_hide_single = self.services.config.borrow().auto_hide_single_tab;
        let (
            show_top_bar,
            show_tab_strip,
            find_visible,
            switcher_visible,
            switcher_rows,
            autocomplete_visible,
            autocomplete_rows,
        ) = {
            let st = self.state.borrow();
            let top = !st.zen_mode || st.zen_omnibar_temp;
            let strip = !st.zen_mode && (!auto_hide_single || st.tab_manager.len() > 1);
            (
                top,
                strip,
                st.find_visible,
                st.switcher_visible,
                st.switcher_items.len(),
                st.autocomplete_visible,
                st.autocomplete_items.len(),
            )
        };

        let top_h = if show_top_bar { TOP_BAR_HEIGHT } else { 0.0 };
        let strip_h = if show_tab_strip { TAB_STRIP_HEIGHT } else { 0.0 };

        // Top chrome bar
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
        set_frame_if_changed(
            &self.ui.web_container,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, web_h)),
        );

        let split_opt = self.state.borrow().tab_manager.split_state();
        if let Some(split) = split_opt {
            let left_w = ((w - 1.0) * split.ratio)
                .round()
                .clamp(160.0, (w - 161.0).max(160.0));
            let right_w = (w - left_w - 1.0).max(0.0);
            let pane_h = (web_h - 2.0).max(0.0);

            if let Some(left_host) = self.visible_host_for_tab(split.left_id) {
                set_webview_frame_if_attached(
                    &self.ui.web_container,
                    &left_host,
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(left_w, pane_h)),
                );
            }
            if let Some(right_host) = self.visible_host_for_tab(split.right_id) {
                set_webview_frame_if_attached(
                    &self.ui.web_container,
                    &right_host,
                    NSRect::new(NSPoint::new(left_w + 1.0, 0.0), NSSize::new(right_w, pane_h)),
                );
            }

            let was_split_hidden = self.ui.split_divider.isHidden();
            self.ui.split_divider.setHidden(false);
            self.ui.split_divider.set_divider_frame(left_w, web_h);

            self.ui.split_focus_left.setHidden(false);
            set_frame_if_changed(
                &self.ui.split_focus_left,
                NSRect::new(NSPoint::new(0.0, pane_h), NSSize::new(left_w, 2.0)),
            );

            self.ui.split_focus_right.setHidden(false);
            set_frame_if_changed(
                &self.ui.split_focus_right,
                NSRect::new(NSPoint::new(left_w + 1.0, pane_h), NSSize::new(right_w, 2.0)),
            );
            self.update_split_focus_colors();
            if was_split_hidden {
                self.bring_overlays_to_front();
            }
        } else {
            self.ui.split_divider.setHidden(true);
            self.ui.split_focus_left.setHidden(true);
            self.ui.split_focus_right.setHidden(true);

            if let Some(host) = self.active_visible_host() {
                set_webview_frame_if_attached(
                    &self.ui.web_container,
                    &host,
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, web_h)),
                );
            }
        }

        // Inline Find Bar (flush top-right with 1px strong border)
        self.ui.find_bar.setHidden(!find_visible);
        if find_visible {
            let fx = (w - FIND_BAR_WIDTH - 12.0).max(8.0);
            let fy = (web_h - FIND_BAR_HEIGHT - 10.0).max(8.0);
            set_frame_if_changed(
                &self.ui.find_bar,
                NSRect::new(
                    NSPoint::new(fx, fy),
                    NSSize::new(FIND_BAR_WIDTH, FIND_BAR_HEIGHT),
                ),
            );
        }

        // Omnibar Autocomplete Dropdown (flush below omnibar_box)
        self.ui
            .autocomplete_container
            .setHidden(!autocomplete_visible || !show_top_bar);
        if autocomplete_visible && show_top_bar && autocomplete_rows > 0 {
            let omni_frame = self.ui.omnibar_box.frame();
            let ac_w = omni_frame.size.width.max(240.0);
            let list_h = (autocomplete_rows as f64) * AUTOCOMPLETE_ROW_HEIGHT;
            let ac_h = list_h + 2.0;
            let ac_x = omni_frame.origin.x;
            let ac_y = (h - top_h - ac_h).max(16.0);
            self.ui.autocomplete_container.setFrame(NSRect::new(
                NSPoint::new(ac_x, ac_y),
                NSSize::new(ac_w, ac_h),
            ));
            self.ui.autocomplete_list.setFrame(NSRect::new(
                NSPoint::new(1.0, 1.0),
                NSSize::new((ac_w - 2.0).max(238.0), list_h),
            ));
        }

        // Command & Tab Switcher (opaque 0px Swiss editorial sheet)
        self.ui.switcher_container.setHidden(!switcher_visible);
        if switcher_visible {
            let card_w = SWITCHER_WIDTH.min((w - 32.0).max(340.0));
            let list_h = (switcher_rows as f64) * SWITCHER_ROW_HEIGHT;
            let card_h = SWITCHER_HEADER_HEIGHT + SWITCHER_INPUT_HEIGHT + list_h + 2.0;
            let sx = ((w - card_w) * 0.5).max(8.0);
            let sy = (h - top_h - card_h - 28.0).max(16.0);

            self.ui.switcher_container.setFrame(NSRect::new(
                NSPoint::new(sx, sy),
                NSSize::new(card_w, card_h),
            ));

            let inner_w = card_w - 2.0;
            let header_y = card_h - 1.0 - SWITCHER_HEADER_HEIGHT;
            self.ui.switcher_header.setFrame(NSRect::new(
                NSPoint::new(1.0, header_y),
                NSSize::new(inner_w, SWITCHER_HEADER_HEIGHT),
            ));
            self.ui.switcher_title.setFrame(NSRect::new(
                NSPoint::new(14.0, 7.0),
                NSSize::new(inner_w - 80.0, 20.0),
            ));
            self.ui.switcher_esc.setFrame(NSRect::new(
                NSPoint::new(inner_w - 58.0, 9.0),
                NSSize::new(44.0, 16.0),
            ));
            self.ui.switcher_header_rule.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(inner_w, 1.0),
            ));

            let input_y = header_y - SWITCHER_INPUT_HEIGHT;
            self.ui.switcher_input_box.setFrame(NSRect::new(
                NSPoint::new(1.0, input_y),
                NSSize::new(inner_w, SWITCHER_INPUT_HEIGHT),
            ));
            self.ui.switcher_prompt.setFrame(NSRect::new(
                NSPoint::new(14.0, 10.0),
                NSSize::new(18.0, 20.0),
            ));
            self.ui.switcher_field.setFrame(NSRect::new(
                NSPoint::new(34.0, 10.0),
                NSSize::new(inner_w - 48.0, 20.0),
            ));
            self.ui.switcher_divider.setHidden(switcher_rows == 0);
            self.ui.switcher_divider.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(inner_w, 1.0),
            ));

            self.ui.switcher_list.setFrame(NSRect::new(
                NSPoint::new(1.0, 1.0),
                NSSize::new(inner_w, list_h),
            ));
        }

        self.update_progress_bar();
    }

    fn layout_traffic_lights(&self) {
        if self
            .ui
            .window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen)
        {
            return;
        }

        let buttons = [
            self.ui.window.standardWindowButton(NSWindowButton::CloseButton),
            self.ui
                .window
                .standardWindowButton(NSWindowButton::MiniaturizeButton),
            self.ui.window.standardWindowButton(NSWindowButton::ZoomButton),
        ];

        let Some(first) = buttons[0].as_ref() else {
            return;
        };
        // SAFETY: Querying a live standard window button's superview on the main thread.
        let Some(superview) = (unsafe { first.superview() }) else {
            return;
        };

        let sv_h = superview.frame().size.height;
        let is_flipped = superview.isFlipped();
        // Match the vertical center of the 39pt top-bar cells above the 1px bottom hairline.
        let target_center_from_top = (TOP_BAR_HEIGHT - 1.0) / 2.0;
        // Symmetric 14pt left & right margins inside the 80pt gutter (12pt dots, 20pt pitch).
        let centers_x = [20.0_f64, 40.0_f64, 60.0_f64];

        for (btn_opt, center_x) in buttons.into_iter().zip(centers_x) {
            if let Some(btn) = btn_opt {
                let size = btn.frame().size;
                let origin_x = (center_x - size.width / 2.0).round();
                let origin_y = if is_flipped {
                    (target_center_from_top - size.height / 2.0).round()
                } else {
                    (sv_h - target_center_from_top - size.height / 2.0).round()
                };
                btn.setFrameOrigin(NSPoint::new(origin_x, origin_y));
            }
        }
    }

    fn layout_top_bar_contents(&self) {
        self.layout_traffic_lights();

        let w = self.ui.top_bar.bounds().size.width;
        if w <= 10.0 {
            return;
        }

        let cell_h = TOP_BAR_HEIGHT - 1.0;

        // Left cells: traffic-light gutter (80px windowed, 10px in native macOS fullscreen) | [←] | [→] | DRIEICE |
        let is_win_fullscreen = self
            .ui
            .window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        let mut lx = if is_win_fullscreen {
            FULLSCREEN_LEFT_INSET
        } else {
            TRAFFIC_LIGHT_INSET
        };
        self.ui.div_left_1.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(1.0, cell_h),
        ));
        lx += 1.0;

        self.ui.back_btn.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(34.0, cell_h),
        ));
        lx += 34.0;

        self.ui.div_left_2.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(1.0, cell_h),
        ));
        lx += 1.0;

        self.ui.forward_btn.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(34.0, cell_h),
        ));
        lx += 34.0;

        self.ui.div_left_3.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(1.0, cell_h),
        ));
        lx += 1.0;

        self.ui.brand_btn.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(88.0, cell_h),
        ));
        lx += 88.0;

        self.ui.div_left_4.setFrame(NSRect::new(
            NSPoint::new(lx, 1.0),
            NSSize::new(1.0, cell_h),
        ));
        lx += 1.0;

        // Right cells: | [status] | [SHIELD: ON] | [☾]
        let mut rx = w;

        let theme_w = 40.0;
        rx -= theme_w;
        self.ui.theme_btn.setFrame(NSRect::new(
            NSPoint::new(rx, 1.0),
            NSSize::new(theme_w, cell_h),
        ));

        rx -= 1.0;
        self.ui.div_right_2.setFrame(NSRect::new(
            NSPoint::new(rx, 1.0),
            NSSize::new(1.0, cell_h),
        ));

        let shield_w = 104.0;
        rx -= shield_w;
        self.ui.shield_btn.setFrame(NSRect::new(
            NSPoint::new(rx, 1.0),
            NSSize::new(shield_w, cell_h),
        ));

        rx -= 1.0;
        self.ui.div_right_1.setFrame(NSRect::new(
            NSPoint::new(rx, 1.0),
            NSSize::new(1.0, cell_h),
        ));

        // Optional clickable [UPDATE vX.Y.Z] cell just left of Shield divider
        if !self.ui.update_btn.isHidden() {
            let upd_w = 114.0;
            rx -= upd_w;
            self.ui.update_btn.setFrame(NSRect::new(
                NSPoint::new(rx, 1.0),
                NSSize::new(upd_w, cell_h),
            ));
            rx -= 1.0;
            self.ui.div_right_update.setFrame(NSRect::new(
                NSPoint::new(rx, 1.0),
                NSSize::new(1.0, cell_h),
            ));
        }

        // Optional status / suspended-count cell just left of Shield/Update divider
        if !self.ui.status_pill.isHidden() {
            let text_len = self.ui.status_label.stringValue().to_string().len();
            let pill_w = ((text_len as f64) * 7.2 + 16.0).clamp(64.0, 168.0);
            rx -= pill_w + 8.0;
            self.ui.status_pill.setFrame(NSRect::new(
                NSPoint::new(rx, 8.0),
                NSSize::new(pill_w, 24.0),
            ));
            self.ui.status_label.setFrame(NSRect::new(
                NSPoint::new(4.0, 4.0),
                NSSize::new(pill_w - 8.0, 16.0),
            ));
        }

        // Center expanding 0px omnibar cell
        let omni_x = lx + 8.0;
        let omni_w = (rx - omni_x - 8.0).max(120.0);
        self.ui.omnibar_box.setFrame(NSRect::new(
            NSPoint::new(omni_x, 6.0),
            NSSize::new(omni_w, 28.0),
        ));
        self.ui.omnibar.setFrame(NSRect::new(
            NSPoint::new(10.0, 5.0),
            NSSize::new((omni_w - 20.0).max(40.0), 18.0),
        ));

        self.ui.top_separator.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(w, 1.0),
        ));
    }

    fn bring_overlays_to_front(&self) {
        let split_divider: &NSView = &self.ui.split_divider;
        let split_focus_left: &NSView = &self.ui.split_focus_left;
        let split_focus_right: &NSView = &self.ui.split_focus_right;
        let find_bar: &NSView = &self.ui.find_bar;

        let focus_left_ptr = split_focus_left as *const NSView;
        let focus_right_ptr = split_focus_right as *const NSView;
        let find_bar_ptr = find_bar as *const NSView;

        promote_visible_overlay(
            &self.ui.web_container,
            split_divider,
            &[focus_left_ptr, focus_right_ptr, find_bar_ptr],
        );
        promote_visible_overlay(
            &self.ui.web_container,
            split_focus_left,
            &[focus_right_ptr, find_bar_ptr],
        );
        promote_visible_overlay(&self.ui.web_container, split_focus_right, &[find_bar_ptr]);
        promote_visible_overlay(&self.ui.web_container, find_bar, &[]);

        let autocomplete: &NSView = &self.ui.autocomplete_container;
        let switcher: &NSView = &self.ui.switcher_container;
        let switcher_ptr = switcher as *const NSView;

        promote_visible_overlay(&self.ui.root_view, autocomplete, &[switcher_ptr]);
        promote_visible_overlay(&self.ui.root_view, switcher, &[]);
    }

    fn active_live_host(&self) -> Option<Rc<WebViewHost>> {
        let st = self.state.borrow();
        let active_id = st.tab_manager.active_id()?;
        match st.tabs.get(&active_id) {
            Some(LiveOrSuspendedTab::Live(host)) => Some(host.clone()),
            _ => None,
        }
    }

    fn visible_host_for_tab(&self, id: TabId) -> Option<Rc<WebViewHost>> {
        let st = self.state.borrow();
        if let Some(reader) = st.reader_hosts.get(&id) {
            return Some(reader.clone());
        }
        match st.tabs.get(&id) {
            Some(LiveOrSuspendedTab::Live(host)) => Some(host.clone()),
            _ => None,
        }
    }

    fn active_visible_host(&self) -> Option<Rc<WebViewHost>> {
        let active_id = self.state.borrow().tab_manager.active_id()?;
        self.visible_host_for_tab(active_id)
    }

    fn sync_visible_webviews(&self) {
        let visibility: Vec<(TabId, bool)> = {
            let st = self.state.borrow();
            st.tab_manager
                .tabs()
                .iter()
                .map(|t| (t.id, st.tab_manager.is_visible_tab(t.id)))
                .collect()
        };
        for (id, visible) in visibility {
            self.set_tab_hidden(id, !visible);
        }
    }

    fn set_tab_hidden(&self, id: TabId, hidden: bool) {
        let (underlying, reader) = {
            let st = self.state.borrow();
            let underlying = match st.tabs.get(&id) {
                Some(LiveOrSuspendedTab::Live(h)) => Some(h.clone()),
                _ => None,
            };
            let reader = st.reader_hosts.get(&id).cloned();
            (underlying, reader)
        };
        if hidden {
            if let Some(h) = underlying {
                h.web_view().setHidden(true);
            }
            if let Some(r) = reader {
                r.web_view().setHidden(true);
            }
        } else if let Some(r) = reader {
            if let Some(h) = underlying {
                h.web_view().setHidden(true);
            }
            r.web_view().setHidden(false);
        } else if let Some(h) = underlying {
            h.web_view().setHidden(false);
        }
    }

    fn focus_active_webview(&self) {
        if let Some(host) = self.active_visible_host() {
            let _ = self.ui.window.makeFirstResponder(Some(host.web_view()));
        }
    }
}

fn is_internal_url(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("drieice://")
}

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_newtab_url(url: &str) -> bool {
    let base = url
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "drieice://newtab" || base == "drieice://newtab/"
}

fn is_system_url(url: &str) -> bool {
    let base = url
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "drieice://system" || base == "drieice://system/"
}

fn is_settings_url(url: &str) -> bool {
    let base = url
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "drieice://settings" || base == "drieice://settings/"
}

fn build_ui(
    mtm: MainThreadMarker,
    delegate: &WindowDelegateHandler,
    controller_weak: Weak<BrowserWindowController>,
    initial_theme: ThemePreference,
) -> UiHandles {
    let p = EditorialPalette::for_theme(initial_theme);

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
    window.setTitle(&NSString::from_str("DRIEICE"));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    window.setAppearance(window_appearance(initial_theme).as_deref());
    window.setBackgroundColor(Some(&p.bg_base));
    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window.center();

    let root_view = NSView::initWithFrame(mtm.alloc(), rect);
    root_view.setWantsLayer(true);
    root_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    window.setContentView(Some(&root_view));

    // 1. Top Chrome Bar (40px Swiss grid, 0px radius)
    let top_bar = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT),
            NSSize::new(DEFAULT_WIN_WIDTH, TOP_BAR_HEIGHT),
        ),
    );
    top_bar.setFillColor(&p.bg_base);
    top_bar.setBorderWidth(0.0);

    let div_left_1 = make_hairline(mtm, &p.rule_hairline);
    let div_left_2 = make_hairline(mtm, &p.rule_hairline);
    let div_left_3 = make_hairline(mtm, &p.rule_hairline);
    let div_left_4 = make_hairline(mtm, &p.rule_hairline);
    let div_right_update = make_hairline(mtm, &p.rule_hairline);
    div_right_update.setHidden(true);
    let div_right_1 = make_hairline(mtm, &p.rule_hairline);
    let div_right_2 = make_hairline(mtm, &p.rule_hairline);

    let back_btn = make_flat_button(mtm, "Back (⌘[)", delegate, sel!(onBack:));
    let forward_btn = make_flat_button(mtm, "Forward (⌘])", delegate, sel!(onForward:));
    back_btn.setEnabled(false);
    forward_btn.setEnabled(false);

    let brand_btn = make_flat_button(mtm, "New Tab Folio (drieice://newtab)", delegate, sel!(onHome:));

    let omnibar_box = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(230.0, 6.0), NSSize::new(600.0, 28.0)),
    );
    omnibar_box.setBorderWidth(1.0);
    omnibar_box.setBorderColor(&p.rule_hairline);
    omnibar_box.setFillColor(&p.bg_paper);

    let omnibar = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    omnibar.setBordered(false);
    omnibar.setBezeled(false);
    omnibar.setDrawsBackground(false);
    omnibar.setEditable(true);
    omnibar.setSelectable(true);
    omnibar.setUsesSingleLineMode(true);
    omnibar.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    omnibar.setFocusRingType(NSFocusRingType::None);
    omnibar.setFont(Some(&mono_regular(12.5)));
    omnibar.setTextColor(Some(&p.ink_primary));
    omnibar.setTag(TAG_OMNIBAR);
    unsafe {
        omnibar.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    omnibar_box.addSubview(&omnibar);

    let status_pill = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 8.0), NSSize::new(88.0, 24.0)),
    );
    status_pill.setBorderWidth(1.0);
    status_pill.setBorderColor(&p.rule_hairline);
    status_pill.setFillColor(&p.bg_recessed);
    status_pill.setHidden(true);

    let status_label = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    status_label.setEditable(false);
    status_label.setSelectable(false);
    status_label.setBordered(false);
    status_label.setBezeled(false);
    status_label.setDrawsBackground(false);
    status_label.setUsesSingleLineMode(true);
    status_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    status_pill.addSubview(&status_label);

    let update_btn = make_flat_button(
        mtm,
        "Upgrade DrieIce & Relaunch",
        delegate,
        sel!(onInstallUpdate:),
    );
    update_btn.setHidden(true);

    let shield_btn = make_flat_button(
        mtm,
        "Toggle Content Blocker Shield (⇧⌘S)",
        delegate,
        sel!(onShield:),
    );
    let theme_btn = make_flat_button(
        mtm,
        "Toggle Parchment / Obsidian Theme (⇧⌘D)",
        delegate,
        sel!(onToggleTheme:),
    );

    let top_separator = make_hairline(mtm, &p.rule_strong);

    let progress_bar = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, PROGRESS_BAR_HEIGHT)),
    );
    progress_bar.setBorderWidth(0.0);
    progress_bar.setFillColor(&p.accent_cobalt);
    progress_bar.setHidden(true);

    top_bar.addSubview(&div_left_1);
    top_bar.addSubview(&back_btn);
    top_bar.addSubview(&div_left_2);
    top_bar.addSubview(&forward_btn);
    top_bar.addSubview(&div_left_3);
    top_bar.addSubview(&brand_btn);
    top_bar.addSubview(&div_left_4);
    top_bar.addSubview(&omnibar_box);
    top_bar.addSubview(&status_pill);
    top_bar.addSubview(&div_right_update);
    top_bar.addSubview(&update_btn);
    top_bar.addSubview(&div_right_1);
    top_bar.addSubview(&shield_btn);
    top_bar.addSubview(&div_right_2);
    top_bar.addSubview(&theme_btn);
    top_bar.addSubview(&top_separator);
    top_bar.addSubview(&progress_bar);

    root_view.addSubview(&top_bar);

    // 2. Editorial Index Tab Strip (30px, flush Swiss grid)
    let tab_strip = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT - TAB_STRIP_HEIGHT),
            NSSize::new(DEFAULT_WIN_WIDTH, TAB_STRIP_HEIGHT),
        ),
    );
    tab_strip.setFillColor(&p.bg_base);
    tab_strip.setBorderWidth(0.0);

    let tab_strip_separator = make_hairline(mtm, &p.rule_strong);
    tab_strip.addSubview(&tab_strip_separator);
    root_view.addSubview(&tab_strip);

    // 3. Web Content Container
    let web_container = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(DEFAULT_WIN_WIDTH, DEFAULT_WIN_HEIGHT - TOP_BAR_HEIGHT),
        ),
    );
    web_container.setWantsLayer(true);
    root_view.addSubview(&web_container);

    // 3b. Dual-Folio Split View divider & 2px top focus bars (hidden when not split)
    let drag_weak = controller_weak.clone();
    let reset_weak = controller_weak;
    let split_divider = SplitDividerView::new(
        mtm,
        &p.rule_strong,
        move |ratio| {
            if let Some(ctrl) = drag_weak.upgrade() {
                ctrl.on_split_divider_dragged(ratio);
            }
        },
        move || {
            if let Some(ctrl) = reset_weak.upgrade() {
                ctrl.on_split_divider_reset();
            }
        },
    );
    split_divider.setHidden(true);
    web_container.addSubview(&split_divider);

    let split_focus_left = make_hairline(mtm, &p.accent_cobalt);
    split_focus_left.setHidden(true);
    web_container.addSubview(&split_focus_left);

    let split_focus_right = make_hairline(mtm, &p.rule_hairline);
    split_focus_right.setHidden(true);
    web_container.addSubview(&split_focus_right);

    // 4. Inline Find-in-Page Bar (0px opaque Swiss cell, 1px solid rule_strong)
    let find_bar = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(FIND_BAR_WIDTH, FIND_BAR_HEIGHT),
        ),
    );
    find_bar.setBorderWidth(1.0);
    find_bar.setBorderColor(&p.rule_strong);
    find_bar.setFillColor(&p.bg_base);
    find_bar.setHidden(true);

    let find_prefix = make_attributed_label(
        mtm,
        &tracked_label("FIND /", &mono_medium(10.5), &p.accent_cobalt, 1.0),
        NSRect::new(NSPoint::new(10.0, 9.0), NSSize::new(50.0, 16.0)),
    );
    find_bar.addSubview(&find_prefix);

    let find_field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    find_field.setBordered(false);
    find_field.setBezeled(false);
    find_field.setDrawsBackground(false);
    find_field.setEditable(true);
    find_field.setSelectable(true);
    find_field.setUsesSingleLineMode(true);
    find_field.setFocusRingType(NSFocusRingType::None);
    find_field.setFont(Some(&mono_regular(12.0)));
    find_field.setTextColor(Some(&p.ink_primary));
    find_field.setTag(TAG_FIND_FIELD);
    find_field.setFrame(NSRect::new(
        NSPoint::new(62.0, 7.0),
        NSSize::new(FIND_BAR_WIDTH - 160.0, 20.0),
    ));
    unsafe {
        find_field.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    find_bar.addSubview(&find_field);

    let find_div_1 = make_hairline(mtm, &p.rule_hairline);
    find_div_1.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 93.0, 1.0),
        NSSize::new(1.0, FIND_BAR_HEIGHT - 2.0),
    ));
    let find_prev_btn = make_flat_button(mtm, "Previous Match (⇧↩)", delegate, sel!(onFindPrev:));
    find_prev_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 92.0, 1.0),
        NSSize::new(30.0, FIND_BAR_HEIGHT - 2.0),
    ));

    let find_div_2 = make_hairline(mtm, &p.rule_hairline);
    find_div_2.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 62.0, 1.0),
        NSSize::new(1.0, FIND_BAR_HEIGHT - 2.0),
    ));
    let find_next_btn = make_flat_button(mtm, "Next Match (↩)", delegate, sel!(onFindNext:));
    find_next_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 61.0, 1.0),
        NSSize::new(30.0, FIND_BAR_HEIGHT - 2.0),
    ));

    let find_div_3 = make_hairline(mtm, &p.rule_hairline);
    find_div_3.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 31.0, 1.0),
        NSSize::new(1.0, FIND_BAR_HEIGHT - 2.0),
    ));
    let find_close_btn = make_flat_button(mtm, "Close Find (⎋)", delegate, sel!(onFindClose:));
    find_close_btn.setFrame(NSRect::new(
        NSPoint::new(FIND_BAR_WIDTH - 30.0, 1.0),
        NSSize::new(29.0, FIND_BAR_HEIGHT - 2.0),
    ));

    find_bar.addSubview(&find_div_1);
    find_bar.addSubview(&find_prev_btn);
    find_bar.addSubview(&find_div_2);
    find_bar.addSubview(&find_next_btn);
    find_bar.addSubview(&find_div_3);
    find_bar.addSubview(&find_close_btn);
    web_container.addSubview(&find_bar);

    // 4b. Omnibar Autocomplete Dropdown (0px opaque Swiss box, 1px solid rule_strong)
    let autocomplete_container = make_custom_box(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 34.0)),
    );
    autocomplete_container.setBorderWidth(1.0);
    autocomplete_container.setBorderColor(&p.rule_strong);
    autocomplete_container.setFillColor(&p.bg_base);
    autocomplete_container.setHidden(true);

    let autocomplete_list = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(1.0, 1.0), NSSize::new(398.0, 32.0)),
    );
    autocomplete_container.addSubview(&autocomplete_list);
    root_view.addSubview(&autocomplete_container);

    // 5. Command & Tab Switcher (0px opaque Swiss editorial sheet, NO blur)
    let switcher_container = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(SWITCHER_WIDTH, SWITCHER_HEADER_HEIGHT + SWITCHER_INPUT_HEIGHT),
        ),
    );
    switcher_container.setBorderWidth(1.0);
    switcher_container.setBorderColor(&p.rule_strong);
    switcher_container.setFillColor(&p.bg_base);
    switcher_container.setHidden(true);

    let switcher_header = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(1.0, SWITCHER_INPUT_HEIGHT),
            NSSize::new(SWITCHER_WIDTH - 2.0, SWITCHER_HEADER_HEIGHT),
        ),
    );
    switcher_header.setBorderWidth(0.0);
    switcher_header.setFillColor(&p.bg_recessed);

    let switcher_title = make_attributed_label(
        mtm,
        &tracked_label("Index & Commands", &serif_display(16.0), &p.ink_primary, -0.2),
        NSRect::new(NSPoint::new(14.0, 7.0), NSSize::new(320.0, 20.0)),
    );
    let switcher_esc = make_attributed_label(
        mtm,
        &tracked_label_aligned(
            "ESC",
            &mono_medium(10.0),
            &p.ink_muted,
            1.2,
            NSTextAlignment::Right,
            NSLineBreakMode::ByClipping,
        ),
        NSRect::new(NSPoint::new(SWITCHER_WIDTH - 60.0, 9.0), NSSize::new(44.0, 16.0)),
    );
    let switcher_header_rule = make_hairline(mtm, &p.rule_hairline);
    switcher_header.addSubview(&switcher_title);
    switcher_header.addSubview(&switcher_esc);
    switcher_header.addSubview(&switcher_header_rule);
    switcher_container.addSubview(&switcher_header);

    let switcher_input_box = make_custom_box(
        mtm,
        NSRect::new(
            NSPoint::new(1.0, 1.0),
            NSSize::new(SWITCHER_WIDTH - 2.0, SWITCHER_INPUT_HEIGHT),
        ),
    );
    switcher_input_box.setBorderWidth(0.0);
    switcher_input_box.setFillColor(&p.bg_paper);

    let switcher_prompt = NSTextField::textFieldWithString(&NSString::from_str(">"), mtm);
    switcher_prompt.setEditable(false);
    switcher_prompt.setSelectable(false);
    switcher_prompt.setBordered(false);
    switcher_prompt.setBezeled(false);
    switcher_prompt.setDrawsBackground(false);
    switcher_prompt.setFont(Some(&mono_medium(14.0)));
    switcher_prompt.setTextColor(Some(&p.accent_cobalt));
    switcher_input_box.addSubview(&switcher_prompt);

    let switcher_field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    switcher_field.setBordered(false);
    switcher_field.setBezeled(false);
    switcher_field.setDrawsBackground(false);
    switcher_field.setEditable(true);
    switcher_field.setSelectable(true);
    switcher_field.setUsesSingleLineMode(true);
    switcher_field.setFocusRingType(NSFocusRingType::None);
    switcher_field.setFont(Some(&mono_regular(13.0)));
    switcher_field.setTextColor(Some(&p.ink_primary));
    switcher_field.setTag(TAG_SWITCHER_FIELD);
    unsafe {
        switcher_field.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    }
    switcher_input_box.addSubview(&switcher_field);

    let switcher_divider = make_hairline(mtm, &p.rule_strong);
    switcher_input_box.addSubview(&switcher_divider);
    switcher_container.addSubview(&switcher_input_box);

    let switcher_list = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(1.0, 1.0), NSSize::new(SWITCHER_WIDTH - 2.0, 0.0)),
    );
    switcher_container.addSubview(&switcher_list);

    root_view.addSubview(&switcher_container);

    UiHandles {
        window,
        root_view,
        top_bar,
        div_left_1,
        back_btn,
        div_left_2,
        forward_btn,
        div_left_3,
        brand_btn,
        div_left_4,
        omnibar_box,
        omnibar,
        status_pill,
        status_label,
        div_right_update,
        update_btn,
        div_right_1,
        shield_btn,
        div_right_2,
        theme_btn,
        progress_bar,
        top_separator,
        tab_strip,
        tab_strip_separator,
        web_container,
        split_divider,
        split_focus_left,
        split_focus_right,
        find_bar,
        find_prefix,
        find_field,
        find_div_1,
        find_prev_btn,
        find_div_2,
        find_next_btn,
        find_div_3,
        find_close_btn,
        autocomplete_container,
        autocomplete_list,
        switcher_container,
        switcher_header,
        switcher_title,
        switcher_esc,
        switcher_header_rule,
        switcher_input_box,
        switcher_prompt,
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
    b.setCornerRadius(0.0);
    b
}

fn make_hairline(mtm: MainThreadMarker, color: &NSColor) -> Retained<NSBox> {
    let b = make_custom_box(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0)));
    b.setBorderWidth(0.0);
    b.setFillColor(color);
    b
}

fn make_flat_button(
    mtm: MainThreadMarker,
    tooltip: &str,
    delegate: &WindowDelegateHandler,
    action: Sel,
) -> Retained<NSButton> {
    let btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(""),
            Some(delegate),
            Some(action),
            mtm,
        )
    };
    btn.setBordered(false);
    btn.setToolTip(Some(&NSString::from_str(tooltip)));
    btn
}

fn trim_release_notes(notes: &str, max_chars: usize) -> String {
    let trimmed = notes.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    if trimmed.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn make_attributed_label(
    mtm: MainThreadMarker,
    text: &objc2_foundation::NSAttributedString,
    frame: NSRect,
) -> Retained<NSTextField> {
    let lbl = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    lbl.setEditable(false);
    lbl.setSelectable(false);
    lbl.setBordered(false);
    lbl.setBezeled(false);
    lbl.setDrawsBackground(false);
    lbl.setUsesSingleLineMode(true);
    lbl.setAttributedStringValue(text);
    lbl.setFrame(frame);
    lbl
}

fn frames_nearly_equal(a: NSRect, b: NSRect) -> bool {
    (a.origin.x - b.origin.x).abs() < 0.5
        && (a.origin.y - b.origin.y).abs() < 0.5
        && (a.size.width - b.size.width).abs() < 0.5
        && (a.size.height - b.size.height).abs() < 0.5
}

fn set_frame_if_changed(view: &NSView, target: NSRect) {
    if !frames_nearly_equal(view.frame(), target) {
        view.setFrame(target);
    }
}

/// Updates a `WKWebView`'s frame only when it is NOT in HTML5 Element Fullscreen, is currently
/// attached directly to `web_container` (not reparented inside WebKit's `WKFullScreenWindow`),
/// and its frame actually differs from `target`.
fn set_webview_frame_if_attached(web_container: &NSView, host: &WebViewHost, target: NSRect) {
    if host.is_in_fullscreen() {
        return;
    }
    let web_view = host.web_view();
    // SAFETY: Reading `NSView.superview` on the main thread.
    let Some(superview) = (unsafe { web_view.superview() }) else {
        return;
    };
    let superview_ptr = (&*superview) as *const NSView;
    let container_ptr = web_container as *const NSView;
    if superview_ptr != container_ptr {
        return;
    }
    set_frame_if_changed(web_view, target);
}

/// Promotes `overlay` to the top of `parent`'s subview list **only** when it is visible
/// (`!overlay.isHidden()`) and at least one sibling not in `allowed_above` is ordered after it.
///
/// Hidden overlays are never removed/re-added, and already-topmost visible overlays incur zero
/// AppKit/CoreAnimation subview mutations.
fn promote_visible_overlay(parent: &NSView, overlay: &NSView, allowed_above: &[*const NSView]) {
    if overlay.isHidden() {
        return;
    }

    let overlay_ptr = overlay as *const NSView;
    let subviews = parent.subviews();
    let count = subviews.count();

    let mut overlay_idx: Option<usize> = None;
    let mut needs_promote = false;

    for i in 0..count {
        let sub = subviews.objectAtIndex(i);
        let sub_ptr = (&*sub) as *const NSView;
        if sub_ptr == overlay_ptr {
            overlay_idx = Some(i);
        } else if overlay_idx.is_some() && !allowed_above.contains(&sub_ptr) {
            needs_promote = true;
            break;
        }
    }

    if overlay_idx.is_none() || needs_promote {
        overlay.removeFromSuperview();
        parent.addSubview(overlay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_nearly_equal_handles_subpixel_jitter_and_changes() {
        let base = NSRect::new(NSPoint::new(10.0, 20.0), NSSize::new(1240.0, 750.0));
        let jitter = NSRect::new(NSPoint::new(10.2, 19.7), NSSize::new(1240.4, 749.6));
        let moved = NSRect::new(NSPoint::new(11.0, 20.0), NSSize::new(1240.0, 750.0));
        let resized = NSRect::new(NSPoint::new(10.0, 20.0), NSSize::new(1240.0, 751.0));

        assert!(frames_nearly_equal(base, base));
        assert!(frames_nearly_equal(base, jitter));
        assert!(!frames_nearly_equal(base, moved));
        assert!(!frames_nearly_equal(base, resized));
    }
}
