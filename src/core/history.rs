use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

use crate::core::config::config_dir;
use crate::core::omnibar::display_url;

/// Maximum number of unique URLs retained in local browsing history.
pub const MAX_HISTORY_ENTRIES: usize = 5_000;

/// Single locally recorded browsing history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visit_count: u64,
    pub last_visited_epoch_secs: u64,
}

/// Strictly local, zero-SQLite browsing history store (`~/.config/drieice/history.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryStore {
    #[serde(default)]
    entries: Vec<HistoryEntry>,
}

/// Returns the default local history file path (`~/.config/drieice/history.json`).
pub fn history_path() -> PathBuf {
    config_dir().join("history.json")
}

/// Current UNIX timestamp in whole seconds.
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl HistoryStore {
    /// Loads history from `~/.config/drieice/history.json`, returning an empty store if missing/corrupt.
    pub fn load() -> Self {
        Self::load_from(&history_path())
    }

    /// Loads history from `path`, falling back to an empty store on missing or corrupt JSON.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
            return Self::default();
        };
        store.entries.retain(|e| is_recordable_url(&e.url));
        store.trim_to_cap();
        store
    }

    /// Atomically saves history to `~/.config/drieice/history.json`.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&history_path())
    }

    /// Atomically saves history to `path` via a sibling `.tmp` file + `rename`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        atomic_write_json(path, self)
    }

    /// Records a visit to `url`, returning `true` if recorded or `false` if skipped.
    ///
    /// Strictly skips blank, `drieice://`, `about:`, `data:`, `javascript:`, `blob:`,
    /// and non-web/non-file schemes. Normalizes root trailing slashes and trims to `MAX_HISTORY_ENTRIES`.
    pub fn record_visit(&mut self, url: &str, title: &str, now_secs: u64) -> bool {
        let Some(norm_url) = normalize_history_url(url) else {
            return false;
        };

        let trimmed_title = title.trim();
        let fallback_title = || {
            let disp = display_url(&norm_url);
            if disp.is_empty() {
                norm_url.clone()
            } else {
                disp
            }
        };

        if let Some(existing) = self.entries.iter_mut().find(|e| e.url == norm_url) {
            existing.visit_count = existing.visit_count.saturating_add(1);
            existing.last_visited_epoch_secs = existing.last_visited_epoch_secs.max(now_secs);
            if !trimmed_title.is_empty() {
                existing.title = trimmed_title.to_string();
            } else if existing.title.trim().is_empty() {
                existing.title = fallback_title();
            }
        } else {
            let clean_title = if !trimmed_title.is_empty() {
                trimmed_title.to_string()
            } else {
                fallback_title()
            };
            self.entries.push(HistoryEntry {
                url: norm_url,
                title: clean_title,
                visit_count: 1,
                last_visited_epoch_secs: now_secs,
            });
        }

        self.trim_to_cap();
        true
    }

    /// Searches history case-insensitively with frecency + prefix host/URL ranking.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&HistoryEntry> {
        if limit == 0 || self.entries.is_empty() {
            return Vec::new();
        }
        let trimmed = query.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            return self.recent(limit);
        }

        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        let newest_ts = self
            .entries
            .iter()
            .map(|e| e.last_visited_epoch_secs)
            .max()
            .unwrap_or(0);

        let mut scored: Vec<(u64, &HistoryEntry)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let url_lower = entry.url.to_ascii_lowercase();
                let display_lower = display_url(&entry.url).to_ascii_lowercase();
                let title_lower = entry.title.to_ascii_lowercase();
                let host_lower = Url::parse(&entry.url)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                    .unwrap_or_default();
                let host_no_www = host_lower.strip_prefix("www.").unwrap_or(&host_lower);

                // Every query token must match somewhere in URL, display URL, or title.
                if !tokens.iter().all(|tok| {
                    url_lower.contains(tok)
                        || display_lower.contains(tok)
                        || title_lower.contains(tok)
                }) {
                    return None;
                }

                let mut score = frecency_score(entry, newest_ts);

                // Prioritize exact/prefix host & URL matches for instant omnibar completion.
                if host_no_www == trimmed || host_lower == trimmed {
                    score = score.saturating_add(20_000);
                } else if host_no_www.starts_with(&trimmed) || host_lower.starts_with(&trimmed) {
                    score = score.saturating_add(14_000);
                } else if display_lower.starts_with(&trimmed) || url_lower.starts_with(&trimmed) {
                    score = score.saturating_add(10_000);
                } else if title_lower.starts_with(&trimmed) {
                    score = score.saturating_add(6_000);
                } else if host_no_www.contains(&trimmed) {
                    score = score.saturating_add(3_000);
                }

                Some((score, entry))
            })
            .collect();

        scored.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then_with(|| b.last_visited_epoch_secs.cmp(&a.last_visited_epoch_secs))
                .then_with(|| b.visit_count.cmp(&a.visit_count))
                .then_with(|| a.url.cmp(&b.url))
        });

        scored.into_iter().take(limit).map(|(_, e)| e).collect()
    }

    /// Returns up to `limit` most recently visited entries (newest first).
    pub fn recent(&self, limit: usize) -> Vec<&HistoryEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let mut refs: Vec<&HistoryEntry> = self.entries.iter().collect();
        refs.sort_by(|a, b| {
            b.last_visited_epoch_secs
                .cmp(&a.last_visited_epoch_secs)
                .then_with(|| b.visit_count.cmp(&a.visit_count))
                .then_with(|| a.url.cmp(&b.url))
        });
        refs.truncate(limit);
        refs
    }

    /// Removes a specific URL (normalized) from history, returning `true` if removed.
    pub fn remove_url(&mut self, url: &str) -> bool {
        let target = normalize_history_url(url).unwrap_or_else(|| url.trim().to_string());
        let before = self.entries.len();
        self.entries.retain(|e| e.url != target);
        self.entries.len() < before
    }

    /// Clears all locally stored history entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn trim_to_cap(&mut self) {
        if self.entries.len() <= MAX_HISTORY_ENTRIES {
            return;
        }
        let newest_ts = self
            .entries
            .iter()
            .map(|e| e.last_visited_epoch_secs)
            .max()
            .unwrap_or(0);
        self.entries.sort_by(|a, b| {
            frecency_score(b, newest_ts)
                .cmp(&frecency_score(a, newest_ts))
                .then_with(|| b.last_visited_epoch_secs.cmp(&a.last_visited_epoch_secs))
                .then_with(|| b.visit_count.cmp(&a.visit_count))
        });
        self.entries.truncate(MAX_HISTORY_ENTRIES);
    }
}

