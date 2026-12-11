use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEventModifierFlags,
    NSImage, NSMenu, NSMenuItem,
};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSString, NSURL};

use crate::core::blocker::compile_rules_json;
use crate::core::config::{blocklist_path, BrowserConfig, ThemePreference};
use crate::core::history::HistoryStore;
use crate::core::keymap::Command;
use crate::platform::macos::blocker_bridge::load_or_compile_rules;
use crate::platform::macos::downloads::DownloadManager;
use crate::platform::macos::window::{BrowserWindowController, SharedServices};

/// AppKit right/left arrow function key characters for menu key equivalents.
const NS_LEFT_ARROW_FUNCTION_KEY: &str = "\u{F702}";
const NS_RIGHT_ARROW_FUNCTION_KEY: &str = "\u{F703}";

const WINDOW_CASCADE_DX: f64 = 24.0;
const WINDOW_CASCADE_DY: f64 = -24.0;

struct AppState {
    mtm: MainThreadMarker,
    initial_config: RefCell<Option<BrowserConfig>>,
    services: RefCell<Option<Rc<SharedServices>>>,
    windows: RefCell<Vec<Rc<BrowserWindowController>>>,
    pending_external_urls: RefCell<Vec<String>>,
    has_launched: Cell<bool>,
}

impl AppState {
    fn active_controller(&self) -> Option<Rc<BrowserWindowController>> {
        let windows = self.windows.borrow();
        if windows.is_empty() {
            return None;
        }
        let app = NSApplication::sharedApplication(self.mtm);
        if let Some(key_win) = app.keyWindow() {
            let key_addr = (&*key_win as *const objc2_app_kit::NSWindow) as usize;
            if let Some(found) = windows.iter().find(|w| w.window_key() == key_addr) {
                return Some(found.clone());
            }
        }
        windows.last().cloned()
    }

    fn spawn_window(self: &Rc<Self>, restore_session: bool) -> Option<Rc<BrowserWindowController>> {
        let services = self.services.borrow().clone()?;
        let cascade_origin = self.active_controller().map(|ctrl| {
            let frame = ctrl.window_frame();
            NSPoint::new(
                frame.origin.x + WINDOW_CASCADE_DX,
                (frame.origin.y + WINDOW_CASCADE_DY).max(40.0),
            )
        });
        let controller =
            BrowserWindowController::new(self.mtm, services, restore_session, cascade_origin);
        controller.show();
        self.windows.borrow_mut().push(controller.clone());
        Some(controller)
    }

    fn remove_window(&self, window_key: usize) {
        self.windows
            .borrow_mut()
            .retain(|w| w.window_key() != window_key);
    }

    fn broadcast_theme(&self, theme: ThemePreference) {
        let windows = self.windows.borrow().clone();
        for ctrl in windows {
            ctrl.on_external_theme_changed(theme);
        }
    }

    fn broadcast_state(&self) {
        let windows = self.windows.borrow().clone();
        for ctrl in windows {
            ctrl.on_shared_state_changed();
        }
    }

    fn open_external_urls(self: &Rc<Self>, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        if !self.has_launched.get() {
            self.pending_external_urls.borrow_mut().extend(urls);
            return;
        }

        let target = self
            .active_controller()
            .or_else(|| self.spawn_window(false));
        if let Some(ctrl) = target {
            for url in urls {
                ctrl.open_external_url(&url);
            }
            ctrl.show();
            NSApplication::sharedApplication(self.mtm).activate();
        }
    }
}

