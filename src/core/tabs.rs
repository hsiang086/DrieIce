use std::fmt;
use std::time::{Duration, Instant};

use crate::core::config::BrowserConfig;

const MAX_CLOSED_STACK: usize = 50;

/// Unique monotonic identifier for an open browser tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

impl fmt::Display for TabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tab-{}", self.0)
    }
}

/// Memory/activity lifecycle state of a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLifecycle {
    /// Currently visible and focused in the browser window.
    Active,
    /// Background tab whose `WKWebView` is still alive in memory.
    Warm,
    /// Background tab whose `WKWebView` has been torn down (retaining snapshot state).
    Suspended,
}

/// Pure-Rust metadata record for a browser tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabRecord {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub is_ephemeral: bool,
    pub is_pinned: bool,
    pub is_shield_enabled: bool,
    pub last_active_at: Instant,
    pub lifecycle: TabLifecycle,
}

/// Snapshot of a recently closed non-ephemeral tab for `Cmd+Shift+T` reopening.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ClosedTab {
    title: String,
    url: String,
    is_pinned: bool,
    is_shield_enabled: bool,
    index: usize,
}

/// Pure-Rust tab model with LRU + idle suspension evaluation and reopen history.
#[derive(Debug)]
pub struct TabManager {
    tabs: Vec<TabRecord>,
    active_id: Option<TabId>,
    closed_stack: Vec<ClosedTab>,
    next_id: u64,
    max_warm_tabs: usize,
    idle_suspend_secs: u64,
    default_shield_enabled: bool,
}

impl TabManager {
    /// Creates a new empty `TabManager` with explicit suspension limits.
    pub fn new(
        max_warm_tabs: usize,
        idle_suspend_secs: u64,
        default_shield_enabled: bool,
    ) -> Self {
        Self {
            tabs: Vec::new(),
            active_id: None,
            closed_stack: Vec::new(),
            next_id: 1,
            max_warm_tabs,
            idle_suspend_secs,
            default_shield_enabled,
        }
    }

    /// Creates a new `TabManager` configured from a `BrowserConfig`.
    pub fn from_config(config: &BrowserConfig) -> Self {
        Self::new(
            config.max_warm_tabs,
            config.idle_suspend_secs,
            config.blocker_enabled,
        )
    }

    /// Updates suspension limits at runtime.
    pub fn set_limits(&mut self, max_warm_tabs: usize, idle_suspend_secs: u64) {
        self.max_warm_tabs = max_warm_tabs;
        self.idle_suspend_secs = idle_suspend_secs;
    }

    /// Returns all open tabs in strip order.
    pub fn tabs(&self) -> &[TabRecord] {
        &self.tabs
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active_id
    }

    pub fn active_tab(&self) -> Option<&TabRecord> {
        let id = self.active_id?;
        self.get(id)
    }

    pub fn get(&self, id: TabId) -> Option<&TabRecord> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn suspended_count(&self) -> usize {
        self.tabs
            .iter()
            .filter(|t| t.lifecycle == TabLifecycle::Suspended)
            .count()
    }

    pub fn warm_count(&self) -> usize {
        self.tabs
            .iter()
            .filter(|t| t.lifecycle == TabLifecycle::Warm)
            .count()
    }

    pub fn closed_count(&self) -> usize {
        self.closed_stack.len()
    }

    /// Opens a new tab at `Instant::now()`.
    pub fn open_tab(
        &mut self,
        url: impl Into<String>,
        is_ephemeral: bool,
        activate: bool,
    ) -> TabId {
        self.open_tab_at(url, is_ephemeral, activate, Instant::now())
    }

    /// Opens a new tab with an explicit timestamp (useful for deterministic tests).
    pub fn open_tab_at(
        &mut self,
        url: impl Into<String>,
        is_ephemeral: bool,
        activate: bool,
        now: Instant,
    ) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;

        let should_activate = activate || self.active_id.is_none();
        if should_activate {
            self.demote_active_to_warm(now);
        }

        let url_str = url.into();
        let title = default_title_for_url(&url_str);
        let record = TabRecord {
            id,
            title,
            url: url_str,
            is_ephemeral,
            is_pinned: false,
            is_shield_enabled: self.default_shield_enabled,
            last_active_at: now,
            lifecycle: if should_activate {
                TabLifecycle::Active
            } else {
                TabLifecycle::Warm
            },
        };

