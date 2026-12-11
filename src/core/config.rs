use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DEFAULT_SEARCH_TEMPLATE: &str = "https://duckduckgo.com/?q={query}";
pub const DEFAULT_HOMEPAGE: &str = "drieice://newtab";
pub const DEFAULT_MAX_WARM_TABS: usize = 3;
pub const DEFAULT_IDLE_SUSPEND_SECS: u64 = 120;

fn default_true() -> bool {
    true
}

fn default_update_repo() -> String {
    crate::core::updater::DEFAULT_UPDATE_REPO.to_string()
}

/// Editorial color theme preference for native AppKit chrome and `drieice://` folios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    Parchment,
    Obsidian,
}

impl ThemePreference {
    /// Returns the lowercase wire/CSS theme identifier (`"parchment"` or `"obsidian"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Parchment => "parchment",
            Self::Obsidian => "obsidian",
        }
    }

    /// Returns the opposite editorial theme.
    pub const fn toggled(self) -> Self {
        match self {
            Self::Parchment => Self::Obsidian,
            Self::Obsidian => Self::Parchment,
        }
    }
}

/// Curated bookmark entry displayed in the `drieice://newtab` Reading Room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub label: String,
    pub url: String,
    pub tag: String,
}

/// Configured `@engine` search bang definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchEngine {
    pub trigger: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub name: String,
    pub url_template: String,
    pub home_url: String,
}

/// Curated set of 16 default `@engine` search bangs.
pub fn default_search_engines() -> Vec<SearchEngine> {
    let entries: &[(&str, &[&str], &str, &str, &str)] = &[
        (
            "google",
            &["g"],
            "Google",
            "https://www.google.com/search?q={query}",
            "https://www.google.com/",
        ),
        (
            "ddg",
            &["d", "duckduckgo"],
            "DuckDuckGo",
            "https://duckduckgo.com/?q={query}",
            "https://duckduckgo.com/",
        ),
        (
            "kagi",
            &[],
            "Kagi",
            "https://kagi.com/search?q={query}",
            "https://kagi.com/",
        ),
        (
            "perplexity",
            &["pplx"],
            "Perplexity",
            "https://www.perplexity.ai/search?q={query}",
            "https://www.perplexity.ai/",
        ),
        (
            "github",
            &["gh"],
            "GitHub",
            "https://github.com/search?q={query}",
            "https://github.com/",
        ),
        (
            "wiki",
            &["w", "wikipedia"],
            "Wikipedia",
            "https://en.wikipedia.org/w/index.php?search={query}",
            "https://en.wikipedia.org/",
        ),
        (
            "youtube",
            &["yt"],
            "YouTube",
            "https://www.youtube.com/results?search_query={query}",
            "https://www.youtube.com/",
        ),
        (
            "crates",
            &["rs"],
            "crates.io",
            "https://crates.io/search?q={query}",
            "https://crates.io/",
        ),
        (
            "docs",
            &["docsrs"],
            "docs.rs",
            "https://docs.rs/releases/search?query={query}",
            "https://docs.rs/",
        ),
        (
            "mdn",
            &[],
            "MDN Web Docs",
            "https://developer.mozilla.org/en-US/search?q={query}",
            "https://developer.mozilla.org/",
        ),
        (
            "arxiv",
            &[],
            "arXiv",
            "https://arxiv.org/search/?query={query}&searchtype=all",
            "https://arxiv.org/",
        ),
        (
            "hn",
            &[],
            "Hacker News",
            "https://hn.algolia.com/?q={query}",
            "https://news.ycombinator.com/",
        ),
        (
            "scholar",
            &[],
            "Google Scholar",
            "https://scholar.google.com/scholar?q={query}",
            "https://scholar.google.com/",
        ),
        (
            "maps",
            &[],
            "Google Maps",
            "https://www.google.com/maps/search/{query}",
            "https://www.google.com/maps",
        ),
        (
            "reddit",
            &["r"],
            "Reddit",
            "https://www.reddit.com/search/?q={query}",
            "https://www.reddit.com/",
        ),
        (
            "x",
            &["twitter"],
            "X",
            "https://x.com/search?q={query}",
            "https://x.com/",
        ),
    ];

    entries
        .iter()
        .map(|&(trigger, aliases, name, url_template, home_url)| SearchEngine {
            trigger: trigger.to_string(),
            aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
            name: name.to_string(),
            url_template: url_template.to_string(),
            home_url: home_url.to_string(),
        })
        .collect()
}

