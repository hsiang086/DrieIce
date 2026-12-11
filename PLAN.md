# PLAN.md — DrieIce

## Goal
Build DrieIce, an ultra-minimal, keyboard-first native macOS web browser in Rust backed by AppKit and WebKit (`WKWebView`), featuring lossless tab suspension, compiled WebKit content blocking, ephemeral private tabs, Zen Mode, inline Find-in-Page, and a Quick Tab/Command Switcher.

## Stack & Commands
- **Language / Toolchain:** Rust (`rustc 1.98.1`, macOS 15.8.1 x86_64)
- **Crates:** `objc2 0.6`, `objc2-foundation 0.3.2`, `objc2-app-kit 0.3.2`, `objc2-web-kit 0.3.2`, `objc2-core-foundation 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`
- **Core unit tests:** `cargo test --lib`
- **Full test suite:** `cargo test`
- **Lint:** `cargo clippy --all-targets -- -D warnings`
- **Debug check / run:** `cargo check` / `cargo run`
- **Release build & `.app` bundle:** `cargo build --release` and `./scripts/bundle_macos.sh`

## Architecture & Contracts
- `src/lib.rs` — Exposes pure-Rust `pub mod core;` (zero AppKit/WebKit coupling).
- `src/main.rs` — Loads `BrowserConfig`, re-exports `pub use drieice::core;`, declares `pub mod platform;`, calls `platform::macos::run(config)`.
- `src/core/` — Pure-Rust browser logic:
  - `config.rs`: `BrowserConfig` load/save at `~/.config/drieice/config.json`.
  - `omnibar.rs`: `resolve_input(input, search_template)` and `display_url(url)`.
  - `tabs.rs`: `TabId`, `TabLifecycle`, `TabRecord`, `TabManager` (LRU + idle suspension, pinned exemption, closed-tab stack).
  - `blocker.rs`: `CompiledRuleBundle`, `compile_rules_json(custom_blocklist_path)` with starter third-party rules + custom `blocklist.txt` parser + FNV-1a-64 hash identifier.
  - `keymap.rs`: `Command` enum for all browser keyboard commands.
- `src/platform/macos/` — Native AppKit & WebKit shell:
  - `mod.rs`, `app.rs`, `window.rs`: `NSApplication`, menus, unified titlebar window, chrome/Zen mode, tab strip, inline Find bar, Quick Switcher.
  - `webview.rs`, `blocker_bridge.rs`, `memory.rs`: `WKWebView` host with safe KVO teardown, `interactionState` snapshot/restore, `WKContentRuleListStore` caching, 15s sweeper timer.
- `assets/Info.plist` & `scripts/bundle_macos.sh` — `.app` packaging.

## Phased Roadmap
- [x] Phase 1: Bootstrap project metadata, `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs`
- [x] Phase 2: Implement & unit-test pure-Rust `src/core/` (`config`, `omnibar`, `tabs`, `blocker`, `keymap`)
- [x] Phase 3: Implement WebKit host, content-blocker bridge, and memory sweeper (`src/platform/macos/{webview,blocker_bridge,memory}.rs`)
- [x] Phase 4: Implement AppKit application shell, menus, window chrome, tab strip, Find bar, Quick Switcher, and `.app` bundler
- [x] Phase 5: Full audit, clippy, release build, `.app` bundle verification, and macOS smoke check
