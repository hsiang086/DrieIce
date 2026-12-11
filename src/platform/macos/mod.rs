pub mod app;
pub mod blocker_bridge;
pub mod memory;
pub mod scheme_handler;
pub mod theme;
pub mod webview;
pub mod window;

use crate::core::config::BrowserConfig;

/// Launches the native macOS AppKit browser shell.
pub fn run(config: BrowserConfig) {
    app::run(config);
}
