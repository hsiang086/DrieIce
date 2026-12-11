use std::fmt;
use std::time::{Duration, Instant};

use crate::core::config::BrowserConfig;

const MAX_CLOSED_STACK: usize = 50;

/// Minimum allowed primary-pane width ratio in Dual-Folio Split View.
pub const MIN_SPLIT_RATIO: f64 = 0.25;
/// Maximum allowed primary-pane width ratio in Dual-Folio Split View.
pub const MAX_SPLIT_RATIO: f64 = 0.75;
/// Default balanced width ratio in Dual-Folio Split View.
pub const DEFAULT_SPLIT_RATIO: f64 = 0.5;

/// Clamps a split-view ratio to `0.25..=0.75`, falling back to `0.5` for non-finite values.
pub fn clamp_split_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        DEFAULT_SPLIT_RATIO
    }
}

/// Which pane of a dual-folio split view holds focus or owns a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitPane {
    Left,
    Right,
}

/// Active dual-folio side-by-side split view state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitViewState {
    pub left_id: TabId,
    pub right_id: TabId,
    pub focused_pane: SplitPane,
    pub ratio: f64,
}

impl SplitViewState {
    /// Returns the `TabId` of the currently focused split pane.
    pub fn focused_tab_id(&self) -> TabId {
        match self.focused_pane {
            SplitPane::Left => self.left_id,
            SplitPane::Right => self.right_id,
        }
    }

    /// Returns the `TabId` of the unfocused companion split pane.
    pub fn companion_tab_id(&self) -> TabId {
        match self.focused_pane {
            SplitPane::Left => self.right_id,
            SplitPane::Right => self.left_id,
        }
    }

    /// Returns which pane displays `id`, if any.
    pub fn pane_for(&self, id: TabId) -> Option<SplitPane> {
        if self.left_id == id {
            Some(SplitPane::Left)
        } else if self.right_id == id {
            Some(SplitPane::Right)
        } else {
            None
        }
    }