/// Default Reading Room bookmarks for first-run installations.
pub fn default_bookmarks() -> Vec<Bookmark> {
    vec![
        Bookmark {
            label: "Hacker News".to_string(),
            url: "https://news.ycombinator.com".to_string(),
            tag: "WIRE".to_string(),
        },
        Bookmark {
            label: "GitHub".to_string(),
            url: "https://github.com".to_string(),
            tag: "CODE".to_string(),
        },
        Bookmark {
            label: "Wikipedia".to_string(),
            url: "https://en.wikipedia.org".to_string(),
            tag: "ARCHIVE".to_string(),
        },
        Bookmark {
            label: "Lobste.rs".to_string(),
            url: "https://lobste.rs".to_string(),
            tag: "COMPUTE".to_string(),
        },
        Bookmark {
            label: "Rust Docs".to_string(),
            url: "https://docs.rs".to_string(),
            tag: "MANUAL".to_string(),
        },
        Bookmark {
            label: "arXiv".to_string(),
            url: "https://arxiv.org".to_string(),
            tag: "PAPERS".to_string(),
        },
    ]
}

/// Persistent user configuration loaded from `~/.config/drieice/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    /// Search URL template containing `{query}` placeholder.
    pub search_engine_template: String,
    /// Initial URL opened on startup or new tab when desired.
    pub homepage: String,
    /// Maximum number of inactive (warm) background tabs retained in memory.
    pub max_warm_tabs: usize,
    /// Seconds of inactivity before an unpinned background tab is suspended.
    pub idle_suspend_secs: u64,
    /// Whether the WebKit content blocker is enabled by default for new tabs.
    pub blocker_enabled: bool,
    /// Whether to collapse the tab strip when only a single tab is open.
    pub auto_hide_single_tab: bool,
    /// Whether newly opened tabs default to ephemeral (non-persistent) sessions.
    pub ephemeral_by_default: bool,
    /// Editorial theme (`parchment` default or `obsidian` inverted dark).
    pub theme: ThemePreference,
    /// Reading Room bookmarks surfaced on `drieice://newtab`.
    pub bookmarks: Vec<Bookmark>,
    /// `@engine` search bang definitions (overrideable in `config.json`).
    #[serde(default = "default_search_engines")]
    pub search_engines: Vec<SearchEngine>,
    /// Whether to silently check GitHub Releases for updates shortly after launch.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    /// GitHub `owner/repo` slug queried by the built-in self-updater.
    #[serde(default = "default_update_repo")]
    pub update_repo: String,
    /// Whether to restore non-ephemeral tabs (pre-suspended) on startup.
    #[serde(default = "default_true")]
    pub restore_session: bool,
    /// Whether to record non-ephemeral visits into local `~/.config/drieice/history.json`.
    #[serde(default = "default_true")]
    pub record_history: bool,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            search_engine_template: DEFAULT_SEARCH_TEMPLATE.to_string(),
            homepage: DEFAULT_HOMEPAGE.to_string(),
            max_warm_tabs: DEFAULT_MAX_WARM_TABS,
            idle_suspend_secs: DEFAULT_IDLE_SUSPEND_SECS,
            blocker_enabled: true,
            auto_hide_single_tab: true,
            ephemeral_by_default: false,
            theme: ThemePreference::Parchment,
            bookmarks: default_bookmarks(),
            search_engines: default_search_engines(),
            auto_check_updates: true,
            update_repo: default_update_repo(),
            restore_session: true,
            record_history: true,
        }
    }
}

/// Returns the DrieIce configuration directory (`~/.config/drieice`).
pub fn config_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".config").join("drieice")
    } else {
        PathBuf::from(".config").join("drieice")
    }
}

/// Returns the default configuration file path (`~/.config/drieice/config.json`).
pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// Returns the default custom blocklist path (`~/.config/drieice/blocklist.txt`).
pub fn blocklist_path() -> PathBuf {
    config_dir().join("blocklist.txt")
}