pub struct AppDelegateIvars {
    state: Rc<AppState>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &NSNotification) {
            let mtm = MainThreadMarker::from(self);
            let app_state = &self.ivars().state;

            let config = app_state
                .initial_config
                .borrow_mut()
                .take()
                .unwrap_or_default();
            let restore_session = config.restore_session;
            let history = HistoryStore::load();

            let downloads = DownloadManager::new(mtm);
            let dl_weak = Rc::downgrade(app_state);
            downloads.set_on_change(move || {
                if let Some(st) = dl_weak.upgrade() {
                    st.broadcast_state();
                }
            });

            let custom_path = blocklist_path();
            let path_opt = custom_path.exists().then_some(custom_path.as_path());
            let bundle = compile_rules_json(path_opt);
            let rule_count = bundle.rule_count;
            let cache_id = bundle.identifier.clone();

            let close_weak: Weak<AppState> = Rc::downgrade(app_state);
            let new_win_weak: Weak<AppState> = Rc::downgrade(app_state);
            let theme_weak: Weak<AppState> = Rc::downgrade(app_state);
            let state_weak: Weak<AppState> = Rc::downgrade(app_state);

            let services = Rc::new(SharedServices {
                config: RefCell::new(config),
                history: RefCell::new(history),
                downloads,
                rule_list: RefCell::new(None),
                blocker_rule_count: Cell::new(rule_count),
                blocker_cache_id: RefCell::new(cache_id),
                on_window_closed: Rc::new(move |win_key| {
                    if let Some(st) = close_weak.upgrade() {
                        st.remove_window(win_key);
                    }
                }),
                on_request_new_window: Rc::new(move || {
                    if let Some(st) = new_win_weak.upgrade() {
                        let _ = st.spawn_window(false);
                    }
                }),
                on_broadcast_theme: Rc::new(move |theme| {
                    if let Some(st) = theme_weak.upgrade() {
                        st.broadcast_theme(theme);
                    }
                }),
                on_broadcast_state: Rc::new(move || {
                    if let Some(st) = state_weak.upgrade() {
                        st.broadcast_state();
                    }
                }),
            });
            *app_state.services.borrow_mut() = Some(services.clone());

            // Compile/load shared WebKit content rules once and broadcast to all open windows.
            let rules_weak = Rc::downgrade(app_state);
            load_or_compile_rules(mtm, bundle, move |result| {
                let Some(st) = rules_weak.upgrade() else {
                    return;
                };
                if let Ok(rule_list) = result {
                    if let Some(svc) = st.services.borrow().as_ref() {
                        *svc.rule_list.borrow_mut() = Some(rule_list.clone());
                    }
                    let windows = st.windows.borrow().clone();
                    for ctrl in windows {
                        ctrl.on_content_rules_ready(rule_list.clone());
                    }
                }
            });

            // Create initial browser window (restoring pre-suspended session if enabled).
            let first_window = app_state.spawn_window(restore_session);
            app_state.has_launched.set(true);

            // Open any URLs delivered via `application:openURLs:` prior to launch completion.
            let queued = std::mem::take(&mut *app_state.pending_external_urls.borrow_mut());
            if let Some(ctrl) = first_window {
                for url in queued {
                    ctrl.open_external_url(&url);
                }
            }

            let app = NSApplication::sharedApplication(mtm);
            app.activate();
        }

        #[unsafe(method(application:openURLs:))]
        fn application_open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            let mut safe_urls = Vec::new();
            for url in urls.iter() {
                if let Some(abs) = url.absoluteString() {
                    let s = abs.to_string();
                    if is_allowed_external_url(&s) {
                        safe_urls.push(s);
                    }
                }
            }
            self.ivars().state.open_external_urls(safe_urls);
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn application_should_terminate_after_last_window_closed(
            &self,
            _sender: &NSApplication,
        ) -> bool {
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: &NSNotification) {
            let app_state = &self.ivars().state;

            // Save active window's session cleanly before tearing down windows.
            if let Some(active) = app_state.active_controller() {
                active.persist_session();
            }

            if let Some(svc) = app_state.services.borrow().as_ref() {
                let _ = svc.history.borrow().save();
                svc.downloads.cancel_all();
            }

            let windows = std::mem::take(&mut *app_state.windows.borrow_mut());
            for ctrl in windows {
                ctrl.teardown();
            }
            *app_state.services.borrow_mut() = None;
        }
    }

    impl AppDelegate {
        #[unsafe(method(cmdNewWindow:))]
        fn cmd_new_window(&self, _sender: Option<&AnyObject>) {
            let _ = self.ivars().state.spawn_window(false);
        }

        #[unsafe(method(cmdCloseWindow:))]
        fn cmd_close_window(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::CloseWindow);
        }

        #[unsafe(method(cmdOpenHistory:))]
        fn cmd_open_history(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::OpenHistory);
        }

        #[unsafe(method(cmdFocusOmnibar:))]
        fn cmd_focus_omnibar(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::FocusOmnibar);
        }

        #[unsafe(method(cmdNewTab:))]
        fn cmd_new_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::NewTab);
        }

        #[unsafe(method(cmdNewPrivateTab:))]
        fn cmd_new_private_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::NewPrivateTab);
        }

        #[unsafe(method(cmdCloseTab:))]
        fn cmd_close_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::CloseTab);
        }

        #[unsafe(method(cmdReopenClosedTab:))]
        fn cmd_reopen_closed_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ReopenClosedTab);
        }

        #[unsafe(method(cmdNextTab:))]
        fn cmd_next_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::NextTab);
        }

        #[unsafe(method(cmdPrevTab:))]
        fn cmd_prev_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::PrevTab);
        }

        #[unsafe(method(cmdBack:))]
        fn cmd_back(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::Back);
        }

        #[unsafe(method(cmdForward:))]
        fn cmd_forward(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::Forward);
        }

        #[unsafe(method(cmdReload:))]
        fn cmd_reload(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::Reload);
        }

        #[unsafe(method(cmdReloadFromOrigin:))]
        fn cmd_reload_from_origin(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ReloadFromOrigin);
        }

        #[unsafe(method(cmdFindInPage:))]
        fn cmd_find_in_page(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::FindInPage);
        }

        #[unsafe(method(cmdQuickSwitcher:))]
        fn cmd_quick_switcher(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::QuickSwitcher);
        }

        #[unsafe(method(cmdZoomIn:))]
        fn cmd_zoom_in(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ZoomIn);
        }

        #[unsafe(method(cmdZoomOut:))]
        fn cmd_zoom_out(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ZoomOut);
        }

        #[unsafe(method(cmdZoomReset:))]
        fn cmd_zoom_reset(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ZoomReset);
        }

        #[unsafe(method(cmdSuspendInactiveTabs:))]
        fn cmd_suspend_inactive_tabs(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SuspendInactiveTabs);
        }

        #[unsafe(method(cmdToggleShield:))]
        fn cmd_toggle_shield(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleShield);
        }

        #[unsafe(method(cmdToggleChrome:))]
        fn cmd_toggle_chrome(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleChrome);
        }

        #[unsafe(method(cmdToggleDevTools:))]
        fn cmd_toggle_dev_tools(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleDevTools);
        }

        #[unsafe(method(cmdToggleTheme:))]
        fn cmd_toggle_theme(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleTheme);
        }

        #[unsafe(method(cmdOpenSystemLedger:))]
        fn cmd_open_system_ledger(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::OpenSystemLedger);
        }

        #[unsafe(method(cmdToggleBookmark:))]
        fn cmd_toggle_bookmark(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleBookmark);
        }

        #[unsafe(method(cmdCopyCurrentUrl:))]
        fn cmd_copy_current_url(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::CopyCurrentUrl);
        }

        #[unsafe(method(cmdTogglePinTab:))]
        fn cmd_toggle_pin_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::TogglePinTab);
        }

        #[unsafe(method(cmdGoHome:))]
        fn cmd_go_home(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::GoHome);
        }

        #[unsafe(method(cmdCheckForUpdates:))]
        fn cmd_check_for_updates(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::CheckForUpdates);
        }

        #[unsafe(method(cmdOpenSettings:))]
        fn cmd_open_settings(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::OpenSettings);
        }

        #[unsafe(method(cmdToggleReaderMode:))]
        fn cmd_toggle_reader_mode(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleReaderMode);
        }

        #[unsafe(method(cmdToggleLinkHints:))]
        fn cmd_toggle_link_hints(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleLinkHints);
        }

        #[unsafe(method(cmdToggleSplitView:))]
        fn cmd_toggle_split_view(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleSplitView);
        }

        #[unsafe(method(cmdSwitchSplitPane:))]
        fn cmd_switch_split_pane(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchSplitPane);
        }

        #[unsafe(method(cmdToggleMuteTab:))]
        fn cmd_toggle_mute_tab(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::ToggleMuteTab);
        }

        #[unsafe(method(cmdSwitchTab1:))]
        fn cmd_switch_tab_1(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(0));
        }

        #[unsafe(method(cmdSwitchTab2:))]
        fn cmd_switch_tab_2(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(1));
        }

        #[unsafe(method(cmdSwitchTab3:))]
        fn cmd_switch_tab_3(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(2));
        }

        #[unsafe(method(cmdSwitchTab4:))]
        fn cmd_switch_tab_4(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(3));
        }

        #[unsafe(method(cmdSwitchTab5:))]
        fn cmd_switch_tab_5(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(4));
        }

        #[unsafe(method(cmdSwitchTab6:))]
        fn cmd_switch_tab_6(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(5));
        }

        #[unsafe(method(cmdSwitchTab7:))]
        fn cmd_switch_tab_7(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(6));
        }

        #[unsafe(method(cmdSwitchTab8:))]
        fn cmd_switch_tab_8(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(7));
        }

        #[unsafe(method(cmdSwitchTab9:))]
        fn cmd_switch_tab_9(&self, _sender: Option<&AnyObject>) {
            self.dispatch(Command::SwitchToTab(8));
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, config: BrowserConfig) -> Retained<Self> {
        let state = Rc::new(AppState {
            mtm,
            initial_config: RefCell::new(Some(config)),
            services: RefCell::new(None),
            windows: RefCell::new(Vec::new()),
            pending_external_urls: RefCell::new(Vec::new()),
            has_launched: Cell::new(false),
        });
        let this = mtm
            .alloc::<Self>()
            .set_ivars(AppDelegateIvars { state });
        unsafe { objc2::msg_send![super(this), init] }
    }

    fn dispatch(&self, cmd: Command) {
        if let Some(ctrl) = self.ivars().state.active_controller() {
            ctrl.handle_command(cmd);
        }
    }
}