        self.tabs.push(record);
        if should_activate {
            self.active_id = Some(id);
        }
        id
    }

    /// Closes the tab with `id`, pushing non-ephemeral tabs onto `closed_stack`.
    /// Returns the removed `TabRecord` if found.
    pub fn close_tab(&mut self, id: TabId) -> Option<TabRecord> {
        self.close_tab_at(id, Instant::now())
    }

    /// Closes the tab with `id` at an explicit timestamp.
    pub fn close_tab_at(&mut self, id: TabId, now: Instant) -> Option<TabRecord> {
        let idx = self.index_of(id)?;
        let record = self.tabs.remove(idx);

        // Private/ephemeral tabs are intentionally never saved to reopen history.
        if !record.is_ephemeral {
            if self.closed_stack.len() >= MAX_CLOSED_STACK {
                self.closed_stack.remove(0);
            }
            self.closed_stack.push(ClosedTab {
                title: record.title.clone(),
                url: record.url.clone(),
                is_pinned: record.is_pinned,
                is_shield_enabled: record.is_shield_enabled,
                index: idx,
            });
        }

        if self.active_id == Some(id) {
            if self.tabs.is_empty() {
                self.active_id = None;
            } else {
                let next_idx = idx.min(self.tabs.len() - 1);
                let next = &mut self.tabs[next_idx];
                next.lifecycle = TabLifecycle::Active;
                next.last_active_at = now;
                self.active_id = Some(next.id);
            }
        }

        Some(record)
    }

    /// Reopens the most recently closed non-ephemeral tab (`Cmd+Shift+T`) and activates it.
    pub fn reopen_closed_tab(&mut self) -> Option<TabId> {
        self.reopen_closed_tab_at(Instant::now())
    }

    /// Reopens the most recently closed non-ephemeral tab at an explicit timestamp.
    pub fn reopen_closed_tab_at(&mut self, now: Instant) -> Option<TabId> {
        let closed = self.closed_stack.pop()?;
        let id = TabId(self.next_id);
        self.next_id += 1;

        self.demote_active_to_warm(now);

        let insert_idx = closed.index.min(self.tabs.len());
        let record = TabRecord {
            id,
            title: closed.title,
            url: closed.url,
            is_ephemeral: false,
            is_pinned: closed.is_pinned,
            is_shield_enabled: closed.is_shield_enabled,
            last_active_at: now,
            lifecycle: TabLifecycle::Active,
        };
        self.tabs.insert(insert_idx, record);
        self.active_id = Some(id);
        Some(id)
    }

    /// Activates `id` and returns its previous `TabLifecycle` (so the UI knows if it was `Suspended`).
    pub fn activate_tab(&mut self, id: TabId) -> Option<TabLifecycle> {
        self.activate_tab_at(id, Instant::now())
    }

    /// Activates `id` at an explicit timestamp, returning its previous `TabLifecycle`.
    pub fn activate_tab_at(&mut self, id: TabId, now: Instant) -> Option<TabLifecycle> {
        let idx = self.index_of(id)?;
        if self.active_id == Some(id) {
            self.tabs[idx].last_active_at = now;
            return Some(TabLifecycle::Active);
        }

        self.demote_active_to_warm(now);

        let target = &mut self.tabs[idx];
        let prev = target.lifecycle;
        target.lifecycle = TabLifecycle::Active;
        target.last_active_at = now;
        self.active_id = Some(id);
        Some(prev)
    }

    /// Cycles relative to the active tab (`+1` next, `-1` prev) with wraparound.
    pub fn cycle_tab(&mut self, delta: isize) -> Option<TabId> {
        self.cycle_tab_at(delta, Instant::now())
    }

    /// Cycles relative to the active tab at an explicit timestamp.
    pub fn cycle_tab_at(&mut self, delta: isize, now: Instant) -> Option<TabId> {
        let len = self.tabs.len();
        if len == 0 {
            return None;
        }
        let current_idx = self
            .active_id
            .and_then(|id| self.index_of(id))
            .unwrap_or(0) as isize;
        let next_idx = (current_idx + delta).rem_euclid(len as isize) as usize;
        let next_id = self.tabs[next_idx].id;
        self.activate_tab_at(next_id, now);
        Some(next_id)
    }

    /// Switches to the 0-based tab index if in bounds.
    pub fn switch_to_index(&mut self, index: usize) -> Option<TabId> {
        self.switch_to_index_at(index, Instant::now())
    }

    /// Switches to the 0-based tab index at an explicit timestamp.
    pub fn switch_to_index_at(&mut self, index: usize, now: Instant) -> Option<TabId> {
        let id = self.tabs.get(index)?.id;
        self.activate_tab_at(id, now);
        Some(id)
    }

    /// Switches to the last tab (convenience helper for `Cmd+9`).
    pub fn switch_to_last(&mut self) -> Option<TabId> {
        let last_idx = self.tabs.len().checked_sub(1)?;
        self.switch_to_index(last_idx)
    }

    /// Toggles pinned status for `id`, returning the new `is_pinned` value.
    pub fn toggle_pin(&mut self, id: TabId) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.is_pinned = !tab.is_pinned;
        Some(tab.is_pinned)
    }

    /// Toggles content-blocker shield status for `id`, returning the new `is_shield_enabled` value.
    pub fn toggle_shield(&mut self, id: TabId) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.is_shield_enabled = !tab.is_shield_enabled;
        Some(tab.is_shield_enabled)
    }

    /// Updates a tab's title and/or URL metadata. Returns `true` if the tab exists.
    pub fn update_metadata(
        &mut self,
        id: TabId,
        title: Option<String>,
        url: Option<String>,
    ) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if let Some(new_url) = url {
            tab.url = new_url;
        }
        if let Some(new_title) = title {
            let trimmed = new_title.trim();
            if !trimmed.is_empty() {
                tab.title = trimmed.to_string();
            } else {
                tab.title = default_title_for_url(&tab.url);
            }
        }
        true
    }

    /// Marks an inactive tab as `TabLifecycle::Suspended`.
    /// Returns `false` if the tab does not exist or is currently `Active`.
    pub fn mark_suspended(&mut self, id: TabId) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if tab.lifecycle == TabLifecycle::Active || self.active_id == Some(id) {
            return false;
        }
        tab.lifecycle = TabLifecycle::Suspended;
        true
    }

    /// Immediately marks all eligible inactive warm tabs (non-Active, non-pinned) as `Suspended`
    /// and returns their `TabId`s so the platform layer can snapshot & tear down their WebViews.
    pub fn suspend_all_inactive(&mut self) -> Vec<TabId> {
        let active = self.active_id;
        let mut suspended = Vec::new();
        for tab in &mut self.tabs {
            if tab.lifecycle == TabLifecycle::Warm
                && Some(tab.id) != active
                && !tab.is_pinned
            {
                tab.lifecycle = TabLifecycle::Suspended;
                suspended.push(tab.id);
            }
        }
        suspended
    }

    /// Evaluates which currently `Warm` tabs should be suspended at `now` according to both
    /// `idle_suspend_secs` and `max_warm_tabs` (LRU), always exempting `Active` and pinned tabs.
    ///
    /// Does not mutate tab states; callers should snapshot/teardown each returned `TabId` and
    /// then call `mark_suspended(id)`.
    pub fn evaluate_suspensions(&self, now: Instant) -> Vec<TabId> {
        let active = self.active_id;
        let idle_limit = Duration::from_secs(self.idle_suspend_secs);

        // Count pinned warm tabs (exempt from eviction, still count toward total warm budget).
        let pinned_warm_count = self
            .tabs
            .iter()
            .filter(|t| t.lifecycle == TabLifecycle::Warm && Some(t.id) != active && t.is_pinned)
            .count();

        // Collect evictable warm tabs ordered oldest (LRU) first, tie-broken by TabId.
        let mut candidates: Vec<&TabRecord> = self
            .tabs
            .iter()
            .filter(|t| t.lifecycle == TabLifecycle::Warm && Some(t.id) != active && !t.is_pinned)
            .collect();
        candidates.sort_by_key(|t| (t.last_active_at, t.id));

        let mut to_suspend = Vec::new();
        let mut remaining_evictable = Vec::new();

        // Pass 1: idle timeout eviction.
        for tab in candidates {
            let idle = now.saturating_duration_since(tab.last_active_at);
            if idle >= idle_limit {
                to_suspend.push(tab.id);
            } else {
                remaining_evictable.push(tab);
            }
        }

        // Pass 2: max_warm_tabs LRU cap.
        let total_warm = pinned_warm_count + remaining_evictable.len();
        if total_warm > self.max_warm_tabs {
            let excess = total_warm - self.max_warm_tabs;
            for tab in remaining_evictable.into_iter().take(excess) {
                to_suspend.push(tab.id);
            }
        }

        to_suspend
    }

    fn demote_active_to_warm(&mut self, now: Instant) {
        if let Some(prev_id) = self.active_id {
            if let Some(prev) = self.tabs.iter_mut().find(|t| t.id == prev_id) {
                if prev.lifecycle == TabLifecycle::Active {
                    prev.lifecycle = TabLifecycle::Warm;
                    prev.last_active_at = now;
                }
            }
        }
    }
}

