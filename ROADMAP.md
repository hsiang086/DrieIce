# DrieIce — Product & Engineering Roadmap (`v0.1.0` → `v1.0.0`)

## Goal Description

DrieIce proves that a daily-driver native macOS web browser in Rust (`AppKit` + `WKWebView`) can stay around **1 MB** (`1.02 MiB` stripped / `1.05 MiB` signed in `v0.3.0`) with a distinctive **Cyber-Classical Editorial** design, Editorial Reader Mode, Keyboard Link Hints, Dual-Folio Split View, media-aware tab suspension & mute, Cyber-Classical Settings Folio, compiled native WebKit content blocking, 16 `@engine` search bangs, local frecency history & autocomplete, pre-suspended session restore, native downloads & uploads, multi-window support, and a SHA-256 verified self-updater.

This roadmap tracks shipped milestones and charts the path through **`v1.0.0` (Zero-Compromise Daily Driver)**—doubling down on keyboard mastery, editorial reading, native privacy, and effortless distribution while enforcing strict binary-size (`< 1.2 MB`), RAM, and zero-telemetry guardrails.

---

## Release Trajectory

```mermaid
flowchart LR
    V01["v0.1.0 Shipped (MVP + Editorial UI + Self-Updater)"]
    V02["v0.2.0 Shipped (Downloads, Uploads, History, Session Restore, Multi-Window)"]
    V03["v0.3.0 Ready (Reader Mode, Link Hints, Split Folio, Audio Guard, Settings Folio)"]
    V04["v0.4.0 Next Up (Filter Lists, Per-Site Allowlist, Tab Folios, Print/PDF)"]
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

### `v0.3.0` — Cyber-Classical Reading, Keyboard Mastery & Settings Folio *(Ready for Release)*

- **Engine & Footprint**: `1.02 MiB` stripped / `1.05 MiB` (`1,098,816` B) signed Mach-O binary (`< 1.2 MiB` with fat LTO), **61/61 tests** passing (48 lib + 13 bin), 0 clippy warnings, zero external network assets.
- **Editorial Reader Mode (`⌥⌘R`)**: Local `WKContentWorld::defaultClientWorld` readability extractor (`public/scripts/reader.js`) emitting a structured JSON IR parsed/sanitized in pure Rust (`src/core/reader.rs`, capped at `2,000` blocks / `512 KB`, `http`/`https`-only URLs, strict CSP) and rendered into an isolated `drieice://reader` overlay (`Instrument Serif`, `Inter` 65ch/78ch measure, `JetBrains Mono` code blocks, font/measure/theme controls).
- **Keyboard Link Hints (`⇧⌘F`)**: Idempotent `defaultClientWorld` module (`public/scripts/hints.js`) using 100% direct CSSOM styling (zero `<style>` tags for strict CSP immunity), prefix-free home-row badges (`sadfjklewcmpgh`), and `CLICK` / `BG TAB` / `COPY` modes.
- **Dual-Folio Split View (`⌘\` / `⌥⌘\`)**: Side-by-side live `WKWebView` panes with a draggable `1px` Swiss hairline `SplitDividerView` (`0.25..=0.75` clamped, double-click reset), `2px` cobalt/hairline focus bars, `[L]`/`[R]` tab badges, split-aware tab lifecycle, and crash-safe session persistence.
- **Media-Aware Auto-Suspension & Mute (`⌘M`)**: 3s playback polling + 15s memory sweep with async pre-suspension verification exempting audible tabs (`is_playing_media && !is_muted`), clickable `[AUDIO]`/`[MUTED]` tab-strip & ledger badges, and hybrid native WebKit `_setPageMuted:` + all-frames fallback muting.
- **Cyber-Classical Settings Folio (`drieice://settings`, `⌘,`)**: Dedicated Folio 03 showcasing all 4 CC0 Met Museum engravings with provenance from `manifest.json`, live controls for all 14 `BrowserConfig` fields, search presets, editable `@engine` bangs & bookmarks, and runtime sync across open windows.
- **Stability Fix**: Resolved the `v0.2.1` omnibar `NSTextField` field-editor `NSRangeException` / `NSLayoutManager` crash during typing/IME composition.

---

## Upcoming Milestones

### `v0.4.0` — Native Shield Pro, Tab Folios & System Controls *(Next Up)*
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
