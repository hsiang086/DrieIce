use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::config::config_dir;
use crate::core::history::atomic_write_json;
use crate::core::tabs::{clamp_split_ratio, TabId, TabRecord};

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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_index: usize,
    pub saved_at_epoch_secs: u64,
    #[serde(default)]
    pub split_companion_index: Option<usize>,
    #[serde(default)]
    pub split_ratio: Option<f64>,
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
        Self::from_tabs_with_split(tabs, active_id, None, None, now_secs)
    }

    /// Captures all non-ephemeral tabs into a `SavedSession`, preserving optional split-view
    /// companion tab index and ratio when both split panes are non-ephemeral and distinct.
    ///
    /// Strictly excludes `is_ephemeral == true` tabs. Returns `None` if no non-ephemeral tabs exist.
    pub fn from_tabs_with_split(
        tabs: &[TabRecord],
        active_id: Option<TabId>,
        split_companion_id: Option<TabId>,
        split_ratio: Option<f64>,
        now_secs: u64,
    ) -> Option<Self> {
        let mut saved_tabs = Vec::with_capacity(tabs.len());
        let mut active_index: Option<usize> = None;
        let mut active_orig_pos: Option<usize> = None;
        let mut companion_index: Option<usize> = None;

        for (orig_idx, tab) in tabs.iter().enumerate() {
            if Some(tab.id) == active_id {
                active_orig_pos = Some(orig_idx);
            }
            if tab.is_ephemeral {
                continue;
            }
            let saved_idx = saved_tabs.len();
            if Some(tab.id) == active_id {
                active_index = Some(saved_idx);
            }
            if split_companion_id == Some(tab.id) {
                companion_index = Some(saved_idx);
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

        // Keep split state only when both the active tab and companion tab survived filtering
        // as distinct non-ephemeral tabs.
        let (resolved_companion, resolved_ratio) = match (active_index, companion_index) {
            (Some(act), Some(comp)) if comp != act => {
                (Some(comp), split_ratio.map(clamp_split_ratio))
            }
            _ => (None, None),
        };

        Some(Self {
            tabs: saved_tabs,
            active_index: resolved_active,
            saved_at_epoch_secs: now_secs,
            split_companion_index: resolved_companion,
            split_ratio: resolved_ratio,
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
        if let Some(comp_idx) = session.split_companion_index {
            let clamped = comp_idx.min(session.tabs.len() - 1);
            if clamped == session.active_index {
                session.split_companion_index = None;
                session.split_ratio = None;
            } else {
                session.split_companion_index = Some(clamped);
                session.split_ratio = session.split_ratio.map(clamp_split_ratio);
            }
        } else {
            session.split_ratio = None;
        }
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
            split_companion_index: None,
            split_ratio: None,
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

    #[test]
    fn from_tabs_with_split_remaps_indices_and_excludes_ephemeral_companions() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(4, 120, true);
        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let priv_tab = mgr.open_tab_at("https://secret.com", true, false, t0);
        let b = mgr.open_tab_at("https://b.com", false, true, t0);
        let c = mgr.open_tab_at("https://c.com", false, false, t0);

        // Regular active (b -> idx 1) + regular companion (c -> idx 2), ratio clamped.
        let session = SavedSession::from_tabs_with_split(
            mgr.tabs(),
            Some(b),
            Some(c),
            Some(0.95),
            1000,
        )
        .unwrap();
        assert_eq!(session.tabs.len(), 3);
        assert_eq!(session.active_index, 1);
        assert_eq!(session.split_companion_index, Some(2));
        assert!((session.split_ratio.unwrap() - 0.75).abs() < f64::EPSILON);

        // Ephemeral companion is strictly excluded -> split dropped.
        let dropped_comp = SavedSession::from_tabs_with_split(
            mgr.tabs(),
            Some(a),
            Some(priv_tab),
            Some(0.6),
            1001,
        )
        .unwrap();
        assert_eq!(dropped_comp.active_index, 0);
        assert_eq!(dropped_comp.split_companion_index, None);
        assert_eq!(dropped_comp.split_ratio, None);

        // Ephemeral active tab -> active remapped, split dropped.
        let dropped_active = SavedSession::from_tabs_with_split(
            mgr.tabs(),
            Some(priv_tab),
            Some(b),
            Some(0.5),
            1002,
        )
        .unwrap();
        assert_eq!(dropped_active.split_companion_index, None);
        assert_eq!(dropped_active.split_ratio, None);
    }

    #[test]
    fn load_from_handles_legacy_json_and_clamps_split_fields() {
        let path = unique_temp_path("legacy-and-split");
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        // Legacy session.json without split_companion_index / split_ratio loads cleanly.
        fs::write(
            &path,
            r#"{
                "tabs": [
                    { "url": "https://one.example", "title": "One", "is_pinned": false, "is_shield_enabled": true },
                    { "url": "https://two.example", "title": "Two", "is_pinned": false, "is_shield_enabled": true }
                ],
                "active_index": 0,
                "saved_at_epoch_secs": 123
            }"#,
        )
        .unwrap();
        let legacy = SavedSession::load_from(&path).expect("legacy JSON should load");
        assert_eq!(legacy.active_index, 0);
        assert_eq!(legacy.split_companion_index, None);
        assert_eq!(legacy.split_ratio, None);

        // Out-of-bounds companion index and ratio are clamped cleanly on load.
        fs::write(
            &path,
            r#"{
                "tabs": [
                    { "url": "https://one.example", "title": "One", "is_pinned": false, "is_shield_enabled": true },
                    { "url": "https://two.example", "title": "Two", "is_pinned": false, "is_shield_enabled": true },
                    { "url": "https://three.example", "title": "Three", "is_pinned": false, "is_shield_enabled": true }
                ],
                "active_index": 0,
                "saved_at_epoch_secs": 456,
                "split_companion_index": 42,
                "split_ratio": 0.05
            }"#,
        )
        .unwrap();
        let clamped = SavedSession::load_from(&path).expect("clamped split JSON should load");
        assert_eq!(clamped.active_index, 0);
        assert_eq!(clamped.split_companion_index, Some(2));
        assert!((clamped.split_ratio.unwrap() - 0.25).abs() < f64::EPSILON);

        // Companion collapsing onto active_index clears split state cleanly.
        fs::write(
            &path,
            r#"{
                "tabs": [
                    { "url": "https://one.example", "title": "One", "is_pinned": false, "is_shield_enabled": true }
                ],
                "active_index": 0,
                "saved_at_epoch_secs": 789,
                "split_companion_index": 0,
                "split_ratio": 0.5
            }"#,
        )
        .unwrap();
        let collapsed = SavedSession::load_from(&path).expect("single-tab session should load");
        assert_eq!(collapsed.split_companion_index, None);
        assert_eq!(collapsed.split_ratio, None);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
