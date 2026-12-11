# PLAN.md — DrieIce

## Goal
Build DrieIce, an ultra-minimal, keyboard-first native macOS web browser in Rust (AppKit + `WKWebView`) styled in a Cyber-Classical Editorial aesthetic (Parchment/Obsidian dual palette, 0px Swiss hairline grid, full-coverage local OFL typography, CC0 museum engravings, macOS HIG squircle Michelangelo App Icon), with lossless tab suspension, compiled WebKit content blocking, `@engine` search bangs, ephemeral private tabs, Zen Mode, inline Find-in-Page, Quick Switcher, offline same-origin `drieice://` folios, and a zero-bloat SHA-256 verified self-updater backed by GitHub Releases (`hsiang086/DrieIce`).

## Stack & Commands
- **Language / Toolchain:** Rust (`rustc 1.98.1`, macOS 15.8.1 x86_64)
- **Crates:** `objc2 0.6`, `objc2-foundation 0.3.2`, `objc2-app-kit 0.3.2`, `objc2-web-kit 0.3.2`, `objc2-core-foundation 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`
- **Core unit tests:** `cargo test --lib`
- **Full test suite:** `cargo test`
- **Lint:** `cargo clippy --all-targets -- -D warnings`
- **Icon / Bundle / Release:** `./scripts/build_icon.sh`, `./scripts/bundle_macos.sh`, `./scripts/release.sh`

## Architecture & Contracts
- `src/lib.rs` — Exposes pure-Rust `pub mod core;` (zero AppKit/WebKit coupling).
- `src/main.rs` — Loads `BrowserConfig`, re-exports `pub use drieice::core;`, declares `pub mod platform;`, calls `platform::macos::run(config)`.
- `src/core/` — Pure-Rust browser logic:
  - `config.rs`: `BrowserConfig` (`ThemePreference`, `Bookmark` + `toggle_bookmark`, `SearchEngine` + 16 defaults, `auto_check_updates`, `update_repo`, `sanitized()`).
  - `omnibar.rs`: `match_search_engine`, `resolve_input_with_engines`, `resolve_input`, `display_url`.
  - `tabs.rs`: `TabId`, `TabLifecycle`, `TabRecord`, `TabManager` (LRU + idle suspension, pinned exemption, closed-tab stack).
  - `blocker.rs`: `CompiledRuleBundle`, `compile_rules_json` (52 third-party rules + BOM/hosts/uBlock/port `blocklist.txt` parser + 50k cap + FNV-1a-64 ID).
  - `keymap.rs`: `Command` enum (including `CheckForUpdates`, `InstallUpdate`) & `PALETTE_COMMANDS`.
  - `updater.rs`: `APP_VERSION`, `DEFAULT_UPDATE_REPO`, `SemVer`, `ReleaseInfo`, `UpdateCheckOutcome`, `is_valid_update_repo`, `is_allowed_download_url`, `parse_github_release`, `parse_sha256_sums`.
- `src/platform/macos/` — Native AppKit & WebKit shell:
  - `theme.rs`, `scheme_handler.rs`, `webview.rs`, `blocker_bridge.rs`, `memory.rs`, `updater_bridge.rs`, `mod.rs`, `app.rs`, `window.rs`.
- `public/`, `assets/`, `scripts/`, `.github/workflows/release.yml`, `README.md` — Editorial folios (with version & update controls), CC0 prints, OFL fonts, HIG squircle icon, release packager & GitHub Actions workflow.

## Phased Roadmap
- [x] Phase 1: Bootstrap project metadata, `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs`
- [x] Phase 2: Implement & unit-test pure-Rust `src/core/` (`config`, `omnibar`, `tabs`, `blocker`, `keymap`)
- [x] Phase 3: Implement WebKit host, content-blocker bridge, and memory sweeper (`src/platform/macos/{webview,blocker_bridge,memory}.rs`)
- [x] Phase 4: Implement AppKit application shell, menus, window chrome, tab strip, Find bar, Quick Switcher, and `.app` bundler
- [x] Phase 5: MVP audit, clippy, release build, `.app` bundle verification, and macOS smoke check
- [x] Phase 6: Git repo (`main`), Cyber-Classical Editorial UI/UX redesign (`theme.rs`, `DrieIceSchemeHandler`, origin-locked bridge, CC0 Met art & local OFL fonts, `newtab.html`/`system.html`)
- [x] Phase 7: Michelangelo App Icon pipeline (HIG squircle `AppIcon.icns`), same-origin `drieice://` & full-coverage WOFF2 font/hotkeys fixes, 16 `@engine` search bangs & power commands (`⌘D`/`⇧⌘C`/`⇧⌘P`/`⇧⌘H`), `/Applications/DrieIce.app` install
- [x] Phase 8: HTML5 fullscreen `Cmd+T` black-screen fix (`exit_fullscreen_then` + native window fullscreen layout), `NSAlert` JS dialogs, retryable themed error folio, tab-strip overflow windowing, and cross-stack deep bug hunt hardening
- [x] Phase 9: Zero-bloat SHA-256 verified self-updater (`updater.rs`, `updater_bridge.rs`, AppKit/folio UI, `scripts/release.sh`, `.github/workflows/release.yml`), `README.md`, GitHub repo `hsiang086/DrieIce`, and Release `v0.1.0`
