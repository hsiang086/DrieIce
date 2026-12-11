/// High-level keyboard commands dispatched from AppKit menus and shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    FocusOmnibar,
    NewTab,
    NewPrivateTab,
    CloseTab,
    ReopenClosedTab,
    /// Zero-based tab index (`Cmd+1` -> `0`, ..., `Cmd+8` -> `7`, `Cmd+9` -> last tab).
    SwitchToTab(usize),
    NextTab,
    PrevTab,
    Back,
    Forward,
    Reload,
    ReloadFromOrigin,
    FindInPage,
    QuickSwitcher,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    SuspendInactiveTabs,
    ToggleShield,
    ToggleChrome,
    ToggleDevTools,
    ToggleTheme,
    OpenSystemLedger,
    ToggleBookmark,
    CopyCurrentUrl,
    TogglePinTab,
    GoHome,
    NewWindow,
    CloseWindow,
    OpenHistory,
    CheckForUpdates,
    InstallUpdate,
    ToggleReaderMode,
    ToggleLinkHints,
    ToggleSplitView,
    SwitchSplitPane,
    ToggleMuteTab,
    OpenSettings,
    Escape,
}

/// Commands surfaced as quick actions in the `Cmd+K` Quick Switcher palette.
pub const PALETTE_COMMANDS: &[Command] = &[
    Command::ToggleReaderMode,
    Command::ToggleLinkHints,
    Command::ToggleSplitView,
    Command::SwitchSplitPane,
    Command::ToggleMuteTab,
    Command::OpenSettings,
    Command::SuspendInactiveTabs,
    Command::ToggleShield,
    Command::ToggleTheme,
    Command::OpenSystemLedger,
    Command::OpenHistory,
    Command::NewWindow,
    Command::ToggleBookmark,
    Command::CopyCurrentUrl,
    Command::TogglePinTab,
    Command::GoHome,
    Command::ToggleChrome,
    Command::NewPrivateTab,
    Command::ToggleDevTools,
    Command::ReopenClosedTab,
    Command::FindInPage,
    Command::ReloadFromOrigin,
    Command::CheckForUpdates,
];