impl BrowserConfig {
    /// Loads configuration from `~/.config/drieice/config.json`, falling back to safe defaults.
    pub fn load() -> Self {
        Self::load_from(&config_path())
    }

    /// Loads configuration from `path`, falling back to safe defaults if missing or invalid.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(cfg) => cfg.sanitized(),
            Err(_) => Self::default(),
        }
    }

    /// Saves configuration to `~/.config/drieice/config.json`.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&config_path())
    }

    /// Saves configuration as pretty-printed JSON to `path`, creating parent directories as needed.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }

    /// Normalizes empty/invalid critical fields back to safe defaults and deduplicates search engines.
    pub fn sanitized(mut self) -> Self {
        if self.search_engine_template.trim().is_empty() {
            self.search_engine_template = DEFAULT_SEARCH_TEMPLATE.to_string();
        }
        if self.homepage.trim().is_empty() {
            self.homepage = DEFAULT_HOMEPAGE.to_string();
        }
        if self.idle_suspend_secs == 0 {
            self.idle_suspend_secs = DEFAULT_IDLE_SUSPEND_SECS;
        }
        self.update_repo = self.update_repo.trim().to_string();
        if !crate::core::updater::is_valid_update_repo(&self.update_repo) {
            self.update_repo = default_update_repo();
        }

        let mut seen_triggers = std::collections::HashSet::new();
        self.search_engines.retain_mut(|eng| {
            eng.trigger = eng
                .trigger
                .trim()
                .trim_start_matches('@')
                .to_ascii_lowercase();
            eng.url_template = eng.url_template.trim().to_string();
            if eng.trigger.is_empty() || eng.url_template.is_empty() {
                return false;
            }
            if !seen_triggers.insert(eng.trigger.clone()) {
                return false;
            }

            eng.name = eng.name.trim().to_string();
            if eng.name.is_empty() {
                eng.name = eng.trigger.clone();
            }

            eng.home_url = eng.home_url.trim().to_string();
            if eng.home_url.is_empty() {
                eng.home_url = derive_home_url(&eng.url_template);
            }

            let mut seen_aliases = std::collections::HashSet::new();
            eng.aliases = eng
                .aliases
                .iter()
                .map(|a| a.trim().trim_start_matches('@').to_ascii_lowercase())
                .filter(|a| !a.is_empty() && a != &eng.trigger && seen_aliases.insert(a.clone()))
                .collect();
            true
        });
        self
    }

    /// Toggles a bookmark by URL: removes matching bookmark and returns `false`,
    /// or appends a new `SAVED` bookmark and returns `true`.
    pub fn toggle_bookmark(&mut self, label: String, url: String) -> bool {
        let trimmed_url = url.trim();
        if trimmed_url.is_empty() {
            return false;
        }
        let target_key = normalized_bookmark_url(trimmed_url);

        let before = self.bookmarks.len();
        self.bookmarks
            .retain(|b| normalized_bookmark_url(&b.url) != target_key);
        if self.bookmarks.len() < before {
            return false;
        }

        let clean_label = {
            let trimmed = label.trim();
            if !trimmed.is_empty() {
                trimmed.to_string()
            } else {
                let disp = crate::core::omnibar::display_url(trimmed_url);
                if disp.is_empty() {
                    trimmed_url.to_string()
                } else {
                    disp
                }
            }
        };

        self.bookmarks.push(Bookmark {
            label: clean_label,
            url: trimmed_url.to_string(),
            tag: "SAVED".to_string(),
        });
        true
    }
}

fn derive_home_url(url_template: &str) -> String {
    let sample = url_template.replace("{query}", "test");
    if let Ok(parsed) = url::Url::parse(&sample) {
        if let Some(host) = parsed.host_str() {
            let mut origin = format!("{}://{host}", parsed.scheme());
            if let Some(port) = parsed.port() {
                origin.push(':');
                origin.push_str(&port.to_string());
            }
            origin.push('/');
            return origin;
        }
    }
    DEFAULT_HOMEPAGE.to_string()
}