fn default_title_for_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return "New Tab".to_string();
    }
    let display = crate::core::omnibar::display_url(trimmed);
    if display.is_empty() {
        "New Tab".to_string()
    } else {
        display
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_activate_cycle_and_switch() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);

        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let b = mgr.open_tab_at("https://b.com", false, false, t0 + Duration::from_secs(1));
        let c = mgr.open_tab_at("https://c.com", false, true, t0 + Duration::from_secs(2));

        assert_eq!(mgr.len(), 3);
        assert_eq!(mgr.active_id(), Some(c));
        assert_eq!(mgr.get(a).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(c).unwrap().lifecycle, TabLifecycle::Active);

        // Cycle forward wraps to first tab.
        assert_eq!(mgr.cycle_tab_at(1, t0 + Duration::from_secs(3)), Some(a));
        // Cycle backward wraps to last tab.
        assert_eq!(mgr.cycle_tab_at(-1, t0 + Duration::from_secs(4)), Some(c));

        // Direct 0-based index switch.
        assert_eq!(mgr.switch_to_index_at(1, t0 + Duration::from_secs(5)), Some(b));
        assert_eq!(mgr.switch_to_index_at(99, t0 + Duration::from_secs(6)), None);
        assert_eq!(mgr.switch_to_last(), Some(c));
    }

    #[test]
    fn close_and_reopen_stack_skips_ephemeral_tabs() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);

        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let priv_tab = mgr.open_tab_at("https://secret.com", true, true, t0 + Duration::from_secs(1));
        let b = mgr.open_tab_at("https://b.com", false, true, t0 + Duration::from_secs(2));
        mgr.update_metadata(b, Some("Site B".to_string()), None);

        // Close private tab: should NOT enter closed_stack.
        let closed_priv = mgr.close_tab_at(priv_tab, t0 + Duration::from_secs(3)).unwrap();
        assert!(closed_priv.is_ephemeral);
        assert_eq!(mgr.closed_count(), 0);

        // Close regular tab B: enters closed_stack, active falls back to A.
        let closed_b = mgr.close_tab_at(b, t0 + Duration::from_secs(4)).unwrap();
        assert_eq!(closed_b.title, "Site B");
        assert_eq!(mgr.active_id(), Some(a));
        assert_eq!(mgr.closed_count(), 1);

        // Reopen closed tab restores URL & title and activates it.
        let reopened = mgr.reopen_closed_tab_at(t0 + Duration::from_secs(5)).unwrap();
        assert_ne!(reopened, b);
        assert_eq!(mgr.active_id(), Some(reopened));
        let rec = mgr.get(reopened).unwrap();
        assert_eq!(rec.url, "https://b.com");
        assert_eq!(rec.title, "Site B");
        assert!(!rec.is_ephemeral);
        assert_eq!(mgr.closed_count(), 0);
        assert_eq!(mgr.reopen_closed_tab_at(t0 + Duration::from_secs(6)), None);
    }

    #[test]
    fn evaluate_suspensions_enforces_lru_idle_and_pinned_exemption() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(2, 60, true);

        let t1 = mgr.open_tab_at("https://one.com", false, true, t0);
        let t2 = mgr.open_tab_at("https://two.com", false, true, t0 + Duration::from_secs(10));
        let t3 = mgr.open_tab_at("https://three.com", false, true, t0 + Duration::from_secs(20));
        let t4 = mgr.open_tab_at("https://four.com", false, true, t0 + Duration::from_secs(30));

        // Active is t4. Warm tabs: t1 (last_active t0+10), t2 (t0+20), t3 (t0+30).
        // With max_warm_tabs = 2, at t0+35 (none idle yet), oldest t1 should be evicted by LRU.
        let due = mgr.evaluate_suspensions(t0 + Duration::from_secs(35));
        assert_eq!(due, vec![t1]);

        // Pin t1: now t1 is exempt, so t2 (next oldest) is evicted instead!
        assert_eq!(mgr.toggle_pin(t1), Some(true));
        let due_pinned = mgr.evaluate_suspensions(t0 + Duration::from_secs(35));
        assert_eq!(due_pinned, vec![t2]);

        // Advance past idle timeout (t0 + 100s): t2 & t3 are idle, t1 is pinned (exempt), t4 is Active (exempt).
        let due_idle = mgr.evaluate_suspensions(t0 + Duration::from_secs(100));
        assert_eq!(due_idle, vec![t2, t3]);

        // Mark suspended & verify Active cannot be marked suspended.
        assert!(!mgr.mark_suspended(t4));
        assert!(mgr.mark_suspended(t2));
        assert!(mgr.mark_suspended(t3));
        assert_eq!(mgr.suspended_count(), 2);

        // Activating a suspended tab reports previous lifecycle = Suspended so caller rehydrates.
        assert_eq!(
            mgr.activate_tab_at(t2, t0 + Duration::from_secs(105)),
            Some(TabLifecycle::Suspended)
        );
        assert_eq!(mgr.get(t2).unwrap().lifecycle, TabLifecycle::Active);
    }

    #[test]
    fn suspend_all_inactive_and_toggle_shield() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(10, 600, true);

        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let b = mgr.open_tab_at("https://b.com", false, true, t0 + Duration::from_secs(1));
        let c = mgr.open_tab_at("https://c.com", false, true, t0 + Duration::from_secs(2));

        mgr.toggle_pin(a);
        assert_eq!(mgr.toggle_shield(c), Some(false));
        assert_eq!(mgr.toggle_shield(c), Some(true));

        // Active is c, pinned is a, warm unpinned is b.
        let suspended = mgr.suspend_all_inactive();
        assert_eq!(suspended, vec![b]);
        assert_eq!(mgr.get(a).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Suspended);
        assert_eq!(mgr.get(c).unwrap().lifecycle, TabLifecycle::Active);
    }

    #[test]
    fn edge_cases_zero_warm_cap_closed_stack_overflow_suspended_neighbor_and_pinned_reopen() {
        let t0 = Instant::now();
        // Empty manager cycle/switch safety.
        let mut mgr = TabManager::new(0, 120, true);
        assert_eq!(mgr.cycle_tab_at(1, t0), None);
        assert_eq!(mgr.cycle_tab_at(-1, t0), None);
        assert_eq!(mgr.switch_to_index_at(0, t0), None);
        assert_eq!(mgr.switch_to_last(), None);

        // Single tab cycle stays on that tab.
        let only = mgr.open_tab_at("https://only.com", false, true, t0);
        assert_eq!(mgr.cycle_tab_at(1, t0 + Duration::from_secs(1)), Some(only));
        assert_eq!(mgr.cycle_tab_at(-1, t0 + Duration::from_secs(2)), Some(only));

        // max_warm_tabs == 0 immediately marks all unpinned warm tabs for eviction, exempting pinned & active.
        let t2 = mgr.open_tab_at("https://two.com", false, true, t0 + Duration::from_secs(3));
        let t3 = mgr.open_tab_at("https://three.com", false, true, t0 + Duration::from_secs(4));
        mgr.toggle_pin(only);
        let due = mgr.evaluate_suspensions(t0 + Duration::from_secs(5));
        assert_eq!(due, vec![t2]);
        assert!(mgr.mark_suspended(t2));

        // Suspend all inactive, then close active tab when remaining neighbor is suspended -> promotes cleanly.
        mgr.toggle_pin(only); // unpin `only` so all inactive can suspend
        let extra = mgr.suspend_all_inactive();
        assert_eq!(extra, vec![only]);
        assert_eq!(mgr.get(only).unwrap().lifecycle, TabLifecycle::Suspended);
        assert_eq!(mgr.get(t2).unwrap().lifecycle, TabLifecycle::Suspended);
        let closed_active = mgr.close_tab_at(t3, t0 + Duration::from_secs(6)).unwrap();
        assert_eq!(closed_active.id, t3);
        assert_eq!(mgr.active_id(), Some(t2));
        assert_eq!(mgr.get(t2).unwrap().lifecycle, TabLifecycle::Active);

        // Closing a pinned tab and reopening preserves `is_pinned`.
        mgr.toggle_pin(t2);
        mgr.close_tab_at(t2, t0 + Duration::from_secs(7));
        let reopened_pinned = mgr.reopen_closed_tab_at(t0 + Duration::from_secs(8)).unwrap();
        assert!(mgr.get(reopened_pinned).unwrap().is_pinned);

        // Overflowing closed_stack beyond MAX_CLOSED_STACK (50) retains only the 50 newest entries.
        let mut stack_mgr = TabManager::new(3, 120, true);
        for i in 0..(MAX_CLOSED_STACK + 5) {
            let id = stack_mgr.open_tab_at(format!("https://site{i}.com"), false, true, t0);
            stack_mgr.close_tab_at(id, t0);
        }
        assert_eq!(stack_mgr.closed_count(), MAX_CLOSED_STACK);
        let newest = stack_mgr.reopen_closed_tab_at(t0).unwrap();
        assert_eq!(
            stack_mgr.get(newest).unwrap().url,
            format!("https://site{}.com", MAX_CLOSED_STACK + 4)
        );
    }
}
