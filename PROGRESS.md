# PROGRESS.md — DrieIce

## Locked Decisions
- **Stack:** `objc2 = "0.6"`, `objc2-foundation = "0.3.2"`, `objc2-app-kit = "0.3.2"`, `objc2-web-kit = "0.3.2"`, `objc2-core-foundation = "0.3.2"`, `block2 = "0.6"`, `url = "2"`, `serde = "1"` (`derive`), `serde_json = "1"`. Targeted `objc2-*` features only (no `"all"`).
- **Release Profile:** `opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`.
- **Defaults:** DuckDuckGo search (`https://duckduckgo.com/?q={query}`), homepage `https://duckduckgo.com`, `max_warm_tabs = 3`, `idle_suspend_secs = 120`, `blocker_enabled = true`, `auto_hide_single_tab = true`, `ephemeral_by_default = false`.
- **Module Layout:** `src/lib.rs` exports `pub mod core;`; `src/main.rs` re-exports `pub use drieice::core;` and declares `pub mod platform;` so `cargo test --lib` stays pure-Rust and `src/platform/macos/*` can import `crate::core::*` or `drieice::core::*`.
- **Bundle ID / Paths:** `com.drieice.browser`, config at `~/.config/drieice/config.json`, custom blocklist at `~/.config/drieice/blocklist.txt`, WebKit rule cache at `~/Library/Caches/com.drieice.browser/content-rules/`.

## Key Files
- `Cargo.toml` — Crate manifest, targeted `objc2-*` features, release profile (`744K` stripped release binary).
- `src/lib.rs`, `src/main.rs`, `src/platform/mod.rs` — Library root, binary entry point, platform module glue.
- `src/core/{mod,config,omnibar,tabs,blocker,keymap}.rs` — Pure-Rust browser core & unit tests (17/17 passing).
- `src/platform/macos/{mod,app,window,webview,blocker_bridge,memory}.rs` — AppKit shell, WebKit host, content-blocker bridge, and memory sweeper.
- `assets/Info.plist`, `scripts/bundle_macos.sh` — macOS `.app` bundle metadata and packager (`target/release/DrieIce.app`).

## Active Bugs / Blockers
None.

## Next Single Task
All roadmap phases verified and complete (`cargo test` 17/17, `cargo clippy --all-targets -- -D warnings` 0 warnings, `target/release/DrieIce.app` smoke-tested).
