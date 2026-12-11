# PROGRESS.md — DrieIce

## Locked Decisions
- **Version / Stack:** `v0.2.0` — `objc2 0.6`, `objc2-{foundation,app-kit,web-kit,core-foundation} 0.3.2`, `block2 0.6`, `url 2`, `serde 1`, `serde_json 1`. Targeted features only (`NSAlert`, `NSProgress`, `NSOpenPanel`, `NSSavePanel`, `WKURLSchemeHandler`, `WKURLSchemeTask`, `WKDownload`, `WKDownloadDelegate`, `WKOpenPanelParameters`). Zero SQLite / zero heavy crates.
- **Release Profile:** `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"` (`1.07 MiB` stripped binary `< 1.2 MB`).
- **Defaults:** DuckDuckGo default search + 16 `@engine` bangs, homepage `drieice://newtab`, theme `Parchment` (`⇧⌘D` `Obsidian`), `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_check_updates = true`, `update_repo = "hsiang086/DrieIce"`, `restore_session = true`, `record_history = true`.
- **Privacy & Safety:** Ephemeral tabs strictly excluded from `history.json`, `session.json`, and reopen stack; download filenames sanitized + collision-numbered in `~/Downloads`; self-updater enforces HTTPS GitHub allowlist + mandatory SHA-256 + positional-arg atomic swap.
- **Paths & Repo:** `https://github.com/hsiang086/DrieIce`, installed at `/Applications/DrieIce.app`, data under `~/.config/drieice/{config,history,session}.json` and `blocklist.txt`.

## Key Files
- `Cargo.toml`, `.gitignore`, `.antigravityignore`, `README.md` — Manifest (`0.2.0`), hygiene, docs.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap,updater,history,session}.rs` — Pure-Rust browser core (35/35 lib tests).
- `src/platform/macos/{mod,app,window,theme,scheme_handler,webview,downloads,blocker_bridge,memory,updater_bridge}.rs` — Multi-window editorial AppKit shell & WebKit/Downloads/Updater engine (11 bin tests).
- `public/{newtab.html,system.html,styles/editorial.css,assets/art/*,assets/fonts/*}` — Offline editorial folios with live Downloads & History ledgers.
- `assets/{Info.plist,AppIcon-1024.png,AppIcon.icns}`, `scripts/{build_icon.sh,bundle_macos.sh,release.sh,fetch_art.py}`, `.github/workflows/release.yml`.

## Active Bugs / Blockers
None (fixed `v0.2.0` `SIGABRT` `RefCell` re-entrancy panic on `WebViewEvent::DownloadStarted` / `clear_downloads` by using interior mutability inside `DownloadManager` and removing the outer `RefCell<DownloadManager>` from `SharedServices::downloads`).

## Next Single Task
Rebuilt `target/release/DrieIce.app` with the download crash fix (`cargo test` 46/46, `cargo clippy --all-targets -- -D warnings` 0 warnings, `./scripts/bundle_macos.sh` passed); copy `target/release/DrieIce.app` to `/Applications/DrieIce.app` (and cut a patch release if needed).
