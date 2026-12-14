# PROGRESS.md — DrieIce

## Locked Decisions
- **Version / Stack:** `v0.3.1` — `objc2 0.6`, `objc2-{foundation,app-kit,web-kit,core-foundation} 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`. Targeted features only (`WKContentWorld`, `NSAlert`, `NSProgress`, `NSOpenPanel`, `NSSavePanel`, `WKURLSchemeHandler`, `WKURLSchemeTask`, `WKDownload`, `WKDownloadDelegate`, `WKOpenPanelParameters`). Zero SQLite / zero heavy crates.
- **Release Profile:** `opt-level = "z"`, `lto = true` (fat LTO), `codegen-units = 1`, `strip = true`, `panic = "abort"` (`1.022 MiB` / `1,072,152` B stripped; `1.048 MiB` / `1,098,816` B signed `< 1.2 MiB`).
- **v0.3.0 Architecture:**
  - **Content-World Isolation:** `drieiceClient` message handler strictly bound to `WKContentWorld::defaultClientWorld` + `isMainFrame()`; `drieice://reader` isolated to `WebViewEvent::ReaderAction` (never reaches privileged `InternalAction` system controls).
  - **Reader IR:** Structured Rust JSON IR (`src/core/reader.rs`, `MAX_BLOCKS = 2_000`, `MAX_TEXT_BYTES = 512_000`, `http`/`https`-only URL filter, strict HTML escaping, strict CSP) rendered into on-demand `drieice://reader` overlay webviews; `hints.js` uses 100% direct CSSOM styling (zero `<style>` tags) for CSP immunity.
  - **Hybrid Audio Mute & Media Guard:** Native WebKit `_setPageMuted:` when supported (`respondsToSelector`), falling back to all-frames `defaultClientWorld` `WKUserScript` + `MutationObserver` DOM muting; 3s playback polling + 15s memory sweep with async pre-suspension verification exempting visible/split, pinned, and audible (`is_playing_media && !is_muted`) tabs.
  - **HTML5 Fullscreen Exit Fix (Verified):** Deferred post-KVO layout (`0.08s`), explicit layer-backing (`root_view`/`web_container`), zero-churn `bring_overlays_to_front`, `layout_views` frame/superview/fullscreen guards, skipped 3s media poll during fullscreen, and `1.2s` timeout + tracked `0.05s` settle timers in `exit_fullscreen_then` (62/62 tests, 0 clippy warnings, `1.06 MiB` / `1,115,552` B signed binary).
- **Defaults & Privacy:** DuckDuckGo + 16 `@engine` bangs, homepage `drieice://newtab`, theme `Parchment` (`⇧⌘D` `Obsidian`), `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_check_updates = true`, `update_repo = "hsiang086/DrieIce"`, `restore_session = true`, `record_history = true`. Ephemeral tabs strictly excluded from `history.json`, `session.json` (incl. split companion), and reopen stack.
- **Paths & Repo:** `https://github.com/hsiang086/DrieIce`, `/Applications/DrieIce.app`, `~/.config/drieice/{config,history,session}.json` and `blocklist.txt`.

## Key Files
- `Cargo.toml`, `.gitignore`, `.antigravityignore`, `README.md`, `ROADMAP.md` — Manifest (`0.3.1`, fat LTO), hygiene, docs, and roadmap.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap,updater,history,session,reader}.rs` — Pure-Rust browser core (48/48 lib tests).
- `src/platform/macos/{mod,app,window,theme,scheme_handler,webview,split_divider,downloads,blocker_bridge,memory,updater_bridge}.rs` — Multi-window editorial AppKit shell & WebKit engine (14/14 bin tests; 62 total tests, 0 clippy warnings).
- `public/{newtab.html,system.html,settings.html,styles/editorial.css,scripts/{reader,reader_view,hints}.js,assets/{art,fonts}/*}` — Offline editorial folios (all 4 CC0 artworks + `manifest.json` provenance) and local client scripts.
- `assets/{Info.plist,AppIcon-1024.png,AppIcon.icns}`, `scripts/{build_icon.sh,bundle_macos.sh,release.sh,fetch_art.py}`, `.github/workflows/release.yml`.

## Active Bugs / Blockers
None — fixed `v0.2.1` omnibar `NSMutableRLEArray` (`SIGILL`) crash and `v0.3.0` fullscreen `closeAllMediaPresentations` `RefCell<WebViewHost>` re-entrancy `SIGABRT` (converted `WebViewHost::torn_down` to `Cell<bool>`, `teardown(&self)`, and `Rc<WebViewHost>`).

## Next Single Task
Install/release the verified `v0.3.0` bundle (`./scripts/release.sh` / `/Applications/DrieIce.app`), or begin `v0.4.0` — Native Shield Pro (per-domain allowlist & subscribable filter lists), Tab Folios, and native Print/PDF (`⌘P`).
