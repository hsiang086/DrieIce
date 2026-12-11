# PROGRESS.md — DrieIce

## Locked Decisions
- **Stack:** `objc2 = "0.6"`, `objc2-foundation = "0.3.2"`, `objc2-app-kit = "0.3.2"`, `objc2-web-kit = "0.3.2"`, `objc2-core-foundation = "0.3.2"`, `block2 = "0.6"`, `url = "2"`, `serde = "1"` (`derive`), `serde_json = "1"`. Targeted `objc2-*` features only (including `NSAlert`, `WKURLSchemeHandler`, `WKURLSchemeTask`).
- **Release Profile:** `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`.
- **Defaults:** DuckDuckGo default search + 16 `@engine` search bangs, homepage `drieice://newtab`, theme `Parchment` (`#F7F5F0` / `#0022FF`) with `⇧⌘D` `Obsidian` (`#08080A` / `#3847FF`) toggle, `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_hide_single_tab = true`, `ephemeral_by_default = false`.
- **Aesthetic & Icon:** Strict `0px` Swiss hairline grid, zero blur/drop shadows, 4 local Met CC0 engravings, 6 full-coverage local OFL WOFF2 fonts served same-origin via `drieice://`, custom Michelangelo Archival Parchment icon masked to macOS HIG continuous squircle (`assets/AppIcon.icns`).
- **Bundle ID / Paths:** `com.drieice.browser`, installed at `/Applications/DrieIce.app`, config `~/.config/drieice/config.json`, blocklist `~/.config/drieice/blocklist.txt`, WebKit rule cache `~/Library/Caches/com.drieice.browser/content-rules/`.

## Key Files
- `Cargo.toml`, `.gitignore`, `.antigravityignore` — Manifest & hygiene (`public/assets/*` & `assets/AppIcon*` tracked, `target/` ignored).
- `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs` — Pure-Rust lib root & macOS binary entrypoint.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap}.rs` — Pure-Rust browser core (23/23 lib tests).
- `src/platform/macos/{mod,app,window,theme,scheme_handler,webview,blocker_bridge,memory}.rs` — Native editorial AppKit shell & WebKit engine (6 bin tests).
- `public/{newtab.html,system.html,styles/editorial.css,assets/art/*,assets/fonts/*}` — Offline same-origin editorial folios, CC0 prints, full-coverage OFL fonts.
- `assets/{Info.plist,AppIcon-1024.png,AppIcon.icns}`, `scripts/{build_icon.sh,bundle_macos.sh,fetch_art.py}` — HIG squircle icon builder, bundle metadata, `.app` packager (`896K` stripped / `921K` signed `/Applications/DrieIce.app`).

## Active Bugs / Blockers
None.

## Next Single Task
All Phases 1–8 verified, installed to `/Applications/DrieIce.app`, and committed on `main` (`cargo test` 29/29, `cargo clippy --all-targets -- -D warnings` 0 warnings).