    /// Returns the opposite pane of `pane`.
    pub fn other_pane(pane: SplitPane) -> SplitPane {
        match pane {
            SplitPane::Left => SplitPane::Right,
            SplitPane::Right => SplitPane::Left,
        }
    }
}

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
    pub is_playing_media: bool,
    pub is_muted: bool,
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
    split: Option<SplitViewState>,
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
            split: None,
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

    /// Updates the default content-blocker shield state applied to newly opened tabs.
    pub fn set_default_shield_enabled(&mut self, enabled: bool) {
        self.default_shield_enabled = enabled;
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

    pub fn split_state(&self) -> Option<SplitViewState> {
        self.split
    }

    /// Returns `true` if `id` is currently visible in the viewport (either the active tab
    /// or either pane of an active split view).
    pub fn is_visible_tab(&self, id: TabId) -> bool {
        if let Some(split) = self.split {
            split.pane_for(id).is_some()
        } else {
            self.active_id == Some(id)
        }
    }

    /// Enters Dual-Folio Split View with `left_id` and `right_id` at `Instant::now()`.
    ///
    /// Returns `false` if `left_id == right_id` or either tab does not exist.
    pub fn enter_split(&mut self, left_id: TabId, right_id: TabId, focused: SplitPane) -> bool {
        self.enter_split_at(left_id, right_id, focused, Instant::now())
    }

    /// Enters Dual-Folio Split View at an explicit timestamp.
    pub fn enter_split_at(
        &mut self,
        left_id: TabId,
        right_id: TabId,
        focused: SplitPane,
        now: Instant,
    ) -> bool {
        if left_id == right_id {
            return false;
        }
        if self.index_of(left_id).is_none() || self.index_of(right_id).is_none() {
            return false;
        }

        // Demote any currently active tabs that will not remain visible in the split.
        for tab in &mut self.tabs {
            if tab.lifecycle == TabLifecycle::Active && tab.id != left_id && tab.id != right_id {
                tab.lifecycle = TabLifecycle::Warm;
                tab.last_active_at = now;
            }
        }

        // Promote both split panes to Active so neither can be suspended while visible.
        for tab in &mut self.tabs {
            if tab.id == left_id || tab.id == right_id {
                tab.lifecycle = TabLifecycle::Active;
                tab.last_active_at = now;
            }
        }

        let ratio = self
            .split
            .map(|s| clamp_split_ratio(s.ratio))
            .unwrap_or(DEFAULT_SPLIT_RATIO);
        let state = SplitViewState {
            left_id,
            right_id,
            focused_pane: focused,
            ratio,
        };
        self.split = Some(state);
        self.active_id = Some(state.focused_tab_id());
        true
    }

    /// Exits Dual-Folio Split View at `Instant::now()`, returning the demoted companion `TabId`.
    pub fn exit_split(&mut self) -> Option<TabId> {
        self.exit_split_at(Instant::now())
    }

    /// Exits Dual-Folio Split View at an explicit timestamp, returning the demoted companion `TabId`.
    pub fn exit_split_at(&mut self, now: Instant) -> Option<TabId> {
        let split = self.split.take()?;
        let focused_id = split.focused_tab_id();
        let companion_id = split.companion_tab_id();

        if let Some(companion) = self.tabs.iter_mut().find(|t| t.id == companion_id) {
            if companion.lifecycle == TabLifecycle::Active {
                companion.lifecycle = TabLifecycle::Warm;
                companion.last_active_at = now;
            }
        }
        if let Some(focused) = self.tabs.iter_mut().find(|t| t.id == focused_id) {
            focused.lifecycle = TabLifecycle::Active;
            focused.last_active_at = now;
        }
        self.active_id = Some(focused_id);
        Some(companion_id)
    }

    /// Focuses `pane` in an active split view at `Instant::now()`, returning its `TabId`.
    pub fn focus_split_pane(&mut self, pane: SplitPane) -> Option<TabId> {
        self.focus_split_pane_at(pane, Instant::now())
    }

    /// Focuses `pane` in an active split view at an explicit timestamp, returning its `TabId`.
    pub fn focus_split_pane_at(&mut self, pane: SplitPane, now: Instant) -> Option<TabId> {
        let split = self.split.as_mut()?;
        split.focused_pane = pane;
        let focused_id = split.focused_tab_id();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == focused_id) {
            tab.lifecycle = TabLifecycle::Active;
            tab.last_active_at = now;
        }
        self.active_id = Some(focused_id);
        Some(focused_id)
    }

    /// Switches focus to the opposite split pane at `Instant::now()`, returning its `TabId`.
    pub fn switch_split_pane(&mut self) -> Option<TabId> {
        self.switch_split_pane_at(Instant::now())
    }

    /// Switches focus to the opposite split pane at an explicit timestamp, returning its `TabId`.
    pub fn switch_split_pane_at(&mut self, now: Instant) -> Option<TabId> {
        let target = SplitViewState::other_pane(self.split?.focused_pane);
        self.focus_split_pane_at(target, now)
    }

    /// Updates the split-view divider ratio, clamped to `0.25..=0.75`.
    pub fn set_split_ratio(&mut self, ratio: f64) {
        if let Some(split) = self.split.as_mut() {
            split.ratio = clamp_split_ratio(ratio);
        }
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
            is_playing_media: false,
            is_muted: false,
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
            if let Some(split) = self.split.as_mut() {
                match split.focused_pane {
                    SplitPane::Left => split.left_id = id,
                    SplitPane::Right => split.right_id = id,
                }
            }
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

        if let Some(split) = self.split {
            if let Some(closed_pane) = split.pane_for(id) {
                self.split = None;
                let survivor_id = match closed_pane {
                    SplitPane::Left => split.right_id,
                    SplitPane::Right => split.left_id,
                };
                if let Some(survivor) = self.tabs.iter_mut().find(|t| t.id == survivor_id) {
                    survivor.lifecycle = TabLifecycle::Active;
                    survivor.last_active_at = now;
                    self.active_id = Some(survivor_id);
                } else if self.tabs.is_empty() {
                    self.active_id = None;
                } else {
                    let next_idx = idx.min(self.tabs.len() - 1);
                    let next = &mut self.tabs[next_idx];
                    next.lifecycle = TabLifecycle::Active;
                    next.last_active_at = now;
                    self.active_id = Some(next.id);
                }
            }
        } else if self.active_id == Some(id) {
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
            is_playing_media: false,
            is_muted: false,
            last_active_at: now,
            lifecycle: TabLifecycle::Active,
        };
        self.tabs.insert(insert_idx, record);
        self.active_id = Some(id);
        if let Some(split) = self.split.as_mut() {
            match split.focused_pane {
                SplitPane::Left => split.left_id = id,
                SplitPane::Right => split.right_id = id,
            }
        }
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

        if let Some(mut split) = self.split {
            if let Some(pane) = split.pane_for(id) {
                split.focused_pane = pane;
                self.split = Some(split);
                self.tabs[idx].lifecycle = TabLifecycle::Active;
                self.tabs[idx].last_active_at = now;
                self.active_id = Some(id);
                return Some(TabLifecycle::Active);
            }

            // Third tab replaces the currently focused split pane.
            self.demote_active_to_warm(now);
            match split.focused_pane {
                SplitPane::Left => split.left_id = id,
                SplitPane::Right => split.right_id = id,
            }
            self.split = Some(split);

            let target = &mut self.tabs[idx];
            let prev = target.lifecycle;
            target.lifecycle = TabLifecycle::Active;
            target.last_active_at = now;
            self.active_id = Some(id);
            return Some(prev);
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

    /// Updates active media playback state for `id`, returning `Some(changed)` if found.
    pub fn set_media_playing(&mut self, id: TabId, playing: bool) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        let changed = tab.is_playing_media != playing;
        tab.is_playing_media = playing;
        Some(changed)
    }

    /// Toggles mute state for `id`, returning the new `is_muted` value.
    pub fn toggle_mute(&mut self, id: TabId) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.is_muted = !tab.is_muted;
        Some(tab.is_muted)
    }

    /// Explicitly sets mute state for `id`, returning `Some(changed)` if found.
    pub fn set_muted(&mut self, id: TabId, muted: bool) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        let changed = tab.is_muted != muted;
        tab.is_muted = muted;
        Some(changed)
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

    /// Marks an eligible inactive tab as `TabLifecycle::Suspended`.
    ///
    /// Returns `false` if the tab does not exist, is currently visible (`is_visible_tab`),
    /// is `Active`, is pinned, or is playing unmuted media.
    pub fn mark_suspended(&mut self, id: TabId) -> bool {
        if self.is_visible_tab(id) {
            return false;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if tab.lifecycle == TabLifecycle::Active
            || tab.is_pinned
            || (tab.is_playing_media && !tab.is_muted)
        {
            return false;
        }
        tab.lifecycle = TabLifecycle::Suspended;
        true
    }

    /// Immediately marks all eligible inactive warm tabs (non-visible, non-pinned,
    /// non-audible) as `Suspended` and returns their `TabId`s so the platform layer
    /// can snapshot & tear down their WebViews.
    pub fn suspend_all_inactive(&mut self) -> Vec<TabId> {
        let visible = self.visible_tab_ids();
        let mut suspended = Vec::new();
        for tab in &mut self.tabs {
            let is_visible = visible.0 == Some(tab.id) || visible.1 == Some(tab.id);
            let is_audible = tab.is_playing_media && !tab.is_muted;
            if tab.lifecycle == TabLifecycle::Warm && !is_visible && !tab.is_pinned && !is_audible {
                tab.lifecycle = TabLifecycle::Suspended;
                suspended.push(tab.id);
            }
        }
        suspended
    }

    /// Evaluates which currently `Warm` tabs should be suspended at `now` according to both
    /// `idle_suspend_secs` and `max_warm_tabs` (LRU), always exempting visible tabs, pinned tabs,
    /// and tabs playing unmuted media (`is_playing_media && !is_muted`).
    ///
    /// Does not mutate tab states; callers should snapshot/teardown each returned `TabId` and
    /// then call `mark_suspended(id)`.
    pub fn evaluate_suspensions(&self, now: Instant) -> Vec<TabId> {
        let idle_limit = Duration::from_secs(self.idle_suspend_secs);
        let is_exempt = |t: &TabRecord| t.is_pinned || (t.is_playing_media && !t.is_muted);

        // Count exempt warm tabs (pinned or audible: exempt from eviction, still count toward warm budget).
        let exempt_warm_count = self
            .tabs
            .iter()
            .filter(|t| {
                t.lifecycle == TabLifecycle::Warm
                    && !self.is_visible_tab(t.id)
                    && is_exempt(t)
            })
            .count();

        // Collect evictable warm tabs ordered oldest (LRU) first, tie-broken by TabId.
        let mut candidates: Vec<&TabRecord> = self
            .tabs
            .iter()
            .filter(|t| {
                t.lifecycle == TabLifecycle::Warm
                    && !self.is_visible_tab(t.id)
                    && !is_exempt(t)
            })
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
        let total_warm = exempt_warm_count + remaining_evictable.len();
        if total_warm > self.max_warm_tabs {
            let excess = total_warm - self.max_warm_tabs;
            for tab in remaining_evictable.into_iter().take(excess) {
                to_suspend.push(tab.id);
            }
        }

        to_suspend
    }

    fn visible_tab_ids(&self) -> (Option<TabId>, Option<TabId>) {
        if let Some(split) = self.split {
            (Some(split.left_id), Some(split.right_id))
        } else {
            (self.active_id, None)
        }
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

    #[test]
    fn split_view_state_helpers_and_ratio_clamping() {
        let s = SplitViewState {
            left_id: TabId(1),
            right_id: TabId(2),
            focused_pane: SplitPane::Left,
            ratio: DEFAULT_SPLIT_RATIO,
        };
        assert_eq!(s.focused_tab_id(), TabId(1));
        assert_eq!(s.companion_tab_id(), TabId(2));
        assert_eq!(s.pane_for(TabId(1)), Some(SplitPane::Left));
        assert_eq!(s.pane_for(TabId(2)), Some(SplitPane::Right));
        assert_eq!(s.pane_for(TabId(3)), None);
        assert_eq!(SplitViewState::other_pane(SplitPane::Left), SplitPane::Right);
        assert_eq!(SplitViewState::other_pane(SplitPane::Right), SplitPane::Left);

        let s_right = SplitViewState {
            focused_pane: SplitPane::Right,
            ..s
        };
        assert_eq!(s_right.focused_tab_id(), TabId(2));
        assert_eq!(s_right.companion_tab_id(), TabId(1));

        assert!((clamp_split_ratio(0.1) - MIN_SPLIT_RATIO).abs() < f64::EPSILON);
        assert!((clamp_split_ratio(0.9) - MAX_SPLIT_RATIO).abs() < f64::EPSILON);
        assert!((clamp_split_ratio(0.62) - 0.62).abs() < f64::EPSILON);
        assert!((clamp_split_ratio(f64::NAN) - DEFAULT_SPLIT_RATIO).abs() < f64::EPSILON);
        assert!((clamp_split_ratio(f64::INFINITY) - DEFAULT_SPLIT_RATIO).abs() < f64::EPSILON);
    }

    #[test]
    fn split_enter_focus_switch_ratio_and_exit_invariants() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);
        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let b = mgr.open_tab_at("https://b.com", false, true, t0 + Duration::from_secs(1));
        let c = mgr.open_tab_at("https://c.com", false, true, t0 + Duration::from_secs(2));

        // Reject invalid split attempts.
        assert!(!mgr.enter_split_at(a, a, SplitPane::Left, t0 + Duration::from_secs(3)));
        assert!(!mgr.enter_split_at(a, TabId(999), SplitPane::Left, t0 + Duration::from_secs(3)));
        assert!(mgr.split_state().is_none());
        assert_eq!(mgr.exit_split_at(t0 + Duration::from_secs(3)), None);
        assert_eq!(mgr.switch_split_pane_at(t0 + Duration::from_secs(3)), None);

        // Enter split with A (left, focused) and B (right); previous active C demotes to Warm.
        assert!(mgr.enter_split_at(a, b, SplitPane::Left, t0 + Duration::from_secs(4)));
        let split = mgr.split_state().unwrap();
        assert_eq!(split.left_id, a);
        assert_eq!(split.right_id, b);
        assert_eq!(split.focused_pane, SplitPane::Left);
        assert!((split.ratio - DEFAULT_SPLIT_RATIO).abs() < f64::EPSILON);
        assert_eq!(mgr.active_id(), Some(a));
        assert!(mgr.is_visible_tab(a));
        assert!(mgr.is_visible_tab(b));
        assert!(!mgr.is_visible_tab(c));
        assert_eq!(mgr.get(a).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(c).unwrap().lifecycle, TabLifecycle::Warm);

        // Ratio clamping via set_split_ratio.
        mgr.set_split_ratio(0.1);
        assert!((mgr.split_state().unwrap().ratio - 0.25).abs() < f64::EPSILON);
        mgr.set_split_ratio(0.95);
        assert!((mgr.split_state().unwrap().ratio - 0.75).abs() < f64::EPSILON);
        mgr.set_split_ratio(0.6);
        assert!((mgr.split_state().unwrap().ratio - 0.6).abs() < f64::EPSILON);

        // Switch & focus panes.
        assert_eq!(mgr.switch_split_pane_at(t0 + Duration::from_secs(5)), Some(b));
        assert_eq!(mgr.active_id(), Some(b));
        assert_eq!(mgr.split_state().unwrap().focused_pane, SplitPane::Right);

        assert_eq!(
            mgr.focus_split_pane_at(SplitPane::Left, t0 + Duration::from_secs(6)),
            Some(a)
        );
        assert_eq!(mgr.active_id(), Some(a));

        // Exit split demotes companion (B) to Warm and keeps focused (A) Active.
        assert_eq!(mgr.exit_split_at(t0 + Duration::from_secs(7)), Some(b));
        assert!(mgr.split_state().is_none());
        assert_eq!(mgr.active_id(), Some(a));
        assert!(mgr.is_visible_tab(a));
        assert!(!mgr.is_visible_tab(b));
        assert_eq!(mgr.get(a).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Warm);
    }

    #[test]
    fn split_aware_open_activate_close_and_reopen() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(5, 120, true);
        let a = mgr.open_tab_at("https://a.com", false, true, t0);
        let b = mgr.open_tab_at("https://b.com", false, true, t0 + Duration::from_secs(1));
        let c = mgr.open_tab_at("https://c.com", false, true, t0 + Duration::from_secs(2));
        assert!(mgr.enter_split_at(a, b, SplitPane::Left, t0 + Duration::from_secs(3)));

        // Background open (activate=false) leaves split untouched.
        let bg = mgr.open_tab_at("https://bg.com", false, false, t0 + Duration::from_secs(4));
        assert_eq!(mgr.split_state().unwrap().left_id, a);
        assert_eq!(mgr.split_state().unwrap().right_id, b);
        assert_eq!(mgr.get(bg).unwrap().lifecycle, TabLifecycle::Warm);

        // Foreground open (activate=true) replaces focused (Left) pane and demotes A to Warm.
        let d = mgr.open_tab_at("https://d.com", false, true, t0 + Duration::from_secs(5));
        assert_eq!(mgr.split_state().unwrap().left_id, d);
        assert_eq!(mgr.split_state().unwrap().right_id, b);
        assert_eq!(mgr.active_id(), Some(d));
        assert_eq!(mgr.get(a).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(d).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Active);

        // Activating unfocused split pane B flips focused_pane and returns Active.
        assert_eq!(
            mgr.activate_tab_at(b, t0 + Duration::from_secs(6)),
            Some(TabLifecycle::Active)
        );
        assert_eq!(mgr.split_state().unwrap().focused_pane, SplitPane::Right);
        assert_eq!(mgr.active_id(), Some(b));

        // Activating a suspended third tab C replaces focused (Right) pane and returns Suspended.
        assert!(mgr.mark_suspended(c));
        assert_eq!(
            mgr.activate_tab_at(c, t0 + Duration::from_secs(7)),
            Some(TabLifecycle::Suspended)
        );
        assert_eq!(mgr.split_state().unwrap().left_id, d);
        assert_eq!(mgr.split_state().unwrap().right_id, c);
        assert_eq!(mgr.active_id(), Some(c));
        assert_eq!(mgr.get(b).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(c).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(d).unwrap().lifecycle, TabLifecycle::Active);

        // Closing a background tab preserves split.
        assert!(mgr.close_tab_at(bg, t0 + Duration::from_secs(8)).is_some());
        assert_eq!(mgr.split_state().unwrap().left_id, d);
        assert_eq!(mgr.split_state().unwrap().right_id, c);

        // Reopening a closed tab while split replaces focused (Right) pane with reopened tab.
        let reopened = mgr.reopen_closed_tab_at(t0 + Duration::from_secs(9)).unwrap();
        assert_eq!(mgr.split_state().unwrap().left_id, d);
        assert_eq!(mgr.split_state().unwrap().right_id, reopened);
        assert_eq!(mgr.active_id(), Some(reopened));
        assert_eq!(mgr.get(c).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(d).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(reopened).unwrap().lifecycle, TabLifecycle::Active);

        // Closing focused split pane exits split cleanly and keeps surviving pane (D) as sole active.
        assert!(mgr.close_tab_at(reopened, t0 + Duration::from_secs(10)).is_some());
        assert!(mgr.split_state().is_none());
        assert_eq!(mgr.active_id(), Some(d));
        assert_eq!(mgr.get(d).unwrap().lifecycle, TabLifecycle::Active);

        // Re-enter split and close unfocused companion pane: exits split, keeps focused active.
        assert!(mgr.enter_split_at(d, a, SplitPane::Left, t0 + Duration::from_secs(11)));
        assert!(mgr.close_tab_at(a, t0 + Duration::from_secs(12)).is_some());
        assert!(mgr.split_state().is_none());
        assert_eq!(mgr.active_id(), Some(d));
        assert_eq!(mgr.get(d).unwrap().lifecycle, TabLifecycle::Active);
    }

    #[test]
    fn suspension_exempts_split_panes_pinned_and_unmuted_media() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(1, 60, true);
        let split_left = mgr.open_tab_at("https://left.com", false, true, t0);
        let split_right = mgr.open_tab_at("https://right.com", false, true, t0 + Duration::from_secs(1));
        let media_tab = mgr.open_tab_at("https://music.com", false, true, t0 + Duration::from_secs(2));
        let pinned_tab = mgr.open_tab_at("https://pinned.com", false, true, t0 + Duration::from_secs(3));
        let normal_tab = mgr.open_tab_at("https://normal.com", false, true, t0 + Duration::from_secs(4));

        assert!(mgr.enter_split_at(split_left, split_right, SplitPane::Left, t0 + Duration::from_secs(5)));
        assert_eq!(mgr.toggle_pin(pinned_tab), Some(true));
        assert_eq!(mgr.set_media_playing(media_tab, true), Some(true));
        assert_eq!(mgr.set_media_playing(media_tab, true), Some(false));
        assert_eq!(mgr.set_media_playing(TabId(999), true), None);

        // At idle timeout, ONLY normal_tab is eligible; split panes, pinned, and audible media are exempt.
        let due = mgr.evaluate_suspensions(t0 + Duration::from_secs(200));
        assert_eq!(due, vec![normal_tab]);

        // Direct mark_suspended also refuses split panes, pinned, and unmuted playing media.
        assert!(!mgr.mark_suspended(split_left));
        assert!(!mgr.mark_suspended(split_right));
        assert!(!mgr.mark_suspended(pinned_tab));
        assert!(!mgr.mark_suspended(media_tab));
        assert!(mgr.mark_suspended(normal_tab));

        // Re-activate normal_tab as warm via a quick split exit/enter? Just open another warm tab.
        let normal2 = mgr.open_tab_at("https://normal2.com", false, false, t0 + Duration::from_secs(6));
        assert_eq!(mgr.suspend_all_inactive(), vec![normal2]);
        assert_eq!(mgr.get(media_tab).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(pinned_tab).unwrap().lifecycle, TabLifecycle::Warm);
        assert_eq!(mgr.get(split_left).unwrap().lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.get(split_right).unwrap().lifecycle, TabLifecycle::Active);

        // Muting the media tab removes its audible exemption.
        assert_eq!(mgr.toggle_mute(media_tab), Some(true));
        assert_eq!(mgr.set_muted(media_tab, true), Some(false));
        assert_eq!(mgr.set_muted(TabId(999), false), None);
        assert_eq!(
            mgr.evaluate_suspensions(t0 + Duration::from_secs(200)),
            vec![media_tab]
        );
        assert!(mgr.mark_suspended(media_tab));
        assert_eq!(mgr.get(media_tab).unwrap().lifecycle, TabLifecycle::Suspended);
    }

    #[test]
    fn set_default_shield_enabled_updates_new_tabs_only() {
        let t0 = Instant::now();
        let mut mgr = TabManager::new(3, 120, true);
        let first = mgr.open_tab_at("https://first.example", false, true, t0);
        assert!(mgr.get(first).unwrap().is_shield_enabled);

        mgr.set_default_shield_enabled(false);
        let second = mgr.open_tab_at("https://second.example", false, true, t0);
        assert!(mgr.get(first).unwrap().is_shield_enabled);
        assert!(!mgr.get(second).unwrap().is_shield_enabled);

        mgr.set_default_shield_enabled(true);
        let third = mgr.open_tab_at("https://third.example", false, true, t0);
        assert!(!mgr.get(second).unwrap().is_shield_enabled);
        assert!(mgr.get(third).unwrap().is_shield_enabled);
    }
}
