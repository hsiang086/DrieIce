# PLAN.md — DrieIce

## Goal
Build DrieIce, an ultra-minimal, keyboard-first native macOS web browser in Rust (AppKit + `WKWebView`) styled in a Cyber-Classical Editorial aesthetic (Parchment/Obsidian dual palette, 0px Swiss hairline grid, local OFL typography, CC0 museum engravings, macOS HIG squircle icon), with multi-window support, default-browser URL handoff, pre-suspended session restore, lossless tab suspension, local frecency history & autocomplete, native downloads & file uploads, compiled WebKit content blocking, `@engine` search bangs, offline `drieice://` folios, and a SHA-256 verified self-updater (`hsiang086/DrieIce`).

## Stack & Commands
- **Language / Toolchain:** Rust (`rustc 1.98.1`, macOS 15.8.1 x86_64)
- **Crates:** `objc2 0.6`, `objc2-foundation 0.3.2`, `objc2-app-kit 0.3.2`, `objc2-web-kit 0.3.2`, `objc2-core-foundation 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`
- **Tests / Lint:** `cargo test --lib`, `cargo test`, `cargo clippy --all-targets -- -D warnings`
- **Icon / Bundle / Release:** `./scripts/build_icon.sh`, `./scripts/bundle_macos.sh`, `./scripts/release.sh`

## Architecture & Contracts
- `src/lib.rs` / `src/main.rs` — Pure-Rust `pub mod core;` library root and macOS binary entrypoint.
- `src/core/`:
  - `config.rs`: `BrowserConfig` (`ThemePreference`, `Bookmark`, `SearchEngine`, `auto_check_updates`, `update_repo`, `restore_session`, `record_history`, `sanitized()`).
  - `omnibar.rs`: `match_search_engine`, `resolve_input_with_engines`, `resolve_input`, `display_url`.
  - `tabs.rs`: `TabId`, `TabLifecycle`, `TabRecord` (with `is_playing_media`, `is_muted`), `SplitPane`, `SplitViewState`, `TabManager` (LRU + idle suspension, pinned/split/audible exemptions, split-aware lifecycle, `set_default_shield_enabled`, reopen stack).
  - `blocker.rs`: `CompiledRuleBundle`, `compile_rules_json` (52 built-in rules + custom `blocklist.txt` + FNV-1a-64 ID).
  - `keymap.rs`: `Command` enum (incl. Reader Mode, Link Hints, Split View, Switch Split Pane, Mute Tab, Settings) & `PALETTE_COMMANDS`.
  - `updater.rs`: `APP_VERSION`, `SemVer`, `ReleaseInfo`, `UpdateCheckOutcome`, `is_allowed_download_url`, `parse_github_release`, `parse_sha256_sums`.
  - `history.rs`: `HistoryStore` (zero-SQLite, atomic JSON, `MAX_HISTORY_ENTRIES = 5_000`, frecency search, skips ephemeral/internal URLs).
  - `session.rs`: `SavedSession` / `SavedTab` (atomic JSON, strictly excludes ephemeral tabs, split-view companion/ratio persistence, pre-suspended restore).
  - `reader.rs`: `InlineRun`, `ReaderBlock`, `ReaderDocument`, `parse_reader_document` (`MAX_BLOCKS = 2_000`, `MAX_TEXT_BYTES = 512_000`, strict `http`/`https` filter), `render_reader_folio` (strict-CSP Cyber-Classical Editorial HTML).
- `src/platform/macos/`: `mod.rs`, `app.rs` (multi-window `AppDelegate`, `application:openURLs:`, shared services), `window.rs` (editorial chrome, omnibar autocomplete & field-editor safety, split view, reader overlay, link hints, media polling/mute, settings folio actions, session restore, fullscreen guards), `theme.rs`, `scheme_handler.rs` (`drieice://settings`, `drieice://reader`, same-origin `/scripts/*`), `webview.rs` (`WKContentWorld::defaultClientWorld` isolation, hybrid `_setPageMuted:` + all-frames fallback, `requestMediaPlaybackState`, `WKDownloadDelegate` + `NSOpenPanel` + `NSAlert` + fullscreen), `split_divider.rs` (`SplitDividerView`), `downloads.rs` (`DownloadManager`), `blocker_bridge.rs`, `memory.rs`, `updater_bridge.rs`.
- `public/`: `newtab.html`, `system.html`, `settings.html`, `styles/editorial.css`, `scripts/{reader,reader_view,hints}.js`, `assets/{art,fonts}/*`; plus `assets/`, `scripts/`, `.github/workflows/release.yml`, `README.md`.

## Phased Roadmap
- [x] Phase 1–5: Core + WebKit + AppKit MVP, clippy, release build, `.app` bundle & smoke test
- [x] Phase 6: Git repo (`main`), Cyber-Classical Editorial UI/UX redesign (`drieice://` folios, CC0 art, OFL fonts)
- [x] Phase 7: Michelangelo HIG squircle `AppIcon.icns`, same-origin font/hotkeys fixes, 16 `@engine` bangs & power shortcuts
- [x] Phase 8: HTML5 fullscreen `Cmd+T` black-screen fix, `NSAlert` JS dialogs, retryable error folio, tab-strip overflow & bug hunt
- [x] Phase 9: SHA-256 verified self-updater, release pipeline, GitHub repo `hsiang086/DrieIce` & Release `v0.1.0`
- [x] Phase 10 (`v0.2.0`): Multi-window, `application:openURLs:` default-browser handoff, pre-suspended session restore, local history & autocomplete, native `WKDownloadDelegate` downloads & `NSOpenPanel` file uploads, `drieice://system` Downloads & History ledgers, GitHub Release `v0.2.0`
- [x] Phase 11 (`v0.3.0`): Editorial Reader Mode (`⌥⌘R`), Keyboard Link Hints (`⇧⌘F`), Dual-Folio Split View (`⌘\` / `⌥⌘\`), Media-Aware Auto-Suspension & Mute (`⌘M` + `[AUDIO]`/`[MUTED]`), Cyber-Classical Settings Folio (`drieice://settings`, `⌘,`) with CC0 artworks, and omnibar `NSTextField` field-editor crash fix
