pub mod app;
pub mod blocker_bridge;
pub mod downloads;
pub mod memory;
pub mod scheme_handler;
pub mod split_divider;
pub mod theme;
pub mod updater_bridge;
pub mod webview;
pub mod window;

use crate::core::config::BrowserConfig;

/// Launches the native macOS AppKit browser shell.
pub fn run(config: BrowserConfig) {
    app::run(config);
}
