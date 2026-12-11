use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::config::config_dir;
use crate::core::history::atomic_write_json;
use crate::core::tabs::{TabId, TabRecord};

/// Serializable metadata for a single non-ephemeral tab in a saved session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub is_pinned: bool,
    pub is_shield_enabled: bool,
}

/// Crash-safe persisted browser session (`~/.config/drieice/session.json`).
///
/// Restored tabs other than `active_index` are hydrated lazily (`Suspended`), keeping startup instant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_index: usize,
    pub saved_at_epoch_secs: u64,
}

/// Returns the default session file path (`~/.config/drieice/session.json`).
pub fn session_path() -> PathBuf {
    config_dir().join("session.json")
}

impl SavedSession {
    /// Captures all non-ephemeral tabs into a `SavedSession`, remapping `active_index`.
    ///
    /// Strictly excludes `is_ephemeral == true` tabs. Returns `None` if no non-ephemeral tabs exist.
    pub fn from_tabs(
        tabs: &[TabRecord],
        active_id: Option<TabId>,
        now_secs: u64,
    ) -> Option<Self> {
        let mut saved_tabs = Vec::with_capacity(tabs.len());
        let mut active_index: Option<usize> = None;
        let mut active_orig_pos: Option<usize> = None;

        for (orig_idx, tab) in tabs.iter().enumerate() {
            if Some(tab.id) == active_id {
                active_orig_pos = Some(orig_idx);
            }
            if tab.is_ephemeral {
                continue;
            }
            if Some(tab.id) == active_id {
                active_index = Some(saved_tabs.len());
            }
            saved_tabs.push(SavedTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                is_pinned: tab.is_pinned,
                is_shield_enabled: tab.is_shield_enabled,
            });
        }

        if saved_tabs.is_empty() {
            return None;
        }

        let resolved_active = match active_index {
            Some(idx) => idx,
            None => {
                // Active tab was ephemeral (or None); pick nearest surviving non-ephemeral tab.
                let before_count = active_orig_pos
                    .map(|pos| tabs[..pos].iter().filter(|t| !t.is_ephemeral).count())
                    .unwrap_or(0);
                before_count.min(saved_tabs.len() - 1)
            }
        };

        Some(Self {
            tabs: saved_tabs,
            active_index: resolved_active,
            saved_at_epoch_secs: now_secs,
        })
    }

    /// Loads saved session from `~/.config/drieice/session.json`.
    pub fn load() -> Option<Self> {
        Self::load_from(&session_path())
    }

    /// Loads saved session from `path`, returning `None` if missing, corrupt, or empty.
    pub fn load_from(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;
        let mut session = serde_json::from_str::<Self>(&raw).ok()?;
        if session.tabs.is_empty() {
            return None;
        }
        session.active_index = session.active_index.min(session.tabs.len() - 1);
        Some(session)
    }

    /// Atomically saves this session to `~/.config/drieice/session.json`.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&session_path())
    }

    /// Atomically saves this session to `path` via `.tmp` + `rename`.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        atomic_write_json(path, self)
    }

    /// Removes `~/.config/drieice/session.json` if it exists.
    pub fn clear() -> io::Result<()> {
        Self::clear_at(&session_path())
    }

    /// Removes the session file at `path` if it exists.
    pub fn clear_at(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tabs::TabManager;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    fn unique_temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("drieice-session-test-{label}-{}-{nanos}", std::process::id()))
            .join("session.json")
    }

    #[test]
    fn strictly_excludes_ephemeral_tabs_and_remaps_active_index() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);

        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let priv_tab = mgr.open_tab_at("https://secret.example", true, true, t0);
        let b = mgr.open_tab_at("https://b.com", false, true, t0);
        mgr.toggle_pin(a);
        mgr.toggle_shield(b);

        // Active is regular tab `b` (orig idx 2, surviving idx 1).
        let session = SavedSession::from_tabs(mgr.tabs(), mgr.active_id(), 1_700_000_000).unwrap();
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.active_index, 1);
        assert_eq!(session.tabs[0].url, "https://a.com");
        assert!(session.tabs[0].is_pinned);
        assert!(session.tabs[0].is_shield_enabled);
        assert_eq!(session.tabs[1].url, "https://b.com");
        assert!(!session.tabs[1].is_pinned);
        assert!(!session.tabs[1].is_shield_enabled);

        // When active tab is ephemeral, active_index remaps cleanly to nearest surviving tab.
        mgr.activate_tab_at(priv_tab, t0);
        let session_priv_active =
            SavedSession::from_tabs(mgr.tabs(), mgr.active_id(), 1_700_000_001).unwrap();
        assert_eq!(session_priv_active.tabs.len(), 2);
        assert!(session_priv_active.active_index < session_priv_active.tabs.len());
        assert!(session_priv_active
            .tabs
            .iter()
            .all(|t| t.url != "https://secret.example"));
    }

    #[test]
    fn returns_none_when_only_ephemeral_tabs_open() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);
        mgr.open_tab_at("https://private-only.example", true, true, t0);

        assert!(SavedSession::from_tabs(mgr.tabs(), mgr.active_id(), 100).is_none());
    }

    #[test]
    fn save_load_clamps_active_index_and_clear_works() {
        let path = unique_temp_path("roundtrip");
        let session = SavedSession {
            tabs: vec![
                SavedTab {
                    url: "https://one.example".to_string(),
                    title: "One".to_string(),
                    is_pinned: true,
                    is_shield_enabled: true,
                },
                SavedTab {
                    url: "https://two.example".to_string(),
                    title: "Two".to_string(),
                    is_pinned: false,
                    is_shield_enabled: false,
                },
            ],
            active_index: 99, // intentionally out-of-bounds to verify clamping on load
            saved_at_epoch_secs: 42,
        };

        session.save_to(&path).expect("save should succeed");
        let loaded = SavedSession::load_from(&path).expect("load should succeed");
        assert_eq!(loaded.tabs.len(), 2);
        assert_eq!(loaded.active_index, 1);
        assert_eq!(loaded.saved_at_epoch_secs, 42);

        SavedSession::clear_at(&path).expect("clear should succeed");
        assert!(SavedSession::load_from(&path).is_none());
        // Second clear is idempotent.
        SavedSession::clear_at(&path).expect("idempotent clear should succeed");

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