fn normalized_bookmark_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let mut s = parsed.to_string();
        if parsed.path() == "/" && parsed.query().is_none() && parsed.fragment().is_none() && s.ends_with('/') {
            s.pop();
        }
        s
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "drieice-config-test-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn defaults_match_spec() {
        let cfg = BrowserConfig::default();
        assert_eq!(cfg.search_engine_template, "https://duckduckgo.com/?q={query}");
        assert_eq!(cfg.homepage, "drieice://newtab");
        assert_eq!(cfg.max_warm_tabs, 3);
        assert_eq!(cfg.idle_suspend_secs, 120);
        assert!(cfg.blocker_enabled);
        assert!(cfg.auto_hide_single_tab);
        assert!(!cfg.ephemeral_by_default);
        assert_eq!(cfg.theme, ThemePreference::Parchment);
        assert_eq!(cfg.bookmarks.len(), 6);
        assert_eq!(cfg.bookmarks[0].label, "Hacker News");
        assert_eq!(cfg.bookmarks[5].label, "arXiv");
        assert_eq!(cfg.search_engines.len(), 16);
        assert_eq!(cfg.search_engines[0].trigger, "google");
        assert_eq!(cfg.search_engines[15].trigger, "x");
        assert!(cfg.auto_check_updates);
        assert_eq!(cfg.update_repo, "hsiang086/DrieIce");
        assert!(cfg.restore_session);
        assert!(cfg.record_history);
    }

    #[test]
    fn toggle_bookmark_adds_and_removes_normalized_urls() {
        let mut cfg = BrowserConfig::default();
        let initial_len = cfg.bookmarks.len();

        // Add new bookmark.
        assert!(cfg.toggle_bookmark(
            "Example".to_string(),
            "https://example.com/".to_string()
        ));
        assert_eq!(cfg.bookmarks.len(), initial_len + 1);
        let added = cfg.bookmarks.last().unwrap();
        assert_eq!(added.label, "Example");
        assert_eq!(added.tag, "SAVED");

        // Toggling same URL without trailing slash / different host case removes it.
        assert!(!cfg.toggle_bookmark(
            "Ignored".to_string(),
            "HTTPS://EXAMPLE.COM".to_string()
        ));
        assert_eq!(cfg.bookmarks.len(), initial_len);

        // Empty label falls back to display_url.
        assert!(cfg.toggle_bookmark("   ".to_string(), "https://www.rust-lang.org/".to_string()));
        assert_eq!(cfg.bookmarks.last().unwrap().label, "rust-lang.org");

        // Toggling existing default bookmark (`https://github.com`) with WKWebView trailing slash removes it.
        assert!(!cfg.toggle_bookmark("GitHub".to_string(), "https://github.com/".to_string()));

        // Empty / whitespace URL is safely ignored without mutating bookmarks.
        let before = cfg.bookmarks.len();
        assert!(!cfg.toggle_bookmark("Empty".to_string(), "   ".to_string()));
        assert_eq!(cfg.bookmarks.len(), before);
    }

    #[test]
    fn sanitized_handles_zero_idle_negative_json_and_duplicate_engines() {
        let dir = unique_temp_dir("sanitize-edge");
        fs::create_dir_all(&dir).unwrap();

        // Negative numbers fail JSON deserialization and safely fall back to defaults.
        let neg_path = dir.join("neg.json");
        fs::write(&neg_path, r#"{"idle_suspend_secs": -10, "max_warm_tabs": -1}"#).unwrap();
        assert_eq!(BrowserConfig::load_from(&neg_path), BrowserConfig::default());

        // Zero idle_suspend_secs, leading `@`, duplicates, empty name/home_url get sanitized cleanly.
        let edge_path = dir.join("edge.json");
        fs::write(
            &edge_path,
            r#"{
                "idle_suspend_secs": 0,
                "search_engines": [
                    { "trigger": " @MyEngine ", "aliases": ["@m", "M", "myengine", ""], "name": " ", "url_template": "https://search.example.org/find?q={query}", "home_url": "" },
                    { "trigger": "myengine", "aliases": ["dup"], "name": "Duplicate", "url_template": "https://dup.example.org/?q={query}", "home_url": "https://dup.example.org/" },
                    { "trigger": "   ", "aliases": [], "name": "BadEmptyTrigger", "url_template": "https://bad.example.org/?q={query}", "home_url": "" },
                    { "trigger": "notemplate", "aliases": [], "name": "BadEmptyTemplate", "url_template": "  ", "home_url": "" }
                ]
            }"#,
        )
        .unwrap();

        let loaded = BrowserConfig::load_from(&edge_path);
        assert_eq!(loaded.idle_suspend_secs, DEFAULT_IDLE_SUSPEND_SECS);
        assert_eq!(loaded.search_engines.len(), 1);
        let eng = &loaded.search_engines[0];
        assert_eq!(eng.trigger, "myengine");
        assert_eq!(eng.aliases, vec!["m"]);
        assert_eq!(eng.name, "myengine");
        assert_eq!(eng.home_url, "https://search.example.org/");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_preference_helpers_and_serde() {
        assert_eq!(ThemePreference::default(), ThemePreference::Parchment);
        assert_eq!(ThemePreference::Parchment.as_str(), "parchment");
        assert_eq!(ThemePreference::Obsidian.as_str(), "obsidian");
        assert_eq!(ThemePreference::Parchment.toggled(), ThemePreference::Obsidian);
        assert_eq!(ThemePreference::Obsidian.toggled(), ThemePreference::Parchment);

        assert_eq!(
            serde_json::to_string(&ThemePreference::Parchment).unwrap(),
            "\"parchment\""
        );
        assert_eq!(
            serde_json::from_str::<ThemePreference>("\"obsidian\"").unwrap(),
            ThemePreference::Obsidian
        );
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = unique_temp_dir("roundtrip");
        let path = dir.join("nested").join("config.json");
        let original = BrowserConfig {
            search_engine_template: "https://kagi.com/search?q={query}".to_string(),
            homepage: "about:blank".to_string(),
            max_warm_tabs: 5,
            idle_suspend_secs: 300,
            blocker_enabled: false,
            auto_hide_single_tab: false,
            ephemeral_by_default: true,
            theme: ThemePreference::Obsidian,
            bookmarks: vec![Bookmark {
                label: "Docs".to_string(),
                url: "https://docs.rs".to_string(),
                tag: "MANUAL".to_string(),
            }],
            search_engines: vec![SearchEngine {
                trigger: "custom".to_string(),
                aliases: vec!["c".to_string()],
                name: "Custom".to_string(),
                url_template: "https://custom.example/?q={query}".to_string(),
                home_url: "https://custom.example/".to_string(),
            }],
            auto_check_updates: false,
            update_repo: "custom-org/custom-repo".to_string(),
            restore_session: false,
            record_history: false,
        };

        original.save_to(&path).expect("save should succeed");
        let loaded = BrowserConfig::load_from(&path);
        assert_eq!(loaded, original);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_corrupt_file_returns_defaults() {
        let dir = unique_temp_dir("corrupt");
        let missing = dir.join("does-not-exist.json");
        assert_eq!(BrowserConfig::load_from(&missing), BrowserConfig::default());

        fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.json");
        fs::write(&bad, "{ not valid json").unwrap();
        assert_eq!(BrowserConfig::load_from(&bad), BrowserConfig::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_json_fills_defaults_and_sanitizes_empty_fields() {
        let dir = unique_temp_dir("partial");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        // Backwards-compatible legacy config JSON without `theme` or `bookmarks`.
        fs::write(
            &path,
            r#"{"max_warm_tabs": 2, "search_engine_template": "   ", "homepage": ""}"#,
        )
        .unwrap();

        let loaded = BrowserConfig::load_from(&path);
        assert_eq!(loaded.max_warm_tabs, 2);
        assert_eq!(loaded.idle_suspend_secs, DEFAULT_IDLE_SUSPEND_SECS);
        assert_eq!(loaded.search_engine_template, DEFAULT_SEARCH_TEMPLATE);
        assert_eq!(loaded.homepage, DEFAULT_HOMEPAGE);
        assert!(loaded.blocker_enabled);
        assert_eq!(loaded.theme, ThemePreference::Parchment);
        assert_eq!(loaded.bookmarks, default_bookmarks());
        assert_eq!(loaded.search_engines, default_search_engines());
        assert!(loaded.auto_check_updates);
        assert_eq!(loaded.update_repo, "hsiang086/DrieIce");
        assert!(loaded.restore_session);
        assert!(loaded.record_history);

        let _ = fs::remove_dir_all(&dir);
    }
}
