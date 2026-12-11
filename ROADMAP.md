# DrieIce — Product & Engineering Roadmap (`v0.1.0` → `v1.0.0`)

## Goal Description

DrieIce proves that a daily-driver native macOS web browser in Rust (`AppKit` + `WKWebView`) can stay around **1 MB** (`1.07 MiB` stripped in `v0.2.0`) with a distinctive **Cyber-Classical Editorial** design, lossless tab suspension, compiled native WebKit content blocking, 16 `@engine` search bangs, local frecency history & autocomplete, pre-suspended session restore, native downloads & uploads, multi-window support, and a SHA-256 verified self-updater.

This roadmap tracks shipped milestones and charts the path through **`v1.0.0` (Zero-Compromise Daily Driver)**—doubling down on keyboard mastery, editorial reading, native privacy, and effortless distribution while enforcing strict binary-size (`< 1.2 MB`), RAM, and zero-telemetry guardrails.

---

## Release Trajectory

```mermaid
flowchart LR
    V01["v0.1.0 Shipped (MVP + Editorial UI + Self-Updater)"]
    V02["v0.2.0 Shipped (Downloads, Uploads, History, Session Restore, Multi-Window)"]
    V03["v0.3.0 Next Up (Editorial Reader Mode, Link Hints, Split Folio, Audio Guard)"]
    V04["v0.4.0 Shield Pro & Folios (Filter Lists, Per-Site Allowlist, Tab Folios, Print/PDF)"]
    V10["v1.0.0 Distribution (Universal arm64+x86_64, Homebrew Cask, Perf CI Gate)"]

    V01 --> V02 --> V03 --> V04 --> V10
```

---

## Shipped Releases

### [`v0.1.0`](https://github.com/hsiang086/DrieIce/releases/tag/v0.1.0) — Foundation, Cyber-Classical Editorial UI & Self-Updater *(Shipped)*