fn is_allowed_external_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("file://")
        || lower.starts_with("drieice://")
}

/// Initializes `NSApplication`, installs the programmatic menu bar, and runs the Cocoa event loop.
pub fn run(config: BrowserConfig) {
    let mtm = MainThreadMarker::new().expect("DrieIce must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    if let Some(icon) = load_app_icon() {
        unsafe {
            app.setApplicationIconImage(Some(&icon));
        }
    }

    let delegate = AppDelegate::new(mtm, config);
    let menu_bar = build_menu_bar(mtm, &delegate);
    app.setMainMenu(Some(&menu_bar));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    app.run();
}

fn load_app_icon() -> Option<Retained<NSImage>> {
    let mut candidates: Vec<PathBuf> = Vec::with_capacity(3);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(macos_dir) = exe.parent() {
            candidates.push(macos_dir.join("../Resources/AppIcon.icns"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets/AppIcon.icns"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/AppIcon.icns"));

    for path in candidates {
        if path.is_file() {
            let path_str = path.to_string_lossy();
            let ns_path = NSString::from_str(&path_str);
            if let Some(img) = NSImage::initWithContentsOfFile(NSImage::alloc(), &ns_path) {
                return Some(img);
            }
        }
    }
    None
}

fn build_menu_bar(mtm: MainThreadMarker, delegate: &AppDelegate) -> Retained<NSMenu> {
    let main_menu = NSMenu::new(mtm);
    let target: &AnyObject = delegate;

    let cmd = NSEventModifierFlags::Command;
    let cmd_shift = NSEventModifierFlags::Command | NSEventModifierFlags::Shift;
    let cmd_opt = NSEventModifierFlags::Command | NSEventModifierFlags::Option;

    // 1. DrieIce (Application menu)
    let app_menu = new_submenu(mtm, "DrieIce");
    add_responder_item(
        mtm,
        &app_menu,
        "About DrieIce",
        sel!(orderFrontStandardAboutPanel:),
        "",
        NSEventModifierFlags::empty(),
    );
    add_action_item(
        mtm,
        &app_menu,
        "Check for Updates…",
        sel!(cmdCheckForUpdates:),
        "",
        NSEventModifierFlags::empty(),
        target,
    );
    add_action_item(
        mtm,
        &app_menu,
        "Settings…",
        sel!(cmdOpenSettings:),
        ",",
        cmd,
        target,
    );
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_responder_item(mtm, &app_menu, "Hide DrieIce", sel!(hide:), "h", cmd);
    add_responder_item(
        mtm,
        &app_menu,
        "Hide Others",
        sel!(hideOtherApplications:),
        "h",
        cmd_opt,
    );
    add_responder_item(
        mtm,
        &app_menu,
        "Show All",
        sel!(unhideAllApplications:),
        "",
        NSEventModifierFlags::empty(),
    );
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_responder_item(mtm, &app_menu, "Quit DrieIce", sel!(terminate:), "q", cmd);
    attach_submenu(mtm, &main_menu, "DrieIce", &app_menu);

    // 2. File menu
    let file_menu = new_submenu(mtm, "File");
    add_action_item(mtm, &file_menu, "New Window", sel!(cmdNewWindow:), "n", cmd, target);
    add_action_item(mtm, &file_menu, "New Tab", sel!(cmdNewTab:), "t", cmd, target);
    add_action_item(
        mtm,
        &file_menu,
        "New Private Tab",
        sel!(cmdNewPrivateTab:),
        "n",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &file_menu,
        "Focus Address Bar",
        sel!(cmdFocusOmnibar:),
        "l",
        cmd,
        target,
    );
    add_action_item(
        mtm,
        &file_menu,
        "Quick Switcher",
        sel!(cmdQuickSwitcher:),
        "k",
        cmd,
        target,
    );
    add_action_item(
        mtm,
        &file_menu,
        "Bookmark Page",
        sel!(cmdToggleBookmark:),
        "d",
        cmd,
        target,
    );
    file_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(mtm, &file_menu, "Close Tab", sel!(cmdCloseTab:), "w", cmd, target);
    add_action_item(
        mtm,
        &file_menu,
        "Close Window",
        sel!(cmdCloseWindow:),
        "w",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &file_menu,
        "Reopen Closed Tab",
        sel!(cmdReopenClosedTab:),
        "t",
        cmd_shift,
        target,
    );
    attach_submenu(mtm, &main_menu, "File", &file_menu);

    // 3. Edit menu (responder chain for native copy/paste/undo/select-all in WebView & NSTextField)
    let edit_menu = new_submenu(mtm, "Edit");
    add_responder_item(mtm, &edit_menu, "Undo", sel!(undo:), "z", cmd);
    add_responder_item(mtm, &edit_menu, "Redo", sel!(redo:), "z", cmd_shift);
    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_responder_item(mtm, &edit_menu, "Cut", sel!(cut:), "x", cmd);
    add_responder_item(mtm, &edit_menu, "Copy", sel!(copy:), "c", cmd);
    add_responder_item(mtm, &edit_menu, "Paste", sel!(paste:), "v", cmd);
    add_responder_item(mtm, &edit_menu, "Select All", sel!(selectAll:), "a", cmd);
    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &edit_menu,
        "Copy Current URL",
        sel!(cmdCopyCurrentUrl:),
        "c",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &edit_menu,
        "Find in Page…",
        sel!(cmdFindInPage:),
        "f",
        cmd,
        target,
    );
    attach_submenu(mtm, &main_menu, "Edit", &edit_menu);

    // 4. View menu
    let view_menu = new_submenu(mtm, "View");
    add_action_item(mtm, &view_menu, "Reload Page", sel!(cmdReload:), "r", cmd, target);
    add_action_item(
        mtm,
        &view_menu,
        "Hard Reload",
        sel!(cmdReloadFromOrigin:),
        "r",
        cmd_shift,
        target,
    );
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(mtm, &view_menu, "Zoom In", sel!(cmdZoomIn:), "=", cmd, target);
    add_action_item(mtm, &view_menu, "Zoom Out", sel!(cmdZoomOut:), "-", cmd, target);
    add_action_item(mtm, &view_menu, "Actual Size", sel!(cmdZoomReset:), "0", cmd, target);
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &view_menu,
        "Toggle Theme",
        sel!(cmdToggleTheme:),
        "d",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &view_menu,
        "System Ledger",
        sel!(cmdOpenSystemLedger:),
        "y",
        cmd_shift,
        target,
    );
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &view_menu,
        "Toggle Shield",
        sel!(cmdToggleShield:),
        "s",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &view_menu,
        "Toggle Zen Mode",
        sel!(cmdToggleChrome:),
        "b",
        cmd_shift,
        target,
    );
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &view_menu,
        "Editorial Reader Mode",
        sel!(cmdToggleReaderMode:),
        "r",
        cmd_opt,
        target,
    );
    add_action_item(
        mtm,
        &view_menu,
        "Keyboard Link Hints",
        sel!(cmdToggleLinkHints:),
        "f",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &view_menu,
        "Toggle Split View",
        sel!(cmdToggleSplitView:),
        "\\",
        cmd,
        target,
    );
    add_action_item(
        mtm,
        &view_menu,
        "Switch Split Pane",
        sel!(cmdSwitchSplitPane:),
        "\\",
        cmd_opt,
        target,
    );
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &view_menu,
        "Toggle Web Inspector",
        sel!(cmdToggleDevTools:),
        "i",
        cmd_opt,
        target,
    );
    view_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_responder_item(
        mtm,
        &view_menu,
        "Toggle Full Screen",
        sel!(toggleFullScreen:),
        "f",
        NSEventModifierFlags::Command | NSEventModifierFlags::Control,
    );
    attach_submenu(mtm, &main_menu, "View", &view_menu);

    // 5. History menu
    let history_menu = new_submenu(mtm, "History");
    add_action_item(mtm, &history_menu, "Back", sel!(cmdBack:), "[", cmd, target);
    add_action_item(mtm, &history_menu, "Forward", sel!(cmdForward:), "]", cmd, target);
    history_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &history_menu,
        "Home Folio",
        sel!(cmdGoHome:),
        "h",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &history_menu,
        "History & Downloads",
        sel!(cmdOpenHistory:),
        "y",
        cmd,
        target,
    );
    attach_submenu(mtm, &main_menu, "History", &history_menu);

    // 6. Tabs menu
    let tabs_menu = new_submenu(mtm, "Tabs");
    add_action_item(
        mtm,
        &tabs_menu,
        "Next Tab",
        sel!(cmdNextTab:),
        NS_RIGHT_ARROW_FUNCTION_KEY,
        cmd_opt,
        target,
    );
    add_action_item(
        mtm,
        &tabs_menu,
        "Previous Tab",
        sel!(cmdPrevTab:),
        NS_LEFT_ARROW_FUNCTION_KEY,
        cmd_opt,
        target,
    );
    tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action_item(
        mtm,
        &tabs_menu,
        "Pin / Unpin Tab",
        sel!(cmdTogglePinTab:),
        "p",
        cmd_shift,
        target,
    );
    add_action_item(
        mtm,
        &tabs_menu,
        "Mute / Unmute Tab",
        sel!(cmdToggleMuteTab:),
        "m",
        cmd,
        target,
    );
    add_action_item(
        mtm,
        &tabs_menu,
        "Suspend Inactive Tabs",
        sel!(cmdSuspendInactiveTabs:),
        "s",
        cmd_opt,
        target,
    );
    tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));

    let tab_items = [
        ("Tab 1", sel!(cmdSwitchTab1:), "1"),
        ("Tab 2", sel!(cmdSwitchTab2:), "2"),
        ("Tab 3", sel!(cmdSwitchTab3:), "3"),
        ("Tab 4", sel!(cmdSwitchTab4:), "4"),
        ("Tab 5", sel!(cmdSwitchTab5:), "5"),
        ("Tab 6", sel!(cmdSwitchTab6:), "6"),
        ("Tab 7", sel!(cmdSwitchTab7:), "7"),
        ("Tab 8", sel!(cmdSwitchTab8:), "8"),
        ("Last Tab", sel!(cmdSwitchTab9:), "9"),
    ];
    for (title, action, key) in tab_items {
        add_action_item(mtm, &tabs_menu, title, action, key, cmd, target);
    }
    attach_submenu(mtm, &main_menu, "Tabs", &tabs_menu);

    main_menu
}

fn new_submenu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
    let title_ns = NSString::from_str(title);
    NSMenu::initWithTitle(mtm.alloc(), &title_ns)
}

fn attach_submenu(mtm: MainThreadMarker, parent: &NSMenu, title: &str, submenu: &NSMenu) {
    let item = NSMenuItem::new(mtm);
    item.setTitle(&NSString::from_str(title));
    item.setSubmenu(Some(submenu));
    parent.addItem(&item);
}

fn add_action_item(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    title: &str,
    action: objc2::runtime::Sel,
    key_equiv: &str,
    modifiers: NSEventModifierFlags,
    target: &AnyObject,
) {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key_equiv),
        )
    };
    item.setKeyEquivalentModifierMask(modifiers);
    unsafe {
        item.setTarget(Some(target));
    }
    menu.addItem(&item);
}

fn add_responder_item(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    title: &str,
    action: objc2::runtime::Sel,
    key_equiv: &str,
    modifiers: NSEventModifierFlags,
) {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key_equiv),
        )
    };
    if !key_equiv.is_empty() {
        item.setKeyEquivalentModifierMask(modifiers);
    }
    menu.addItem(&item);
}