impl Command {
    /// Human-readable action label for menus and the Quick Switcher.
    pub const fn label(self) -> &'static str {
        match self {
            Self::FocusOmnibar => "Focus Address Bar",
            Self::NewTab => "New Tab",
            Self::NewPrivateTab => "New Private Tab",
            Self::CloseTab => "Close Tab",
            Self::ReopenClosedTab => "Reopen Closed Tab",
            Self::SwitchToTab(_) => "Switch to Tab",
            Self::NextTab => "Next Tab",
            Self::PrevTab => "Previous Tab",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::Reload => "Reload",
            Self::ReloadFromOrigin => "Hard Reload",
            Self::FindInPage => "Find in Page",
            Self::QuickSwitcher => "Quick Switcher",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ZoomReset => "Actual Size",
            Self::SuspendInactiveTabs => "Suspend Inactive Tabs",
            Self::ToggleShield => "Toggle Shield",
            Self::ToggleChrome => "Toggle Zen Mode",
            Self::ToggleDevTools => "Toggle Web Inspector",
            Self::ToggleTheme => "Toggle Parchment / Obsidian Theme",
            Self::OpenSystemLedger => "Open System Ledger",
            Self::ToggleBookmark => "Bookmark / Unbookmark Page",
            Self::CopyCurrentUrl => "Copy Current URL",
            Self::TogglePinTab => "Pin / Unpin Active Tab",
            Self::GoHome => "Open Home Folio",
            Self::NewWindow => "New Window",
            Self::CloseWindow => "Close Window",
            Self::OpenHistory => "History & Downloads",
            Self::CheckForUpdates => "Check for Updates",
            Self::InstallUpdate => "Upgrade DrieIce & Relaunch",
            Self::ToggleReaderMode => "Toggle Editorial Reader Mode",
            Self::ToggleLinkHints => "Keyboard Link Hints",
            Self::ToggleSplitView => "Toggle Dual-Folio Split View",
            Self::SwitchSplitPane => "Switch Split View Pane",
            Self::ToggleMuteTab => "Mute / Unmute Active Tab",
            Self::OpenSettings => "Settings",
            Self::Escape => "Dismiss",
        }
    }

    /// Display shortcut hint for the Quick Switcher UI.
    pub const fn shortcut_hint(self) -> &'static str {
        match self {
            Self::FocusOmnibar => "⌘L",
            Self::NewTab => "⌘T",
            Self::NewPrivateTab => "⇧⌘N",
            Self::CloseTab => "⌘W",
            Self::ReopenClosedTab => "⇧⌘T",
            Self::SwitchToTab(_) => "⌘1–9",
            Self::NextTab => "⌃⇥",
            Self::PrevTab => "⇧⌃⇥",
            Self::Back => "⌘[",
            Self::Forward => "⌘]",
            Self::Reload => "⌘R",
            Self::ReloadFromOrigin => "⇧⌘R",
            Self::FindInPage => "⌘F",
            Self::QuickSwitcher => "⌘K",
            Self::ZoomIn => "⌘+",
            Self::ZoomOut => "⌘-",
            Self::ZoomReset => "⌘0",
            Self::SuspendInactiveTabs => "⌥⌘S",
            Self::ToggleShield => "⇧⌘S",
            Self::ToggleChrome => "⇧⌘B",
            Self::ToggleDevTools => "⌥⌘I",
            Self::ToggleTheme => "⇧⌘D",
            Self::OpenSystemLedger => "⇧⌘Y",
            Self::ToggleBookmark => "⌘D",
            Self::CopyCurrentUrl => "⇧⌘C",
            Self::TogglePinTab => "⇧⌘P",
            Self::GoHome => "⇧⌘H",
            Self::NewWindow => "⌘N",
            Self::CloseWindow => "⇧⌘W",
            Self::OpenHistory => "⌘Y",
            Self::CheckForUpdates => "",
            Self::InstallUpdate => "",
            Self::ToggleReaderMode => "⌥⌘R",
            Self::ToggleLinkHints => "⇧⌘F",
            Self::ToggleSplitView => "⌘\\",
            Self::SwitchSplitPane => "⌥⌘\\",
            Self::ToggleMuteTab => "⌘M",
            Self::OpenSettings => "⌘,",
            Self::Escape => "⎋",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_commands_have_labels_and_shortcuts() {
        assert!(!PALETTE_COMMANDS.is_empty());
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleTheme));
        assert!(PALETTE_COMMANDS.contains(&Command::OpenSystemLedger));
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleBookmark));
        assert!(PALETTE_COMMANDS.contains(&Command::CopyCurrentUrl));
        assert!(PALETTE_COMMANDS.contains(&Command::TogglePinTab));
        assert!(PALETTE_COMMANDS.contains(&Command::GoHome));
        assert!(PALETTE_COMMANDS.contains(&Command::NewWindow));
        assert!(PALETTE_COMMANDS.contains(&Command::OpenHistory));
        assert!(PALETTE_COMMANDS.contains(&Command::CheckForUpdates));
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleReaderMode));
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleLinkHints));
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleSplitView));
        assert!(PALETTE_COMMANDS.contains(&Command::SwitchSplitPane));
        assert!(PALETTE_COMMANDS.contains(&Command::ToggleMuteTab));
        assert!(PALETTE_COMMANDS.contains(&Command::OpenSettings));
        assert_eq!(Command::ToggleTheme.label(), "Toggle Parchment / Obsidian Theme");
        assert_eq!(Command::ToggleTheme.shortcut_hint(), "⇧⌘D");
        assert_eq!(Command::OpenSystemLedger.label(), "Open System Ledger");
        assert_eq!(Command::OpenSystemLedger.shortcut_hint(), "⇧⌘Y");
        assert_eq!(Command::ToggleBookmark.label(), "Bookmark / Unbookmark Page");
        assert_eq!(Command::ToggleBookmark.shortcut_hint(), "⌘D");
        assert_eq!(Command::CopyCurrentUrl.label(), "Copy Current URL");
        assert_eq!(Command::CopyCurrentUrl.shortcut_hint(), "⇧⌘C");
        assert_eq!(Command::TogglePinTab.label(), "Pin / Unpin Active Tab");
        assert_eq!(Command::TogglePinTab.shortcut_hint(), "⇧⌘P");
        assert_eq!(Command::GoHome.label(), "Open Home Folio");
        assert_eq!(Command::GoHome.shortcut_hint(), "⇧⌘H");
        assert_eq!(Command::NewWindow.label(), "New Window");
        assert_eq!(Command::NewWindow.shortcut_hint(), "⌘N");
        assert_eq!(Command::CloseWindow.label(), "Close Window");
        assert_eq!(Command::CloseWindow.shortcut_hint(), "⇧⌘W");
        assert_eq!(Command::OpenHistory.label(), "History & Downloads");
        assert_eq!(Command::OpenHistory.shortcut_hint(), "⌘Y");
        assert_eq!(Command::CheckForUpdates.label(), "Check for Updates");
        assert_eq!(Command::CheckForUpdates.shortcut_hint(), "");
        assert_eq!(Command::InstallUpdate.label(), "Upgrade DrieIce & Relaunch");
        assert_eq!(Command::InstallUpdate.shortcut_hint(), "");
        assert_eq!(Command::ToggleReaderMode.label(), "Toggle Editorial Reader Mode");
        assert_eq!(Command::ToggleReaderMode.shortcut_hint(), "⌥⌘R");
        assert_eq!(Command::ToggleLinkHints.label(), "Keyboard Link Hints");
        assert_eq!(Command::ToggleLinkHints.shortcut_hint(), "⇧⌘F");
        assert_eq!(Command::ToggleSplitView.label(), "Toggle Dual-Folio Split View");
        assert_eq!(Command::ToggleSplitView.shortcut_hint(), "⌘\\");
        assert_eq!(Command::SwitchSplitPane.label(), "Switch Split View Pane");
        assert_eq!(Command::SwitchSplitPane.shortcut_hint(), "⌥⌘\\");
        assert_eq!(Command::ToggleMuteTab.label(), "Mute / Unmute Active Tab");
        assert_eq!(Command::ToggleMuteTab.shortcut_hint(), "⌘M");
        assert_eq!(Command::OpenSettings.label(), "Settings");
        assert_eq!(Command::OpenSettings.shortcut_hint(), "⌘,");
        for &cmd in PALETTE_COMMANDS {
            assert!(!cmd.label().is_empty());
            if cmd != Command::CheckForUpdates {
                assert!(!cmd.shortcut_hint().is_empty());
            }
        }
        assert_eq!(Command::SwitchToTab(0), Command::SwitchToTab(0));
        assert_ne!(Command::SwitchToTab(0), Command::SwitchToTab(1));
    }
}
