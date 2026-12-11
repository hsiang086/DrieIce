use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DEFAULT_SEARCH_TEMPLATE: &str = "https://duckduckgo.com/?q={query}";
pub const DEFAULT_HOMEPAGE: &str = "drieice://newtab";
pub const DEFAULT_MAX_WARM_TABS: usize = 3;
pub const DEFAULT_IDLE_SUSPEND_SECS: u64 = 120;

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

    /// Normalizes empty critical strings back to safe defaults.
    pub fn sanitized(mut self) -> Self {
        if self.search_engine_template.trim().is_empty() {
            self.search_engine_template = DEFAULT_SEARCH_TEMPLATE.to_string();
        }
        if self.homepage.trim().is_empty() {
            self.homepage = DEFAULT_HOMEPAGE.to_string();
        }
        self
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

        let _ = fs::remove_dir_all(&dir);
    }
}