fn frecency_score(entry: &HistoryEntry, reference_ts: u64) -> u64 {
    let age_secs = reference_ts.saturating_sub(entry.last_visited_epoch_secs);
    let recency_weight = if age_secs <= 3_600 {
        400
    } else if age_secs <= 86_400 {
        250
    } else if age_secs <= 7 * 86_400 {
        120
    } else if age_secs <= 30 * 86_400 {
        50
    } else {
        15
    };
    let freq_bonus = entry.visit_count.min(500).saturating_mul(20);
    recency_weight + freq_bonus
}

fn is_recordable_url(raw: &str) -> bool {
    normalize_history_url(raw).is_some()
}

fn normalize_history_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https" | "file") {
        return None;
    }
    let mut s = parsed.to_string();
    if parsed.path() == "/"
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        && s.ends_with('/')
    {
        s.pop();
    }
    Some(s)
}

pub(crate) fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("drieice"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, json)?;
    fs::rename(&tmp_path, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp_path);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("drieice-history-test-{label}-{}-{nanos}", std::process::id()))
            .join("history.json")
    }

    #[test]
    fn skips_internal_and_non_web_schemes_and_normalizes_root_slash() {
        let mut store = HistoryStore::default();
        assert!(!store.record_visit("", "Blank", 100));
        assert!(!store.record_visit("about:blank", "Blank", 100));
        assert!(!store.record_visit("drieice://newtab", "New Tab", 100));
        assert!(!store.record_visit("drieice://system", "System", 100));
        assert!(!store.record_visit("data:text/html,hi", "Data", 100));
        assert!(!store.record_visit("javascript:alert(1)", "JS", 100));
        assert!(!store.record_visit("blob:https://example.com/123", "Blob", 100));
        assert!(store.is_empty());

        // Trailing slash on root URL deduplicates cleanly and increments visit_count.
        assert!(store.record_visit("https://github.com/", "GitHub", 100));
        assert!(store.record_visit("HTTPS://GITHUB.COM", "GitHub · Code", 200));
        assert_eq!(store.len(), 1);
        let recent = store.recent(5);
        assert_eq!(recent[0].url, "https://github.com");
        assert_eq!(recent[0].title, "GitHub · Code");
        assert_eq!(recent[0].visit_count, 2);
        assert_eq!(recent[0].last_visited_epoch_secs, 200);
    }

    #[test]
    fn search_prioritizes_prefix_host_and_frecency() {
        let mut store = HistoryStore::default();
        // Low-frequency substring match in path.
        store.record_visit("https://news.ycombinator.com/item?id=rust", "Rust thread", 1_000);
        // High-frequency prefix host match.
        for i in 0..5 {
            store.record_visit("https://rust-lang.org", "Rust Programming Language", 1_000 + i);
        }
        // Prefix host match with lower visit count.
        store.record_visit("https://rustacean.net", "Ferris", 1_000);

        let hits = store.search("rust", 5);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].url, "https://rust-lang.org");
        assert_eq!(hits[1].url, "https://rustacean.net");
        assert_eq!(hits[2].url, "https://news.ycombinator.com/item?id=rust");

        // Multi-word search across URL + title.
        let multi = store.search("rust thread", 5);
        assert_eq!(multi.len(), 1);
        assert_eq!(multi[0].url, "https://news.ycombinator.com/item?id=rust");
    }

    #[test]
    fn atomic_save_load_remove_clear_and_cap() {
        let path = unique_temp_path("roundtrip");
        let mut store = HistoryStore::default();
        store.record_visit("https://docs.rs/objc2", "objc2 - Rust", 500);
        store.record_visit("https://crates.io/", "crates.io", 600);
        store.save_to(&path).expect("atomic save should succeed");

        let mut loaded = HistoryStore::load_from(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.recent(1)[0].url, "https://crates.io");

        assert!(loaded.remove_url("https://crates.io/"));
        assert_eq!(loaded.len(), 1);
        assert!(!loaded.remove_url("https://nonexistent.example"));

        loaded.clear();
        assert!(loaded.is_empty());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn enforces_max_history_cap() {
        let mut store = HistoryStore::default();
        for i in 0..(MAX_HISTORY_ENTRIES + 25) {
            store.record_visit(
                &format!("https://site{i}.example.com"),
                &format!("Site {i}"),
                10_000 + i as u64,
            );
        }
        assert_eq!(store.len(), MAX_HISTORY_ENTRIES);
        // Most recent entry must survive trimming.
        assert_eq!(
            store.recent(1)[0].url,
            format!("https://site{}.example.com", MAX_HISTORY_ENTRIES + 24)
        );
    }
}
