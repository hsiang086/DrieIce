# PROGRESS.md — DrieIce

## Locked Decisions
- **Stack:** `objc2 = "0.6"`, `objc2-foundation = "0.3.2"`, `objc2-app-kit = "0.3.2"`, `objc2-web-kit = "0.3.2"`, `objc2-core-foundation = "0.3.2"`, `block2 = "0.6"`, `url = "2"`, `serde = "1"` (`derive`), `serde_json = "1"`. Targeted `objc2-*` features only (`NSAlert`, `WKURLSchemeHandler`, `WKURLSchemeTask`). Zero extra crates for self-updater.
- **Release Profile:** `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"` (`998K` stripped binary `< 1 MB`).
- **Defaults:** DuckDuckGo default search + 16 `@engine` bangs, homepage `drieice://newtab`, theme `Parchment` (`#F7F5F0` / `#0022FF`) with `⇧⌘D` `Obsidian` (`#08080A` / `#3847FF`) toggle, `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_check_updates = true`, `update_repo = "hsiang086/DrieIce"`.
- **Self-Updater & Release:** Strict HTTPS + GitHub host allowlist, mandatory SHA-256 (`SHA256SUMS.txt`) verification, canonical `ditto -xk` extraction, positional-arg atomic swap/rollback script, published at `https://github.com/hsiang086/DrieIce` (`v0.1.0`).
- **Bundle ID / Paths:** `com.drieice.browser`, installed at `/Applications/DrieIce.app`, config `~/.config/drieice/config.json`, blocklist `~/.config/drieice/blocklist.txt`, WebKit rule cache `~/Library/Caches/com.drieice.browser/content-rules/`.

## Key Files
- `Cargo.toml`, `.gitignore`, `.antigravityignore`, `README.md` — Manifest, hygiene (`target/` & `dist/` ignored), repository documentation.
- `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs` — Pure-Rust lib root & macOS binary entrypoint.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap,updater}.rs` — Pure-Rust browser core (28/28 lib tests).
- `src/platform/macos/{mod,app,window,theme,scheme_handler,webview,blocker_bridge,memory,updater_bridge}.rs` — Native editorial AppKit shell & WebKit/Updater engine (9 bin tests).
- `public/{newtab.html,system.html,styles/editorial.css,assets/art/*,assets/fonts/*}` — Offline same-origin editorial folios with live version/update controls.
- `assets/{Info.plist,AppIcon-1024.png,AppIcon.icns}`, `scripts/{build_icon.sh,bundle_macos.sh,release.sh,fetch_art.py}`, `.github/workflows/release.yml` — Icon builder, bundle/release automation, CI release pipeline.

## Active Bugs / Blockers
None.

## Next Single Task
All Phases 1–9 verified, installed to `/Applications/DrieIce.app`, pushed to `hsiang086/DrieIce`, and published as Release `v0.1.0` (`cargo test` 37/37, `cargo clippy --all-targets -- -D warnings` 0 warnings).
