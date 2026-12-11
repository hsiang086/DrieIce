# PLAN.md — DrieIce

## Goal
Build DrieIce, an ultra-minimal, keyboard-first native macOS web browser in Rust (AppKit + `WKWebView`) styled in a Cyber-Classical Editorial aesthetic (Parchment/Obsidian dual palette, 0px Swiss hairline grid, full-coverage local OFL typography, CC0 museum engravings, macOS HIG squircle Michelangelo App Icon), with lossless tab suspension, compiled WebKit content blocking, `@engine` search bangs, ephemeral private tabs, Zen Mode, inline Find-in-Page, Quick Switcher, and offline same-origin `drieice://` folios.

## Stack & Commands
- **Language / Toolchain:** Rust (`rustc 1.98.1`, macOS 15.8.1 x86_64)
- **Crates:** `objc2 0.6`, `objc2-foundation 0.3.2`, `objc2-app-kit 0.3.2`, `objc2-web-kit 0.3.2`, `objc2-core-foundation 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`
- **Core unit tests:** `cargo test --lib`
- **Full test suite:** `cargo test`
- **Lint:** `cargo clippy --all-targets -- -D warnings`
- **Debug check / run:** `cargo check` / `cargo run`
- **Icon / Release build & `.app` bundle:** `./scripts/build_icon.sh`, `cargo build --release`, `./scripts/bundle_macos.sh`

## Architecture & Contracts
- `src/lib.rs` — Exposes pure-Rust `pub mod core;` (zero AppKit/WebKit coupling).
- `src/main.rs` — Loads `BrowserConfig`, re-exports `pub use drieice::core;`, declares `pub mod platform;`, calls `platform::macos::run(config)`.
- `src/core/` — Pure-Rust browser logic:
  - `config.rs`: `BrowserConfig` (`ThemePreference`, `Bookmark` + `toggle_bookmark`, `SearchEngine` + 16 `default_search_engines()`, `sanitized()`, `DEFAULT_HOMEPAGE = "drieice://newtab"`).
  - `omnibar.rs`: `match_search_engine` (`char::is_whitespace`), `resolve_input_with_engines`, `resolve_input`, and `display_url`.
  - `tabs.rs`: `TabId`, `TabLifecycle`, `TabRecord`, `TabManager` (LRU + idle suspension, pinned exemption, closed-tab stack).
  - `blocker.rs`: `CompiledRuleBundle`, `compile_rules_json` (52 third-party rules + BOM/hosts/uBlock/port `blocklist.txt` parser + 50k cap + FNV-1a-64 ID).
  - `keymap.rs`: `Command` enum & `PALETTE_COMMANDS`.
- `src/platform/macos/` — Native AppKit & WebKit shell:
  - `theme.rs`: `EditorialPalette` (Parchment/Obsidian sRGB colors, Didone/mono/sans fonts, `tracked_label`).
  - `scheme_handler.rs`: `DrieIceSchemeHandler` (`WKURLSchemeHandler`) with same-origin routing (`newtab`/`system`/`app`/`error`) and canonical path-traversal guards.
  - `webview.rs`, `blocker_bridge.rs`, `memory.rs`: `WKWebView` host with HTML5 fullscreen KVO + `exit_fullscreen_then` guard, native `NSAlert` JS dialogs, origin-locked `WKScriptMessageHandler`, themed retryable error folio, safe KVO/bridge teardown, `interactionState` snapshot/restore, `WKContentRuleListStore` caching + stale-file pruning, 15s sweeper timer, `mach_task_basic_info` RSS.
  - `mod.rs`, `app.rs`, `window.rs`: `NSApplication` + `AppIcon.icns`, menus (`⌃⌘F` fullscreen, power shortcuts), 0px Swiss hairline chrome, active-anchored sliding tab strip, Find bar, Quick Switcher, fullscreen transition guards.
- `public/`, `assets/`, `scripts/` — Full-coverage local OFL WOFF2 fonts, 4 Met CC0 engravings + `manifest.json`, responsive `editorial.css`, `newtab.html`, `system.html`, `AppIcon-1024.png`/`AppIcon.icns` (HIG squircle), `Info.plist`, `fetch_art.py`, `build_icon.sh`, `bundle_macos.sh`.

## Phased Roadmap
- [x] Phase 1: Bootstrap project metadata, `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs`
- [x] Phase 2: Implement & unit-test pure-Rust `src/core/` (`config`, `omnibar`, `tabs`, `blocker`, `keymap`)
- [x] Phase 3: Implement WebKit host, content-blocker bridge, and memory sweeper (`src/platform/macos/{webview,blocker_bridge,memory}.rs`)
- [x] Phase 4: Implement AppKit application shell, menus, window chrome, tab strip, Find bar, Quick Switcher, and `.app` bundler
- [x] Phase 5: MVP audit, clippy, release build, `.app` bundle verification, and macOS smoke check
- [x] Phase 6: Git repo (`main`), Cyber-Classical Editorial UI/UX redesign (`theme.rs`, `DrieIceSchemeHandler`, origin-locked bridge, CC0 Met art & local OFL fonts, `newtab.html`/`system.html`)
- [x] Phase 7: Michelangelo App Icon pipeline (HIG squircle `AppIcon.icns`), same-origin `drieice://` & full-coverage WOFF2 font/hotkeys fixes, 16 `@engine` search bangs & power commands (`⌘D`/`⇧⌘C`/`⇧⌘P`/`⇧⌘H`), `/Applications/DrieIce.app` install
- [x] Phase 8: HTML5 fullscreen `Cmd+T` black-screen fix (`exit_fullscreen_then` + native window fullscreen layout), `NSAlert` JS dialogs, retryable themed error folio, tab-strip overflow windowing, and cross-stack deep bug hunt hardening
