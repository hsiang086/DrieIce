# DrieIce

**An ultra-minimal, keyboard-first native macOS web browser in Rust — styled as a Cyber-Classical Editorial print shop.**

Built directly on Apple's AppKit and WebKit (`WKWebView`) via `objc2`, DrieIce ships as a ~1 MB stripped native macOS binary with multi-window support, default-browser URL handoff, pre-suspended crash-safe session restore, lossless tab suspension, local frecency history & autocomplete, native downloads & file uploads, compiled WebKit content blocking, `@engine` search bangs, ephemeral private tabs, offline `drieice://` folios, and a zero-bloat SHA-256 verified self-updater.

---

## Highlights

- **~1 MB Native Rust Binary**: No Electron, no Chromium runtime, no SQLite, no background daemon. Uses macOS native `AppKit` + `WebKit` directly.
- **Cyber-Classical Editorial Aesthetic**: Strict `0px` Swiss hairline grid, zero drop shadows or glassmorphism, dual **Archival Parchment** (`#F7F5F0` / `#0022FF` electric cobalt) and **Obsidian** (`#08080A` / `#3847FF`) themes (`⇧⌘D`), full-coverage local OFL typography (`Instrument Serif`, `JetBrains Mono`, `Inter`), and 4 CC0 museum engravings from The Metropolitan Museum of Art served 100% offline over `drieice://`.
- **Multi-Window & Default-Browser Ready**: Open cascaded windows (`⌘N`), close windows (`⇧⌘W`), and handle external macOS URL clicks (`application:openURLs:`) directly in DrieIce.
- **Pre-Suspended Session Restore & Lossless Tab Suspension**: Restores non-ephemeral tabs on launch with only the active tab instantiated live (keeping startup instant), and automatically suspends idle or LRU background tabs (`max_warm_tabs = 3`, `idle_suspend_secs = 120`, pinned tabs exempt) via WebKit `interactionState` snapshot & restore.
- **Local History & Frecency Autocomplete**: Zero-SQLite local history (`~/.config/drieice/history.json`, strictly skipping ephemeral/private tabs) powering instant `0px` Omnibar autocomplete, `⌘K` Quick Switcher search, and the `drieice://system#history` ledger.
- **Native Downloads & File Uploads**: Full `WKDownloadDelegate` support saving safely to `~/Downloads` with filename sanitization, collision-free numbering, `NSProgress` tracking, Finder reveal (`drieice://system#downloads`), and native `NSOpenPanel` file upload dialogs.
- **Native WebKit Content Blocker**: Compiles 52 third-party ad, analytics, session-replay, and tracking-pixel rules (plus custom `~/.config/drieice/blocklist.txt` supporting domains, hosts files, and uBlock syntax) into cached `WKContentRuleList` bytecode.
- **`@engine` Search Bangs**: 16 built-in search bangs (`@g`, `@ddg`, `@kagi`, `@pplx`, `@gh`, `@w`, `@yt`, `@rs`, `@docs`, `@mdn`, `@arxiv`, `@hn`, `@scholar`, `@maps`, `@r`, `@x`) usable from the Omnibar, `⌘K` Quick Switcher, and `drieice://newtab`.
- **Zero-Bloat Self-Updater**: Checks [GitHub Releases](https://github.com/hsiang086/DrieIce/releases), enforces HTTPS on official GitHub hosts, verifies mandatory SHA-256 digests against `SHA256SUMS.txt` before extracting, and atomically swaps and relaunches `DrieIce.app` with automatic rollback on failure.

---

## Keyboard Concordance

| Shortcut | Action |
|---|---|
| `⌘L` | Focus Address Bar (Omnibar + Autocomplete) |
| `⌘K` | Quick Tab, History, Bookmark & Command Switcher |
| `⌘T` / `⇧⌘N` | New Tab / New Private (Ephemeral) Tab |
| `⌘N` / `⇧⌘W` | New Window / Close Window |
| `⌘W` / `⇧⌘T` | Close Tab / Reopen Closed Tab |
| `⌘1`–`⌘9` | Switch to Tab 1–8 / Last Tab |
| `⌃⇥` / `⇧⌃⇥` or `⌥⌘→` / `⌥⌘←` | Next / Previous Tab |
| `⌘[` / `⌘]` | Back / Forward |
| `⌘R` / `⇧⌘R` | Reload / Hard Reload |
| `⌘F` | Inline Find in Page |
| `⌘D` | Bookmark / Unbookmark Page |
| `⇧⌘C` | Copy Current URL |
| `⇧⌘P` | Pin / Unpin Active Tab |
| `⇧⌘H` | Open Home Folio (`drieice://newtab`) |
| `⌘Y` / `⇧⌘Y` | History & Downloads / System Ledger (`drieice://system`) |
| `⇧⌘S` | Toggle Content-Blocker Shield (per tab) |
| `⌥⌘S` | Suspend All Inactive Tabs Immediately |
| `⇧⌘B` | Toggle Zen Mode (hide chrome) |
| `⇧⌘D` | Toggle Archival Parchment / Obsidian Theme |
| `⌃⌘F` | Toggle Native Full Screen |
| `⌥⌘I` | Toggle Web Inspector |
| `⌘+` / `⌘-` / `⌘0` | Zoom In / Zoom Out / Reset Zoom |

---

## `@engine` Search Bangs

Prefix any query in the Omnibar (`⌘L`), Quick Switcher (`⌘K`), or New Tab command bar with `@trigger` (or omit the query to jump straight to that site's homepage):

- `@google` / `@g` — Google
- `@ddg` / `@d` / `@duckduckgo` — DuckDuckGo (default)
- `@kagi` — Kagi
- `@perplexity` / `@pplx` — Perplexity
- `@github` / `@gh` — GitHub
- `@wiki` / `@w` / `@wikipedia` — Wikipedia
- `@youtube` / `@yt` — YouTube
- `@crates` / `@rs` — crates.io
- `@docs` / `@docsrs` — docs.rs
- `@mdn` — MDN Web Docs
- `@arxiv` — arXiv
- `@hn` — Hacker News (Algolia)
- `@scholar` — Google Scholar
- `@maps` — Google Maps
- `@reddit` / `@r` — Reddit
- `@x` / `@twitter` — X

Customize engines, bookmarks, suspension limits, theme, session restore, local history, and auto-update settings in `~/.config/drieice/config.json`, and add custom third-party domains to `~/.config/drieice/blocklist.txt`.

---

## Install & Build

### Download a Release
Download the latest macOS archive (`DrieIce-vX.Y.Z-macos-<arch>.zip`) from [GitHub Releases](https://github.com/hsiang086/DrieIce/releases), unzip, and move `DrieIce.app` to `/Applications/`. Future updates can be installed directly from **DrieIce → Check for Updates…** or `drieice://system`.

### Build from Source (macOS)

```bash
# Run tests and lint
cargo test
cargo clippy --all-targets -- -D warnings

# Build stripped release binary and assemble target/release/DrieIce.app
./scripts/bundle_macos.sh

# Install to /Applications for Launchpad & Spotlight
ditto target/release/DrieIce.app /Applications/DrieIce.app

# Build a release zip + SHA256SUMS.txt in dist/
./scripts/release.sh
```

---

## Attribution

- **Artwork (CC0 1.0 Public Domain, The Metropolitan Museum of Art Open Access)**: Albrecht Dürer (*Melencolia I*, 1514; *The Celestial Map: Northern Hemisphere*, 1515), Giovanni Battista Piranesi (*Carceri d'Invenzione*, Plate XV, 1761), and Wenzel Jamnitzer (*Perspectiva Corporum Regularium*, 1568).
- **Fonts (SIL Open Font License 1.1)**: Instrument Serif, JetBrains Mono, and Inter.

---

## Roadmap

See [ROADMAP.md](ROADMAP.md) for shipped milestones (`v0.1.0`–`v0.2.0`), upcoming releases (`v0.3.0`–`v1.0.0`), and permanent non-goals.
