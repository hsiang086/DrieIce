# PROGRESS.md — DrieIce

## Locked Decisions
- **Stack:** `objc2 = "0.6"`, `objc2-foundation = "0.3.2"`, `objc2-app-kit = "0.3.2"`, `objc2-web-kit = "0.3.2"`, `objc2-core-foundation = "0.3.2"`, `block2 = "0.6"`, `url = "2"`, `serde = "1"` (`derive`), `serde_json = "1"`. Targeted `objc2-*` features only (including `WKURLSchemeHandler`, `WKURLSchemeTask`).
- **Release Profile:** `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`.
- **Defaults:** DuckDuckGo search (`https://duckduckgo.com/?q={query}`), homepage `drieice://newtab`, theme `Parchment` (`#F7F5F0` / `#0022FF`) with `Cmd+Shift+D` `Obsidian` (`#08080A` / `#3847FF`) toggle, `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_hide_single_tab = true`, `ephemeral_by_default = false`.
- **Aesthetic & Bridge:** Strict `0px` Swiss hairline grid, zero blur/drop shadows, 4 local Met CC0 engravings (`public/assets/art/`) + 6 local OFL WOFF2 fonts (`public/assets/fonts/`), served offline via `drieice://` with origin-locked `WKScriptMessageHandler`.
- **Bundle ID / Paths:** `com.drieice.browser`, config `~/.config/drieice/config.json`, blocklist `~/.config/drieice/blocklist.txt`, WebKit rule cache `~/Library/Caches/com.drieice.browser/content-rules/`.

## Key Files
- `Cargo.toml`, `.gitignore`, `.antigravityignore` — Manifest, git/workspace hygiene (`public/assets/*` tracked, `target/` ignored).
- `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs` — Pure-Rust lib root & macOS binary entrypoint.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap}.rs` — Pure-Rust browser core (18/18 lib tests).
- `src/platform/macos/{mod,app,window,theme,scheme_handler,webview,blocker_bridge,memory}.rs` — Native editorial AppKit shell & WebKit engine (3 bin tests).
- `public/{newtab.html,system.html,styles/editorial.css,assets/art/*,assets/fonts/*}` — Offline Cyber-Classical Editorial folios, CC0 museum prints, OFL fonts.
- `assets/Info.plist`, `scripts/{bundle_macos.sh,fetch_art.py}` — Bundle metadata, `.app` packager (`833K` stripped / `858K` signed app), CC0 art fetcher.

## Active Bugs / Blockers
None.

## Next Single Task
All roadmap phases verified and committed on `main` (`cargo test` 21/21, `cargo clippy --all-targets -- -D warnings` 0 warnings, `target/release/DrieIce.app` smoke-tested).
