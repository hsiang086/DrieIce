use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEventModifierFlags,
    NSImage, NSMenu, NSMenuItem,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSString};

use crate::core::config::BrowserConfig;
use crate::core::keymap::Command;
use crate::platform::macos::window::BrowserWindowController;

/// AppKit right/left arrow function key characters for menu key equivalents.
const NS_LEFT_ARROW_FUNCTION_KEY: &str = "\u{F702}";
const NS_RIGHT_ARROW_FUNCTION_KEY: &str = "\u{F703}";

pub struct AppDelegateIvars {
    config: RefCell<Option<BrowserConfig>>,
    controller: RefCell<Option<Rc<BrowserWindowController>>>,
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
            let config = self
                .ivars()
                .config
                .borrow_mut()
                .take()
                .unwrap_or_default();

            let controller = BrowserWindowController::new(mtm, config);
            controller.show();
            *self.ivars().controller.borrow_mut() = Some(controller);

            let app = NSApplication::sharedApplication(mtm);
            app.activate();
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
            if let Some(controller) = self.ivars().controller.borrow_mut().take() {
                controller.teardown();
            }
        }
    }

    impl AppDelegate {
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
        let this = mtm.alloc::<Self>().set_ivars(AppDelegateIvars {
            config: RefCell::new(Some(config)),
            controller: RefCell::new(None),
        });
        unsafe { objc2::msg_send![super(this), init] }
    }

    fn dispatch(&self, cmd: Command) {
        let controller = self.ivars().controller.borrow().clone();
        if let Some(ctrl) = controller {
            ctrl.handle_command(cmd);
        }
    }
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