- **Engine & Footprint**: `998 KB` stripped Mach-O binary (`objc2` AppKit + `WKWebView`), 37/37 tests, 0 clippy warnings, published at [hsiang086/DrieIce](https://github.com/hsiang086/DrieIce).
- **Memory & Blocking**: 3-tier `Active` / `Warm` / `Suspended` tab pool (`WKWebView.interactionState` teardown/restore), 52 built-in + custom `blocklist.txt` WebKit DFA rules.
- **Editorial UX**: Archival Parchment (`#F7F5F0` / `#0022FF`) & Obsidian (`#08080A` / `#3847FF`), 4 CC0 Met Museum plates, local full-coverage OFL fonts (`Instrument Serif`, `JetBrains Mono`, `Inter`), HIG squircle Michelangelo icon, same-origin `drieice://newtab` & `drieice://system`.
- **Keyboard & Updates**: 24 shortcuts, 16 `@engine` search bangs, `⌘K` switcher, `⌘F` find, `⌘D` bookmarks, HTML5 fullscreen exit guard, native `NSAlert` JS dialogs, and SHA-256 verified GitHub Releases self-updater.

### [`v0.2.0`](https://github.com/hsiang086/DrieIce/releases/tag/v0.2.0) — Daily-Driver Essentials *(Shipped)*

- **Engine & Footprint**: `1.07 MiB` stripped Mach-O binary (`< 1.2 MB`), **46/46 tests** passing, 0 clippy warnings, zero SQLite and zero heavy dependencies.
- **Native File Downloads (`WKDownloadDelegate`)**: Saves safely to `~/Downloads` with filename sanitization, duplicate-safe numbering, live `NSProgress` tracking, top-bar `[DL: N]` cell, and `[05] Downloads Ledger` in `drieice://system#downloads` with `[ REVEAL IN FINDER ]`.
- **File Upload Picker (`<input type="file">`)**: `WKUIDelegate::runOpenPanelWithParameters:` backed by native `NSOpenPanel` supporting single/multi-file and directory uploads.
- **Default Browser URL Handoff**: `NSApplicationDelegate::application:openURLs:` routing external `http`/`https`/`file`/`drieice` links directly into DrieIce tabs (both cold-launch and running states).
- **Local History & Frecency Autocomplete**: Zero-SQLite atomic local store (`~/.config/drieice/history.json`, capped at 5,000 entries, strictly excluding ephemeral tabs) powering `0px` inline Omnibar autocomplete (`⌘L`), `⌘K` switcher blending, and `[06] Local History Ledger` (`⌘Y`).
- **Pre-Suspended Session Restore**: Crash-safe atomic `~/.config/drieice/session.json` (strictly excluding ephemeral tabs) restoring only the active tab live while keeping all other restored tabs pre-suspended for instant startup.
- **Multi-Window Support (`⌘N` / `⇧⌘W`)**: Cascaded multi-window `AppDelegate` sharing config, local history, download manager, and compiled `WKContentRuleList` across all windows.

---

## Upcoming Milestones

### `v0.3.0` — Cyber-Classical Reading & Keyboard Mastery *(Next Up)*
Turns DrieIce from a fast shell into an unmistakably unique, keyboard-pure reading and research instrument.

| Feature | Technical Approach | Files |
| :--- | :--- | :--- |
| **Editorial Reader Mode (`⌥⌘R`)** | Lightweight local readability extractor script (zero network) that strips cluttered articles into DrieIce's own **Archival Parchment / Obsidian** typography (`Instrument Serif` headlines, `Inter` 65ch reading measure, `JetBrains Mono` code blocks, zero ads/popups). | `public/scripts/reader.js`, `src/platform/macos/{webview,window}.rs` |
| **Keyboard Link Hints (`Vimium` Mode)** | Press `⇧⌘F` (or configurable modal key) to stamp crisp `0px` Electric Cobalt `[AA]`/`[AB]` link tags across the viewport; type 1–2 letters to click, open in background tab, or copy link without touching the mouse. | `public/scripts/hints.js`, `src/core/keymap.rs`, `src/platform/macos/webview.rs` |
| **Dual-Folio Split View (`⌘\`)** | Host 2 live `WKWebView` tabs side-by-side inside `web_container` separated by a draggable `1px` solid Swiss hairline divider (`#0A0A0A` / `#3A3A44`) with active-pane cobalt focus rule. | `src/core/tabs.rs`, `src/platform/macos/window.rs` |
| **Media-Aware Auto-Suspension & Mute** | Check `WKWebView::requestMediaPlaybackStateWithCompletionHandler:` before suspending so background music/podcasts are never killed mid-stream; add `[AUDIO]` tab badge and `⌘M` / click-to-mute. | `src/platform/macos/{webview,memory,window}.rs` |

---

### `v0.4.0` — Native Shield Pro, Tab Folios & System Controls
Deepens privacy, organization, and native macOS polish while staying featherweight.

| Feature | Technical Approach | Files |
| :--- | :--- | :--- |
| **Persistent Per-Domain Shield Allowlist** | Remember `⇧⌘S` bypasses per host in `config.json` (`shield_allowlist: Vec<String>`) instead of resetting when a tab closes. | `src/core/config.rs`, `src/platform/macos/window.rs` |
| **Subscribable Native Filter Lists** | One-click background fetch & compiler converting standard hosts/adblock lists (e.g., Peter Lowe, EasyPrivacy subset, OISD small) into native WebKit DFA `WKContentRuleList` JSON (up to 50k rules, cached on disk). | `src/core/blocker.rs`, `src/platform/macos/blocker_bridge.rs` |
| **Tab Folios / Workspaces (`⌃1`–`⌃4`)** | Lightweight named tab groups (`FOLIO I: GENERAL`, `FOLIO II: DEV`, `FOLIO III: RESEARCH`); switching folios automatically suspends background folios to keep RAM flat regardless of total tab count. | `src/core/tabs.rs`, `src/platform/macos/window.rs`, `public/system.html` |
| **Permissions, Print & PDF (`⌘P`)** | Implement `WKUIDelegate` camera/mic permission prompts (`NSAlert`), custom context menu polish, and native Print / Save as PDF (`WKWebView::printOperationWithPrintInfo:`). | `src/platform/macos/{webview,app}.rs` |

---

### `v1.0.0` — Distribution, Polish & Performance Gates
Makes DrieIce effortless to install, trust, and keep blazingly fast over time.

| Feature | Technical Approach | Files |
| :--- | :--- | :--- |
| **Universal macOS Builds (`arm64` + `x86_64`)** | Dual-arch CI releases + optional `lipo` universal binary (`DrieIce-vX.Y.Z-macos-universal.zip`) and automatic GitHub Releases publishing. | `.github/workflows/release.yml`, `scripts/release.sh` |
| **Homebrew Cask** | Publish a tap (`hsiang086/homebrew-tap`) so users can install via `brew install --cask drieice`. | Tap formula + `README.md` |
| **Performance Budget CI Gate** | Automated CI check verifying stripped binary `< 1.2 MB`, `cargo test` green, `cargo clippy -- -D warnings` clean, and zero external requests in `public/`. | `.github/workflows/ci.yml` |
| **Optional Code Signing & Notarization** | Support Apple Developer ID signing & `notarytool` in `release.yml` when secrets are present (falling back cleanly to ad-hoc signing). | `.github/workflows/release.yml` |

---

## The Anti-Roadmap (Permanent Non-Goals)

> [!IMPORTANT]
> To preserve DrieIce's soul (`< 1.2 MB` binary, `< 50 ms` startup, minimal RAM, zero clutter), the following are **explicitly out of scope forever**:
> - **No Chromium / Blink / Electron**: Always leverage macOS native `WKWebView` + `AppKit`.
> - **No telemetry, analytics, or cloud sync daemons**: All history, bookmarks, and sessions stay strictly local in `~/.config/drieice/` (user-inspectable plain JSON).
> - **No AI sidebars, shopping widgets, news feeds, or crypto bloat**.
> - **No heavy WebExtension JS runtime**: Use WebKit's native C++ DFA `WKContentRuleList` engine and lightweight built-in keyboard/reading tools.
