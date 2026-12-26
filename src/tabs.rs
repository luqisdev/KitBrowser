use std::collections::VecDeque;

use crate::session::is_valid_restorable_http_url;
use crate::url::fallback_title_for_url;

pub type TabId = u64;

/// Maximum number of history entries retained per tab so heavy browsing sessions have strictly bounded memory.
pub const MAX_TAB_HISTORY_ENTRIES: usize = 64;
/// Maximum byte length of a URL or title stored in a history entry.
pub const MAX_HISTORY_URL_BYTES: usize = 4096;
pub const MAX_HISTORY_TITLE_BYTES: usize = 512;

/// Maximum number of recently closed tabs retained in memory for `Ctrl+Shift+T`.
pub const MAX_RECENTLY_CLOSED_TABS: usize = 16;
/// Maximum total metadata memory budget (in bytes) across all retained recently closed tabs (`256 KiB`).
pub const MAX_RECENTLY_CLOSED_TOTAL_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabVisualState {
    BlankNewTab,
    Settings,
    Loading,
    Ready,
    Error(String),
}

/// Top-level scroll coordinates saved in memory for a tab, scoped to its last committed top-level URL.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedScrollPosition {
    pub committed_url: String,
    pub scroll_x: f64,
    pub scroll_y: f64,
}

/// In-memory HTML5 video playback checkpoint scoped to a tab's committed top-level URL and media identity.
/// Not persisted to disk; cleared on explicit reload, navigation to a different page, or tab closure.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedMediaCheckpoint {
    pub committed_url: String,
    pub media_key: String,
    pub current_time: f64,
    pub was_playing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub scroll_x: f64,
    pub scroll_y: f64,
    /// True when the entry resulted from a non-idempotent request (e.g., HTTP POST)
    /// that cannot safely be replayed from a URL alone after controller recreation.
    pub non_reconstructible_post: bool,
}

impl HistoryEntry {
    pub fn new(url: String, title: String, non_reconstructible_post: bool) -> Self {
        let mut bounded_url = url;
        if bounded_url.len() > MAX_HISTORY_URL_BYTES {
            bounded_url.truncate(MAX_HISTORY_URL_BYTES);
        }
        let mut bounded_title = if title.is_empty() {
            fallback_title_for_url(&bounded_url)
        } else {
            title
        };
        if bounded_title.len() > MAX_HISTORY_TITLE_BYTES {
            bounded_title.truncate(MAX_HISTORY_TITLE_BYTES);
        }
        Self {
            url: bounded_url,
            title: bounded_title,
            scroll_x: 0.0,
            scroll_y: 0.0,
            non_reconstructible_post,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationIntent {
    /// Ordinary forward navigation (omnibox, link click, new tab URL).
    Normal { started_from_url: Option<usize> },
    /// Reactivating a parked tab or reloading the current entry in place.
    ReloadOrReactivate { target_index: Option<usize> },
    /// Traversing to an existing history entry via Back or Forward.
    HistoryTraversal { target_index: usize },
}

#[derive(Debug, Clone)]
pub struct TabNavigationHistory {
    entries: VecDeque<HistoryEntry>,
    current_index: Option<usize>,
    max_entries: usize,
    active_intent: NavigationIntent,
    active_epoch_committed: bool,
    pending_non_idempotent_post: bool,
}

impl TabNavigationHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            current_index: None,
            max_entries: max_entries.max(2),
            active_intent: NavigationIntent::Normal {
                started_from_url: None,
            },
            active_epoch_committed: false,
            pending_non_idempotent_post: false,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }

    #[allow(dead_code)]
    pub fn entries(&self) -> &VecDeque<HistoryEntry> {
        &self.entries
    }

    pub fn current_entry(&self) -> Option<&HistoryEntry> {
        self.current_index.and_then(|idx| self.entries.get(idx))
    }

    pub fn current_entry_mut(&mut self) -> Option<&mut HistoryEntry> {
        self.current_index.and_then(|idx| self.entries.get_mut(idx))
    }

    pub fn can_go_back(&self) -> bool {
        self.current_index.is_some_and(|idx| idx > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.current_index
            .is_some_and(|idx| idx + 1 < self.entries.len())
    }

    /// Returns `true` when the current navigation epoch in this tab represents a user-initiated
    /// visit or revisit (`NavigationIntent::Normal`), and `false` when the epoch is a reload,
    /// parked-tab reactivation, session-restore activation (`ReloadOrReactivate`), or in-tab
    /// Back/Forward traversal (`HistoryTraversal`).
    pub fn should_record_persistent_visit(&self) -> bool {
        !self.pending_non_idempotent_post
            && !self
                .current_entry()
                .is_some_and(|e| e.non_reconstructible_post)
            && matches!(self.active_intent, NavigationIntent::Normal { .. })
    }

    pub fn begin_normal_navigation(&mut self) {
        self.active_intent = NavigationIntent::Normal {
            started_from_url: self.current_index,
        };
        self.active_epoch_committed = false;
        self.pending_non_idempotent_post = false;
    }

    pub fn begin_reload_or_reactivate(&mut self) {
        self.active_intent = NavigationIntent::ReloadOrReactivate {
            target_index: self.current_index,
        };
        self.active_epoch_committed = false;
        self.pending_non_idempotent_post = false;
    }

    pub fn begin_traversal(&mut self, target_index: usize) -> Option<&HistoryEntry> {
        if target_index >= self.entries.len() {
            return None;
        }
        self.current_index = Some(target_index);
        self.active_intent = NavigationIntent::HistoryTraversal { target_index };
        self.active_epoch_committed = false;
        self.pending_non_idempotent_post = false;
        self.entries.get(target_index)
    }

    pub fn step_back_target_index(&self) -> Option<usize> {
        self.current_index.and_then(|idx| idx.checked_sub(1))
    }

    pub fn step_forward_target_index(&self) -> Option<usize> {
        self.current_index.and_then(|idx| {
            if idx + 1 < self.entries.len() {
                Some(idx + 1)
            } else {
                None
            }
        })
    }

    pub fn mark_pending_non_idempotent_post(&mut self) {
        // When a POST form is submitted inside a loaded document, a new navigation is starting
        // from the currently committed entry. Mark only the upcoming navigation as non-idempotent POST
        // rather than retroactively mutating the GET page that hosted the form.
        self.pending_non_idempotent_post = true;
    }

    /// Seeds a pre-populated parked tab with a single initial history entry.
    pub fn seed_single_entry_with_scroll(
        &mut self,
        url: String,
        title: String,
        scroll_x: f64,
        scroll_y: f64,
    ) {
        self.entries.clear();
        let mut entry = HistoryEntry::new(url, title, false);
        entry.scroll_x = scroll_x.max(0.0);
        entry.scroll_y = scroll_y.max(0.0);
        self.entries.push_back(entry);
        self.current_index = Some(0);
        self.active_intent = NavigationIntent::ReloadOrReactivate {
            target_index: Some(0),
        };
        self.active_epoch_committed = true;
        self.pending_non_idempotent_post = false;
    }

    /// Records a committed URL or same-document navigation change.
    /// - Avoids duplicate entries on parked-tab reactivation, controller recreation, reloads,
    ///   redirect chains within the same navigation epoch, and repeated `SourceChanged` / `NavigationCompleted` notifications.
    /// - Truncates forward history when branching from an earlier entry.
    /// - Enforces `max_entries` by evicting the oldest entry from the front when full.
    pub fn record_commit(
        &mut self,
        url: &str,
        title: Option<&str>,
        is_same_document: bool,
        is_redirect_or_replace: bool,
    ) {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
            return;
        }

        let is_post = self.pending_non_idempotent_post;

        match self.active_intent {
            NavigationIntent::HistoryTraversal { target_index } => {
                let idx = target_index.min(self.entries.len().saturating_sub(1));
                if let Some(entry) = self.entries.get_mut(idx) {
                    // Update canonical/redirected URL in place without creating a duplicate entry
                    entry.url = trimmed.to_string();
                    if let Some(t) = title
                        && !t.is_empty()
                    {
                        entry.title = t.to_string();
                    }
                    self.current_index = Some(idx);
                    self.active_epoch_committed = true;
                    return;
                }
            }
            NavigationIntent::ReloadOrReactivate { target_index } => {
                if !self.active_epoch_committed {
                    let idx_opt = target_index.or(self.current_index);
                    if let Some(idx) = idx_opt
                        && idx < self.entries.len()
                    {
                        if let Some(entry) = self.entries.get_mut(idx) {
                            entry.url = trimmed.to_string();
                            if let Some(t) = title
                                && !t.is_empty()
                            {
                                entry.title = t.to_string();
                            }
                        }
                        self.current_index = Some(idx);
                        self.active_epoch_committed = true;
                        return;
                    }
                } else if is_same_document {
                    // User or script performed a same-document hash/pushState navigation after reactivation
                    self.push_entry_from_current(trimmed, title, false);
                    return;
                } else if let Some(curr) = self.current_entry_mut() {
                    if urls_match_for_scroll(&curr.url, trimmed) || is_redirect_or_replace {
                        curr.url = trimmed.to_string();
                        if let Some(t) = title
                            && !t.is_empty()
                        {
                            curr.title = t.to_string();
                        }
                        return;
                    }
                    // A new link navigation started inside the WebView after reactivation
                    self.active_intent = NavigationIntent::Normal {
                        started_from_url: self.current_index,
                    };
                    self.push_entry_from_current(trimmed, title, is_post);
                    self.active_epoch_committed = true;
                    self.pending_non_idempotent_post = false;
                    return;
                }
            }
            NavigationIntent::Normal { .. } => {}
        }

        // Normal navigation or in-page navigation
        if self.active_epoch_committed {
            // Within the same navigation epoch:
            // - If the URL matches the current entry, this is just a repeated event notification (e.g. SourceChanged followed by NavigationCompleted).
            // - If is_redirect_or_replace is true AND the previous notification was not yet finalized by NavigationCompleted,
            //   or if an in-page POST/link navigation occurred inside the same epoch, push a new entry unless it is an initial redirect.
            if let Some(curr) = self.current_entry_mut()
                && urls_match_for_scroll(&curr.url, trimmed)
            {
                if let Some(t) = title
                    && !t.is_empty()
                {
                    curr.title = t.to_string();
                }
                if is_post {
                    curr.non_reconstructible_post = true;
                    self.pending_non_idempotent_post = false;
                }
                return;
            }
            if is_redirect_or_replace
                && !is_same_document
                && !is_post
                && let Some(curr) = self.current_entry_mut()
            {
                curr.url = trimmed.to_string();
                curr.title = title
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| fallback_title_for_url(trimmed));
                curr.scroll_x = 0.0;
                curr.scroll_y = 0.0;
                return;
            }
        } else if let Some(curr) = self.current_entry_mut()
            && urls_match_for_scroll(&curr.url, trimmed)
            && !is_post
        {
            // Navigating to the exact same URL as the current entry acts as a reload in place rather than pushing a duplicate
            if let Some(t) = title
                && !t.is_empty()
            {
                curr.title = t.to_string();
            }
            self.active_epoch_committed = true;
            return;
        }

        self.push_entry_from_current(trimmed, title, is_post);
        self.active_epoch_committed = true;
        self.pending_non_idempotent_post = false;
    }

    fn push_entry_from_current(&mut self, url: &str, title: Option<&str>, is_post: bool) {
        if let Some(curr) = self.current_entry()
            && urls_match_for_scroll(&curr.url, url)
            && !is_post
        {
            if let Some(t) = title
                && !t.is_empty()
                && let Some(c_mut) = self.current_entry_mut()
            {
                c_mut.title = t.to_string();
            }
            return;
        }

        // Truncate any forward entries after current_index
        if let Some(idx) = self.current_index {
            while self.entries.len() > idx + 1 {
                self.entries.pop_back();
            }
        } else {
            self.entries.clear();
        }

        let resolved_title = title
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| fallback_title_for_url(url));

        self.entries
            .push_back(HistoryEntry::new(url.to_string(), resolved_title, is_post));

        while self.entries.len() > self.max_entries {
            self.entries.pop_front();
        }

        self.current_index = Some(self.entries.len().saturating_sub(1));
    }

    pub fn update_current_title(&mut self, title: &str) {
        if title.is_empty() {
            return;
        }
        if let Some(entry) = self.current_entry_mut() {
            let mut bounded = title.to_string();
            if bounded.len() > MAX_HISTORY_TITLE_BYTES {
                bounded.truncate(MAX_HISTORY_TITLE_BYTES);
            }
            entry.title = bounded;
        }
    }

    pub fn update_current_scroll(&mut self, url: &str, scroll_x: f64, scroll_y: f64) {
        if let Some(entry) = self.current_entry_mut()
            && urls_match_for_scroll(&entry.url, url)
        {
            entry.scroll_x = scroll_x.max(0.0);
            entry.scroll_y = scroll_y.max(0.0);
        }
    }

    pub fn estimated_metadata_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self
                .entries
                .iter()
                .map(|e| std::mem::size_of::<HistoryEntry>() + e.url.len() + e.title.len())
                .sum::<usize>()
    }

    /// Produces a sanitized copy of this tab's navigation history containing only safe, reconstructible
    /// HTTP/HTTPS entries (`!non_reconstructible_post && is_valid_restorable_http_url(&entry.url)`).
    /// Returns `None` if no safe reconstructible entry exists.
    pub fn sanitized_for_recently_closed(&self) -> Option<Self> {
        let orig_curr = self
            .current_index
            .unwrap_or_else(|| self.entries.len().saturating_sub(1));
        let mut clean_entries = VecDeque::with_capacity(self.entries.len());
        let mut new_curr: Option<usize> = None;

        for (idx, entry) in self.entries.iter().enumerate() {
            if entry.non_reconstructible_post || !is_valid_restorable_http_url(&entry.url) {
                continue;
            }
            clean_entries.push_back(entry.clone());
            if idx <= orig_curr {
                new_curr = Some(clean_entries.len() - 1);
            }
        }

        if clean_entries.is_empty() {
            return None;
        }

        let resolved_curr = new_curr.unwrap_or(0);
        Some(Self {
            entries: clean_entries,
            current_index: Some(resolved_curr),
            max_entries: self.max_entries,
            active_intent: NavigationIntent::ReloadOrReactivate {
                target_index: Some(resolved_curr),
            },
            active_epoch_committed: true,
            pending_non_idempotent_post: false,
        })
    }

    pub fn trim_oldest_to_fit_bytes(&mut self, max_bytes: usize) {
        while self.entries.len() > 1 && self.estimated_metadata_bytes() > max_bytes {
            self.entries.pop_front();
            if let Some(curr) = self.current_index {
                self.current_index = Some(curr.saturating_sub(1));
            }
        }
        if let Some(curr) = self.current_index {
            let clamped = curr.min(self.entries.len().saturating_sub(1));
            self.current_index = Some(clamped);
            self.active_intent = NavigationIntent::ReloadOrReactivate {
                target_index: Some(clamped),
            };
        }
    }
}

/// Snapshot of a recently closed tab stored in a bounded in-memory stack (`MAX_RECENTLY_CLOSED_TABS = 16`,
/// `MAX_RECENTLY_CLOSED_TOTAL_BYTES = 256 KiB`) for `Ctrl+Shift+T` restoration.
#[derive(Debug, Clone)]
pub struct RecentlyClosedTab {
    pub title: String,
    pub committed_url: String,
    pub closed_index: usize,
    pub saved_scroll: Option<SavedScrollPosition>,
    pub history: TabNavigationHistory,
    pub metadata_bytes: usize,
}

impl RecentlyClosedTab {
    pub fn compute_metadata_bytes(
        title: &str,
        committed_url: &str,
        saved_scroll: &Option<SavedScrollPosition>,
        history: &TabNavigationHistory,
    ) -> usize {
        let scroll_bytes = saved_scroll
            .as_ref()
            .map(|s| std::mem::size_of::<SavedScrollPosition>() + s.committed_url.len())
            .unwrap_or(0);
        std::mem::size_of::<Self>()
            + title.len()
            + committed_url.len()
            + scroll_bytes
            + history.estimated_metadata_bytes()
    }
}

pub type TabGroupId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabGroupColor {
    Lavender,
    Sky,
    Mint,
    Amber,
    Coral,
    Slate,
}

impl TabGroupColor {
    pub const ALL: [Self; 6] = [
        Self::Lavender,
        Self::Sky,
        Self::Mint,
        Self::Amber,
        Self::Coral,
        Self::Slate,
    ];

    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Lavender => "lavender",
            Self::Sky => "sky",
            Self::Mint => "mint",
            Self::Amber => "amber",
            Self::Coral => "coral",
            Self::Slate => "slate",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag.trim().to_ascii_lowercase().as_str() {
            "sky" => Self::Sky,
            "mint" => Self::Mint,
            "amber" => Self::Amber,
            "coral" => Self::Coral,
            "slate" => Self::Slate,
            _ => Self::Lavender,
        }
    }

    #[allow(dead_code)]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Lavender => "Lavender",
            Self::Sky => "Sky",
            Self::Mint => "Mint",
            Self::Amber => "Amber",
            Self::Coral => "Coral",
            Self::Slate => "Slate",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Lavender => Self::Sky,
            Self::Sky => Self::Mint,
            Self::Mint => Self::Amber,
            Self::Amber => Self::Coral,
            Self::Coral => Self::Slate,
            Self::Slate => Self::Lavender,
        }
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Lavender => (182, 169, 245),
            Self::Sky => (125, 196, 255),
            Self::Mint => (114, 214, 165),
            Self::Amber => (235, 184, 98),
            Self::Coral => (238, 128, 128),
            Self::Slate => (148, 163, 184),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabGroup {
    pub id: TabGroupId,
    pub title: String,
    pub color: TabGroupColor,
    pub collapsed: bool,
}

pub const MAX_RETAINED_AWAKE_TABS: usize = 3;
pub type WorkspaceId = u64;

#[derive(Debug, Clone)]
pub struct WorkspaceRecord {
    pub id: WorkspaceId,
    pub name: String,
    pub tabs: Vec<TabRecord>,
    pub groups: Vec<TabGroup>,
    pub active_index: usize,
}

#[derive(Debug, Clone)]
pub struct TabRecord {
    pub id: TabId,
    pub title: String,
    pub committed_url: Option<String>,
    pub pending_url: Option<String>,
    pub failed_url: Option<String>,
    pub address_draft: String,
    pub search_draft: String,
    pub visual_state: TabVisualState,
    pub is_parked: bool,
    pub is_pinned: bool,
    pub is_playing_audio: bool,
    pub is_muted: bool,
    pub keep_awake: bool,
    pub group_id: Option<TabGroupId>,
    pub last_active_seq: u64,
    pub saved_scroll: Option<SavedScrollPosition>,
    pub saved_media: Option<SavedMediaCheckpoint>,
    pub active_nav_id: Option<u64>,
    pub superseded_nav_id: Option<u64>,
    pub awaiting_reload_nav: bool,
    pub history: TabNavigationHistory,
}

impl TabRecord {
    pub fn new_blank(id: TabId) -> Self {
        Self {
            id,
            title: "New Tab".to_string(),
            committed_url: None,
            pending_url: None,
            failed_url: None,
            address_draft: String::new(),
            search_draft: String::new(),
            visual_state: TabVisualState::BlankNewTab,
            is_parked: false,
            is_pinned: false,
            is_playing_audio: false,
            is_muted: false,
            keep_awake: false,
            group_id: None,
            last_active_seq: 0,
            saved_scroll: None,
            saved_media: None,
            active_nav_id: None,
            superseded_nav_id: None,
            awaiting_reload_nav: false,
            history: TabNavigationHistory::new(MAX_TAB_HISTORY_ENTRIES),
        }
    }

    pub fn new_settings(id: TabId) -> Self {
        Self {
            id,
            title: "Settings".to_string(),
            committed_url: None,
            pending_url: None,
            failed_url: None,
            address_draft: "kitbw://settings".to_string(),
            search_draft: String::new(),
            visual_state: TabVisualState::Settings,
            is_parked: false,
            is_pinned: false,
            is_playing_audio: false,
            is_muted: false,
            keep_awake: false,
            group_id: None,
            last_active_seq: 0,
            saved_scroll: None,
            saved_media: None,
            active_nav_id: None,
            superseded_nav_id: None,
            awaiting_reload_nav: false,
            history: TabNavigationHistory::new(MAX_TAB_HISTORY_ENTRIES),
        }
    }

    pub fn is_settings_tab(&self) -> bool {
        self.visual_state == TabVisualState::Settings && self.pending_url.is_none()
    }

    pub fn begin_reload_nav_tracking(&mut self) {
        self.superseded_nav_id = self.active_nav_id;
        self.active_nav_id = None;
        self.awaiting_reload_nav = true;
    }

    pub fn note_navigation_starting(&mut self, navigation_id: u64) {
        self.active_nav_id = if navigation_id != 0 {
            Some(navigation_id)
        } else {
            None
        };
        self.awaiting_reload_nav = false;
    }

    pub fn should_ignore_navigation_completed(
        &self,
        navigation_id: u64,
        is_success: bool,
        web_error_status: i32,
    ) -> bool {
        if navigation_id != 0 && self.superseded_nav_id == Some(navigation_id) {
            return true;
        }
        if navigation_id != 0 && self.active_nav_id.is_some_and(|cur| cur != navigation_id) {
            return true;
        }
        if self.awaiting_reload_nav
            && !is_success
            && (web_error_status == 9 || web_error_status == 14)
        {
            return true;
        }
        false
    }

    pub fn copyable_http_url(&self) -> Option<&str> {
        if self.is_settings_tab() || self.is_blank_screen() {
            return None;
        }
        let u = self
            .committed_url
            .as_deref()
            .or(self.pending_url.as_deref())?;
        if u.starts_with("http://") || u.starts_with("https://") {
            Some(u)
        } else {
            None
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }

    pub fn update_saved_scroll(&mut self, url: &str, scroll_x: f64, scroll_y: f64) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        if !scroll_x.is_finite() || !scroll_y.is_finite() {
            return;
        }
        let clamped_x = scroll_x.max(0.0);
        let clamped_y = scroll_y.max(0.0);
        // Only record scroll for a URL that matches the tab's committed top-level URL
        if let Some(committed) = &self.committed_url
            && urls_match_for_scroll(committed, url)
        {
            self.saved_scroll = Some(SavedScrollPosition {
                committed_url: committed.clone(),
                scroll_x: clamped_x,
                scroll_y: clamped_y,
            });
            self.history
                .update_current_scroll(url, clamped_x, clamped_y);
        }
    }

    pub fn update_committed_url(&mut self, new_url: String) {
        if let Some(saved) = &self.saved_scroll
            && !urls_match_for_scroll(&saved.committed_url, &new_url)
        {
            self.saved_scroll = None;
        }
        if let Some(media) = &self.saved_media
            && !urls_match_for_scroll(&media.committed_url, &new_url)
        {
            self.saved_media = None;
        }
        self.committed_url = Some(new_url);
    }

    pub fn update_saved_media(
        &mut self,
        url: &str,
        media_key: &str,
        current_time: f64,
        was_playing: bool,
    ) {
        if url.is_empty() || url == "about:blank" || !current_time.is_finite() {
            return;
        }
        let Some(committed) = self.committed_url.as_deref() else {
            return;
        };
        if !urls_match_for_scroll(committed, url) {
            return;
        }
        if current_time < 0.5 || media_key.is_empty() {
            self.saved_media = None;
            return;
        }
        self.saved_media = Some(SavedMediaCheckpoint {
            committed_url: committed.to_string(),
            media_key: media_key.to_string(),
            current_time,
            was_playing,
        });
    }

    pub fn saved_media_for_url(&self, url: &str) -> Option<&SavedMediaCheckpoint> {
        let media = self.saved_media.as_ref()?;
        let committed = self.committed_url.as_deref()?;
        if urls_match_for_scroll(committed, url) && urls_match_for_scroll(&media.committed_url, url)
        {
            Some(media)
        } else {
            None
        }
    }

    pub fn clear_saved_media(&mut self) {
        self.saved_media = None;
    }

    pub fn saved_scroll_for_url(&self, url: &str) -> Option<(f64, f64)> {
        if let Some(entry) = self.history.current_entry()
            && urls_match_for_scroll(&entry.url, url)
            && (entry.scroll_x > 0.0 || entry.scroll_y > 0.0)
        {
            return Some((entry.scroll_x, entry.scroll_y));
        }
        let saved = self.saved_scroll.as_ref()?;
        let committed = self.committed_url.as_deref()?;
        if urls_match_for_scroll(committed, url) && urls_match_for_scroll(&saved.committed_url, url)
        {
            Some((saved.scroll_x, saved.scroll_y))
        } else {
            None
        }
    }

    pub fn display_url(&self) -> &str {
        if let Some(pending) = &self.pending_url {
            pending.as_str()
        } else if matches!(self.visual_state, TabVisualState::Error(_))
            && let Some(failed) = &self.failed_url
        {
            failed.as_str()
        } else if let Some(committed) = &self.committed_url {
            committed.as_str()
        } else {
            self.address_draft.as_str()
        }
    }

    pub fn target_url(&self) -> Option<&str> {
        let failed = if matches!(self.visual_state, TabVisualState::Error(_)) {
            self.failed_url.as_deref()
        } else {
            None
        };
        self.pending_url
            .as_deref()
            .or(failed)
            .or(self.committed_url.as_deref())
            .or_else(|| self.history.current_entry().map(|e| e.url.as_str()))
    }

    pub fn is_blank_screen(&self) -> bool {
        self.committed_url.is_none()
            && self.pending_url.is_none()
            && !matches!(
                self.visual_state,
                TabVisualState::Error(_) | TabVisualState::Settings
            )
    }

    pub fn begin_navigation(&mut self, url: String) {
        if let Some(saved) = &self.saved_scroll
            && !urls_match_for_scroll(&saved.committed_url, &url)
        {
            self.saved_scroll = None;
        }
        if self.committed_url.is_none() || self.title == "New Tab" || self.title == "Settings" {
            self.title = fallback_title_for_url(&url);
        }
        self.failed_url = None;
        self.address_draft.clone_from(&url);
        self.pending_url = Some(url);
        self.visual_state = TabVisualState::Loading;
        self.is_parked = false;
    }

    pub fn set_error(&mut self, message: String) {
        let attempted = self.pending_url.clone();
        self.set_error_for_url(attempted.as_deref(), message);
    }

    pub fn set_error_for_url(&mut self, attempted_url: Option<&str>, message: String) {
        if let Some(u) = attempted_url
            && !u.is_empty()
        {
            self.address_draft = u.to_string();
            if self.committed_url.is_none() || self.title == "New Tab" {
                self.title = fallback_title_for_url(u);
            }
            self.failed_url = Some(u.to_string());
        }
        self.visual_state = TabVisualState::Error(message);
        self.pending_url = None;
        self.is_parked = false;
    }
}

pub struct TabManager {
    tabs: Vec<TabRecord>,
    groups: Vec<TabGroup>,
    active_index: usize,
    next_tab_id: TabId,
    next_group_id: TabGroupId,
    next_nav_epoch: u64,
    next_active_seq: u64,
    recently_closed: VecDeque<RecentlyClosedTab>,
    recently_closed_total_bytes: usize,
    max_recently_closed_tabs: usize,
    max_recently_closed_bytes: usize,
}

impl TabManager {
    pub fn new() -> Self {
        let mut first = TabRecord::new_blank(1);
        first.last_active_seq = 1;
        Self {
            tabs: vec![first],
            groups: Vec::new(),
            active_index: 0,
            next_tab_id: 2,
            next_group_id: 1,
            next_nav_epoch: 1,
            next_active_seq: 1,
            recently_closed: VecDeque::with_capacity(MAX_RECENTLY_CLOSED_TABS),
            recently_closed_total_bytes: 0,
            max_recently_closed_tabs: MAX_RECENTLY_CLOSED_TABS,
            max_recently_closed_bytes: MAX_RECENTLY_CLOSED_TOTAL_BYTES,
        }
    }

    pub fn groups(&self) -> &[TabGroup] {
        &self.groups
    }

    pub fn group_by_id(&self, group_id: TabGroupId) -> Option<&TabGroup> {
        self.groups.iter().find(|g| g.id == group_id)
    }

    pub fn create_group(&mut self, title: &str, color: TabGroupColor) -> TabGroupId {
        let id = self.next_group_id;
        self.next_group_id += 1;
        let clean_title = if title.trim().is_empty() {
            format!("Group {id}")
        } else {
            title.trim().chars().take(40).collect()
        };
        self.groups.push(TabGroup {
            id,
            title: clean_title,
            color,
            collapsed: false,
        });
        id
    }

    pub fn create_group_with_tab(
        &mut self,
        tab_id: TabId,
        title: String,
        color: TabGroupColor,
    ) -> Option<TabGroupId> {
        let _ = self.index_of_id(tab_id)?;
        let gid = self.create_group(&title, color);
        self.move_tab_to_group(tab_id, Some(gid));
        Some(gid)
    }

    pub fn rename_group(&mut self, group_id: TabGroupId, title: &str) -> bool {
        let clean = title.trim();
        if clean.is_empty() {
            return false;
        }
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group_id) {
            g.title = clean.chars().take(40).collect();
            return true;
        }
        false
    }

    pub fn set_group_color(&mut self, group_id: TabGroupId, color: TabGroupColor) -> bool {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == group_id) {
            g.color = color;
            return true;
        }
        false
    }

    pub fn toggle_group_collapsed(&mut self, group_id: TabGroupId) -> Option<bool> {
        let g = self.groups.iter_mut().find(|g| g.id == group_id)?;
        g.collapsed = !g.collapsed;
        Some(g.collapsed)
    }

    pub fn remove_group(&mut self, group_id: TabGroupId) -> bool {
        let before = self.groups.len();
        self.groups.retain(|g| g.id != group_id);
        for t in &mut self.tabs {
            if t.group_id == Some(group_id) {
                t.group_id = None;
            }
        }
        self.groups.len() != before
    }

    pub fn move_tab_to_group(&mut self, tab_id: TabId, group_id: Option<TabGroupId>) -> bool {
        if let Some(gid) = group_id
            && self.group_by_id(gid).is_none()
        {
            return false;
        }
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        t.group_id = group_id;
        true
    }

    pub fn restore_groups(&mut self, restored: &[TabGroup], tab_group_ids: &[Option<TabGroupId>]) {
        self.groups = restored.to_vec();
        let max_id = self.groups.iter().map(|g| g.id).max().unwrap_or(0);
        self.next_group_id = max_id + 1;
        for (tab, gid_opt) in self.tabs.iter_mut().zip(tab_group_ids.iter()) {
            tab.group_id = (*gid_opt).filter(|gid| self.groups.iter().any(|g| g.id == *gid));
        }
    }

    pub fn recently_closed(&self) -> &VecDeque<RecentlyClosedTab> {
        &self.recently_closed
    }

    pub fn recently_closed_total_bytes(&self) -> usize {
        self.recently_closed_total_bytes
    }

    #[cfg(test)]
    pub fn set_recently_closed_limits(&mut self, max_tabs: usize, max_bytes: usize) {
        self.max_recently_closed_tabs = max_tabs.max(1);
        self.max_recently_closed_bytes = max_bytes.max(512);
        self.enforce_recently_closed_limits();
    }

    fn enforce_recently_closed_limits(&mut self) {
        while self.recently_closed.len() > self.max_recently_closed_tabs
            || (self.recently_closed.len() > 1
                && self.recently_closed_total_bytes > self.max_recently_closed_bytes)
        {
            if let Some(evicted) = self.recently_closed.pop_front() {
                self.recently_closed_total_bytes = self
                    .recently_closed_total_bytes
                    .saturating_sub(evicted.metadata_bytes);
            }
        }
        if self.recently_closed.len() == 1
            && self.recently_closed_total_bytes > self.max_recently_closed_bytes
            && let Some(evicted) = self.recently_closed.pop_front()
        {
            self.recently_closed_total_bytes = self
                .recently_closed_total_bytes
                .saturating_sub(evicted.metadata_bytes);
        }
    }

    fn record_recently_closed_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = &self.tabs[index];

        // Sanitize history to exclude non-reconstructible POST entries and invalid/non-HTTP(S) URLs.
        let mut clean_history = if let Some(sanitized) = tab.history.sanitized_for_recently_closed()
        {
            sanitized
        } else if tab.history.is_empty()
            && let Some(url) = tab
                .committed_url
                .as_ref()
                .filter(|u| is_valid_restorable_http_url(u))
        {
            let (sx, sy) = tab.saved_scroll_for_url(url).unwrap_or((0.0, 0.0));
            let mut h = TabNavigationHistory::new(MAX_TAB_HISTORY_ENTRIES);
            h.seed_single_entry_with_scroll(url.clone(), tab.title.clone(), sx, sy);
            h
        } else {
            return;
        };

        let Some(active_entry) = clean_history.current_entry().cloned() else {
            return;
        };

        let committed_url = active_entry.url;
        let title = if !active_entry.title.is_empty() {
            active_entry.title
        } else if !tab.title.is_empty() && tab.title != "New Tab" {
            tab.title.clone()
        } else {
            fallback_title_for_url(&committed_url)
        };

        let saved_scroll = if active_entry.scroll_x > 0.0 || active_entry.scroll_y > 0.0 {
            Some(SavedScrollPosition {
                committed_url: committed_url.clone(),
                scroll_x: active_entry.scroll_x,
                scroll_y: active_entry.scroll_y,
            })
        } else if let Some(s) = &tab.saved_scroll
            && urls_match_for_scroll(&s.committed_url, &committed_url)
        {
            Some(s.clone())
        } else {
            None
        };

        // Ensure a single closed tab's history cannot exceed the total metadata budget
        let fixed_overhead = std::mem::size_of::<RecentlyClosedTab>()
            + title.len()
            + committed_url.len()
            + std::mem::size_of::<SavedScrollPosition>()
            + committed_url.len();
        let avail_for_history = self
            .max_recently_closed_bytes
            .saturating_sub(fixed_overhead);
        clean_history.trim_oldest_to_fit_bytes(avail_for_history);

        let metadata_bytes = RecentlyClosedTab::compute_metadata_bytes(
            &title,
            &committed_url,
            &saved_scroll,
            &clean_history,
        );
        if metadata_bytes > self.max_recently_closed_bytes {
            return;
        }

        self.recently_closed.push_back(RecentlyClosedTab {
            title,
            committed_url,
            closed_index: index,
            saved_scroll,
            history: clean_history,
            metadata_bytes,
        });
        self.recently_closed_total_bytes += metadata_bytes;
        self.enforce_recently_closed_limits();
    }

    /// Pops the most recently closed eligible tab (LIFO) and reinserts it as a parked tab at its
    /// original position (clamped to current tab strip bounds), selecting it as the active tab.
    pub fn reopen_most_recent_closed_tab(&mut self) -> Option<(TabId, usize)> {
        let closed = self.recently_closed.pop_back()?;
        self.recently_closed_total_bytes = self
            .recently_closed_total_bytes
            .saturating_sub(closed.metadata_bytes);

        let id = self.next_tab_id;
        self.next_tab_id += 1;

        let mut record = TabRecord::new_blank(id);
        record.title = closed.title;
        record.address_draft.clone_from(&closed.committed_url);
        record.committed_url = Some(closed.committed_url);
        record.visual_state = TabVisualState::Ready;
        record.is_parked = true;
        record.saved_scroll = closed.saved_scroll;
        record.history = closed.history;
        record.history.begin_reload_or_reactivate();

        let insert_pos = if self.tabs.len() == 1 && self.tabs[0].is_blank_screen() {
            self.tabs[0] = record;
            0
        } else {
            let pos = closed.closed_index.min(self.tabs.len());
            self.tabs.insert(pos, record);
            pos
        };

        self.active_index = insert_pos;
        self.bump_epoch();
        Some((id, insert_pos))
    }

    pub fn tabs(&self) -> &[TabRecord] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active_index
    }

    pub fn active_tab(&self) -> &TabRecord {
        &self.tabs[self.active_index]
    }

    pub fn active_tab_mut(&mut self) -> &mut TabRecord {
        &mut self.tabs[self.active_index]
    }

    pub fn active_tab_id(&self) -> TabId {
        self.tabs[self.active_index].id
    }

    pub fn retained_awake_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.keep_awake).count()
    }

    pub fn set_keep_awake(&mut self, tab_id: TabId, awake: bool) -> Result<bool, String> {
        let cur_count = self.retained_awake_count();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return Err("Tab not found.".to_string());
        };
        if awake && !tab.keep_awake && cur_count >= MAX_RETAINED_AWAKE_TABS {
            return Err(format!(
                "At most {MAX_RETAINED_AWAKE_TABS} background tabs can be kept awake at once."
            ));
        }
        tab.keep_awake = awake;
        Ok(awake)
    }

    pub fn snapshot_workspace_state(&self) -> (Vec<TabRecord>, Vec<TabGroup>, usize) {
        (self.tabs.clone(), self.groups.clone(), self.active_index)
    }

    pub fn load_workspace_state(
        &mut self,
        tabs: Vec<TabRecord>,
        groups: Vec<TabGroup>,
        active_index: usize,
    ) {
        if tabs.is_empty() {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs = vec![TabRecord::new_blank(id)];
            self.active_index = 0;
        } else {
            self.tabs = tabs;
            self.active_index = active_index.min(self.tabs.len() - 1);
            let max_tid = self.tabs.iter().map(|t| t.id).max().unwrap_or(0);
            if self.next_tab_id <= max_tid {
                self.next_tab_id = max_tid + 1;
            }
        }
        self.groups = groups;
        let max_gid = self.groups.iter().map(|g| g.id).max().unwrap_or(0);
        if self.next_group_id <= max_gid {
            self.next_group_id = max_gid + 1;
        }
        self.bump_epoch();
    }

    #[allow(dead_code)]
    pub fn get_tab(&self, id: TabId) -> Option<&TabRecord> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn index_of_id(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn get_tab_mut(&mut self, id: TabId) -> Option<&mut TabRecord> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn bump_epoch(&mut self) -> u64 {
        self.next_nav_epoch += 1;
        self.next_nav_epoch
    }

    pub fn current_epoch(&self) -> u64 {
        self.next_nav_epoch
    }

    pub fn add_blank_tab(&mut self, select: bool) -> (TabId, usize) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut record = TabRecord::new_blank(id);
        if select {
            self.next_active_seq += 1;
            record.last_active_seq = self.next_active_seq;
        }
        self.tabs.push(record);
        let idx = self.tabs.len() - 1;
        if select {
            self.active_index = idx;
            self.bump_epoch();
        }
        (id, idx)
    }

    pub fn find_settings_tab_index(&self) -> Option<(TabId, usize)> {
        self.tabs
            .iter()
            .enumerate()
            .find(|(_, t)| t.is_settings_tab())
            .map(|(i, t)| (t.id, i))
    }

    pub fn add_settings_tab(&mut self, select: bool) -> (TabId, usize) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut record = TabRecord::new_settings(id);
        if select {
            self.next_active_seq += 1;
            record.last_active_seq = self.next_active_seq;
        }
        self.tabs.push(record);
        let idx = self.tabs.len() - 1;
        if select {
            self.active_index = idx;
            self.bump_epoch();
        }
        (id, idx)
    }

    pub fn add_parked_tab(&mut self, url: String, title: String) -> TabId {
        self.add_parked_tab_with_scroll(url, title, 0.0, 0.0)
    }

    pub fn add_parked_tab_with_scroll(
        &mut self,
        url: String,
        title: String,
        scroll_x: f64,
        scroll_y: f64,
    ) -> TabId {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut record = TabRecord::new_blank(id);
        let resolved_title = if title.is_empty() {
            fallback_title_for_url(&url)
        } else {
            title
        };
        record.title.clone_from(&resolved_title);
        record.address_draft.clone_from(&url);
        record.committed_url = Some(url.clone());
        record.visual_state = TabVisualState::Ready;
        record.is_parked = true;
        if scroll_x > 0.0 || scroll_y > 0.0 {
            record.saved_scroll = Some(SavedScrollPosition {
                committed_url: url.clone(),
                scroll_x: scroll_x.max(0.0),
                scroll_y: scroll_y.max(0.0),
            });
        }
        record
            .history
            .seed_single_entry_with_scroll(url, resolved_title, scroll_x, scroll_y);
        self.tabs.push(record);
        id
    }

    /// Replaces the current blank tab strip with a lazy, parked tab strip restored from a saved session,
    /// without starting any WebView2 controller. Keeps `active_index` at the saved active tab (still parked)
    /// until the user explicitly opens/activates a tab.
    pub fn restore_parked_session_tabs(
        &mut self,
        entries: &[(String, String, f64, f64, bool)],
        saved_active_index: usize,
    ) {
        if entries.is_empty() {
            return;
        }
        self.tabs.clear();
        for (url, title, sx, sy, pinned) in entries {
            let id = self.add_parked_tab_with_scroll(url.clone(), title.clone(), *sx, *sy);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                t.is_pinned = *pinned;
            }
        }
        self.active_index = saved_active_index.min(self.tabs.len().saturating_sub(1));
        self.bump_epoch();
    }

    /// Reorders a tab from `from_index` to `to_index`, keeping the active tab selection pointing at the same `TabId`.
    pub fn move_tab(&mut self, from_index: usize, to_index: usize) -> bool {
        if from_index >= self.tabs.len() || to_index >= self.tabs.len() || from_index == to_index {
            return false;
        }
        let active_id = self.active_tab_id();
        let tab = self.tabs.remove(from_index);
        self.tabs.insert(to_index, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_index = new_active;
        }
        true
    }

    pub fn toggle_pin_tab(&mut self, id: TabId) -> Option<bool> {
        let idx = self.index_of_id(id)?;
        let active_id = self.active_tab_id();
        let new_pinned = !self.tabs[idx].is_pinned;
        self.tabs[idx].is_pinned = new_pinned;
        let tab = self.tabs.remove(idx);
        let pinned_boundary = self.tabs.iter().filter(|t| t.is_pinned).count();
        self.tabs.insert(pinned_boundary, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_index = new_active;
        }
        Some(new_pinned)
    }

    pub fn reorder_tab(&mut self, id: TabId, target_index: usize) -> bool {
        let Some(cur_idx) = self.index_of_id(id) else {
            return false;
        };
        let is_pinned = self.tabs[cur_idx].is_pinned;
        let pinned_count = self.tabs.iter().filter(|t| t.is_pinned).count();
        let clamped = if is_pinned {
            if pinned_count <= 1 {
                return false;
            }
            target_index.min(pinned_count - 1)
        } else {
            if self.tabs.len() <= pinned_count + 1 {
                return false;
            }
            target_index.clamp(pinned_count, self.tabs.len() - 1)
        };
        if clamped == cur_idx {
            return false;
        }
        let active_id = self.active_tab_id();
        let tab = self.tabs.remove(cur_idx);
        self.tabs.insert(clamped, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_index = new_active;
        }
        true
    }

    pub fn duplicate_tab(&mut self, id: TabId) -> Option<(TabId, usize)> {
        let src_idx = self.index_of_id(id)?;
        let src = self.tabs[src_idx].clone();
        let new_id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut dup = TabRecord::new_blank(new_id);
        dup.title = src.title;
        dup.address_draft = src.address_draft;
        dup.committed_url = src.committed_url;
        dup.pending_url = src.pending_url;
        dup.visual_state = if dup.committed_url.is_some() || dup.pending_url.is_some() {
            TabVisualState::Ready
        } else {
            TabVisualState::BlankNewTab
        };
        dup.is_parked = dup.committed_url.is_some();
        dup.saved_scroll = src.saved_scroll;
        dup.history = src.history;
        dup.history.begin_reload_or_reactivate();
        let insert_idx = (src_idx + 1).min(self.tabs.len());
        self.tabs.insert(insert_idx, dup);
        self.active_index = insert_idx;
        self.bump_epoch();
        Some((new_id, insert_idx))
    }

    pub fn close_other_tabs(&mut self, keep_id: TabId) -> usize {
        if self.index_of_id(keep_id).is_none() {
            return 0;
        }
        let mut closed = 0usize;
        let mut i = self.tabs.len();
        while i > 0 {
            i -= 1;
            if self.tabs[i].id != keep_id && !self.tabs[i].is_pinned {
                self.record_recently_closed_tab(i);
                self.tabs.remove(i);
                closed += 1;
            }
        }
        if let Some(new_active) = self.index_of_id(keep_id) {
            self.active_index = new_active;
        } else {
            self.active_index = 0;
        }
        if closed > 0 {
            self.bump_epoch();
        }
        closed
    }

    pub fn close_tabs_to_right(&mut self, anchor_id: TabId) -> usize {
        let Some(anchor_idx) = self.index_of_id(anchor_id) else {
            return 0;
        };
        let active_id = self.active_tab_id();
        let mut closed = 0usize;
        let mut i = self.tabs.len();
        while i > anchor_idx + 1 {
            i -= 1;
            if !self.tabs[i].is_pinned {
                self.record_recently_closed_tab(i);
                self.tabs.remove(i);
                closed += 1;
            }
        }
        if let Some(new_active) = self.index_of_id(active_id) {
            self.active_index = new_active;
        } else if let Some(anchor_pos) = self.index_of_id(anchor_id) {
            self.active_index = anchor_pos;
        } else {
            self.active_index = self.tabs.len().saturating_sub(1);
        }
        if closed > 0 {
            self.bump_epoch();
        }
        closed
    }

    pub fn search_tabs(&self, query: &str) -> Vec<(usize, TabId)> {
        let q = query.trim().to_lowercase();
        let mut matches: Vec<(usize, TabId, u64)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                if q.is_empty() {
                    return true;
                }
                let url = t.target_url().unwrap_or("");
                t.title.to_lowercase().contains(&q) || url.to_lowercase().contains(&q)
            })
            .map(|(i, t)| (i, t.id, t.last_active_seq))
            .collect();
        if q.is_empty() {
            matches.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        }
        matches.into_iter().map(|(i, id, _)| (i, id)).collect()
    }

    pub fn select_index(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active_index {
            return false;
        }
        self.active_index = index;
        self.next_active_seq += 1;
        self.tabs[index].last_active_seq = self.next_active_seq;
        self.bump_epoch();
        true
    }

    pub fn close_index(&mut self, index: usize) -> (TabId, bool) {
        if index >= self.tabs.len() {
            return (self.active_tab_id(), false);
        }
        let closed_id = self.tabs[index].id;
        let was_active = index == self.active_index;
        self.record_recently_closed_tab(index);
        if self.tabs.len() == 1 {
            let new_id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs[0] = TabRecord::new_blank(new_id);
            self.active_index = 0;
            self.bump_epoch();
            return (closed_id, true);
        }

        self.tabs.remove(index);
        if index < self.active_index {
            self.active_index -= 1;
        } else if self.active_index >= self.tabs.len() {
            self.active_index = self.tabs.len() - 1;
        }
        if was_active {
            self.bump_epoch();
        }
        (closed_id, was_active)
    }
}

pub fn urls_match_for_scroll(a: &str, b: &str) -> bool {
    let na = a.trim().trim_end_matches('/');
    let nb = b.trim().trim_end_matches('/');
    !na.is_empty() && na.eq_ignore_ascii_case(nb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tab_lifecycle_and_closure() {
        let mut mgr = TabManager::new();
        assert_eq!(mgr.tabs().len(), 1);
        let first_id = mgr.active_tab_id();

        let (second_id, _) = mgr.add_blank_tab(true);
        assert_eq!(mgr.active_tab_id(), second_id);
        assert_eq!(mgr.tabs().len(), 2);

        let (closed_id, was_active) = mgr.close_index(1);
        assert_eq!(closed_id, second_id);
        assert!(was_active);
        assert_eq!(mgr.active_tab_id(), first_id);

        // Closing the final remaining tab resets to a fresh blank tab so window stays usable
        let (_, was_active_last) = mgr.close_index(0);
        assert!(was_active_last);
        assert_eq!(mgr.tabs().len(), 1);
        assert_ne!(mgr.active_tab_id(), first_id);
    }

    #[test]
    fn test_pin_duplicate_close_others_and_tab_search() {
        let mut mgr = TabManager::new();
        let id1 = mgr.active_tab_id();
        mgr.active_tab_mut()
            .update_committed_url("https://example.com/1".to_string());
        mgr.active_tab_mut().title = "One".to_string();

        let (id2, _) = mgr.add_blank_tab(true);
        mgr.active_tab_mut()
            .update_committed_url("https://example.com/2".to_string());
        mgr.active_tab_mut().title = "Two".to_string();

        // Pin id2 -> moves to index 0
        assert_eq!(mgr.toggle_pin_tab(id2), Some(true));
        assert_eq!(mgr.tabs()[0].id, id2);
        assert!(mgr.tabs()[0].is_pinned);

        // Duplicate id1 -> inserts unpinned clone
        let (id3, _) = mgr.duplicate_tab(id1).unwrap();
        assert_eq!(mgr.tabs().len(), 3);
        assert_eq!(mgr.get_tab(id3).unwrap().title, "One");

        // Tab search matches title/URL without waking parked tabs
        let hits = mgr.search_tabs("two");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, id2);

        // Close other tabs keeps pinned id2 and kept id3
        let closed = mgr.close_other_tabs(id3);
        assert_eq!(closed, 1);
        assert_eq!(mgr.tabs().len(), 2);

        // Close tabs to the right closes non-pinned tabs to the right of anchor
        let (id4, _) = mgr.add_blank_tab(true);
        let (_id5, _) = mgr.add_blank_tab(true);
        assert_eq!(mgr.close_tabs_to_right(id4), 1);
        assert!(mgr.index_of_id(id4).is_some());

        // Reorder respects pinned boundary
        let (id6, _) = mgr.add_blank_tab(true);
        assert!(mgr.reorder_tab(id6, 0));
        // Cannot move unpinned id6 ahead of pinned id2 (index 0)
        assert_eq!(mgr.index_of_id(id6), Some(1));
    }

    #[test]
    fn test_tab_copyable_http_url_active_parked_and_non_http() {
        let blank = TabRecord::new_blank(1);
        assert_eq!(blank.copyable_http_url(), None);

        let settings = TabRecord::new_settings(2);
        assert_eq!(settings.copyable_http_url(), None);

        let mut parked_http = TabRecord::new_blank(3);
        parked_http.update_committed_url("https://doc.rust-lang.org/book/".to_string());
        parked_http.visual_state = TabVisualState::Ready;
        parked_http.is_parked = true;
        assert_eq!(
            parked_http.copyable_http_url(),
            Some("https://doc.rust-lang.org/book/")
        );
    }

    #[test]
    fn test_media_checkpoint_scoped_to_committed_url_and_clears() {
        let mut tab = TabRecord::new_blank(1);
        let url_a = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        let url_b = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
        tab.update_committed_url(url_a.to_string());
        // Sub-0.5s ignores checkpoint
        tab.update_saved_media(url_a, "yt:aqz-KE-bpKQ", 0.2, true);
        assert!(tab.saved_media_for_url(url_a).is_none());
        // Valid checkpoint stored and retrievable for exact matching committed URL
        tab.update_saved_media(url_a, "yt:aqz-KE-bpKQ", 42.5, true);
        let cp = tab.saved_media_for_url(url_a).unwrap();
        assert_eq!(cp.media_key, "yt:aqz-KE-bpKQ");
        assert!((cp.current_time - 42.5).abs() < 1e-6);
        assert!(cp.was_playing);
        // Different video URL must not inherit checkpoint
        assert!(tab.saved_media_for_url(url_b).is_none());
        // Navigating to a different URL clears stale checkpoint
        tab.update_committed_url(url_b.to_string());
        assert!(tab.saved_media_for_url(url_a).is_none());
        assert!(tab.saved_media_for_url(url_b).is_none());
        // Explicit reload clear works
        tab.update_saved_media(url_b, "yt:dQw4w9WgXcQ", 15.0, false);
        assert!(tab.saved_media_for_url(url_b).is_some());
        tab.clear_saved_media();
        assert!(tab.saved_media_for_url(url_b).is_none());
    }

    #[test]
    fn test_scroll_position_scoped_to_committed_url() {
        let mut tab = TabRecord::new_blank(1);
        let url_a = "http://127.0.0.1:18923/tall.html?tab=1".to_string();
        tab.begin_navigation(url_a.clone());
        tab.update_committed_url(url_a.clone());

        tab.update_saved_scroll(&url_a, 0.0, 2400.0);
        assert_eq!(tab.saved_scroll_for_url(&url_a), Some((0.0, 2400.0)));

        // Mismatched URL reports failed validation and does not overwrite saved scroll for url_a
        tab.update_saved_scroll("http://127.0.0.1:18923/other.html", 0.0, 900.0);
        assert_eq!(tab.saved_scroll_for_url(&url_a), Some((0.0, 2400.0)));
        assert_eq!(
            tab.saved_scroll_for_url("http://127.0.0.1:18923/other.html"),
            None
        );

        // Redirect or navigation to a different committed URL clears the stale saved scroll
        let url_b = "http://127.0.0.1:18923/redirected.html".to_string();
        tab.update_committed_url(url_b.clone());
        assert_eq!(tab.saved_scroll_for_url(&url_a), None);
        assert_eq!(tab.saved_scroll_for_url(&url_b), None);
    }

    #[test]
    fn test_history_traversal_branching_and_deduplication() {
        let mut hist = TabNavigationHistory::new(64);
        assert!(!hist.can_go_back());
        assert!(!hist.can_go_forward());

        // 1. Navigate to Page 1
        hist.begin_normal_navigation();
        hist.record_commit("http://127.0.0.1:18923/p1", Some("Page 1"), false, false);
        // Repeated commit notification in same epoch (e.g. SourceChanged + NavigationCompleted) must not duplicate
        hist.record_commit("http://127.0.0.1:18923/p1", Some("Page 1"), false, false);
        assert_eq!(hist.len(), 1);
        assert_eq!(hist.current_index(), Some(0));

        // 2. Navigate to Page 2
        hist.begin_normal_navigation();
        hist.record_commit("http://127.0.0.1:18923/p2", Some("Page 2"), false, false);
        assert_eq!(hist.len(), 2);
        assert_eq!(hist.current_index(), Some(1));
        assert!(hist.can_go_back());
        assert!(!hist.can_go_forward());

        // 3. Same-document hash change on Page 2
        hist.record_commit(
            "http://127.0.0.1:18923/p2#sec1",
            Some("Page 2 Sec 1"),
            true,
            false,
        );
        assert_eq!(hist.len(), 3);
        assert_eq!(hist.current_index(), Some(2));

        // 4. Reload or parked-tab reactivation must not duplicate the active entry
        hist.begin_reload_or_reactivate();
        hist.record_commit(
            "http://127.0.0.1:18923/p2#sec1",
            Some("Page 2 Sec 1"),
            false,
            false,
        );
        assert_eq!(hist.len(), 3);
        assert_eq!(hist.current_index(), Some(2));

        // 5. Step back twice to Page 1
        let back1 = hist.step_back_target_index().unwrap();
        assert_eq!(back1, 1);
        hist.begin_traversal(back1);
        hist.record_commit("http://127.0.0.1:18923/p2", Some("Page 2"), false, false);
        assert_eq!(hist.current_index(), Some(1));
        assert!(hist.can_go_back());
        assert!(hist.can_go_forward());

        let back0 = hist.step_back_target_index().unwrap();
        assert_eq!(back0, 0);
        hist.begin_traversal(back0);
        hist.record_commit("http://127.0.0.1:18923/p1", Some("Page 1"), false, false);
        assert_eq!(hist.current_index(), Some(0));
        assert!(!hist.can_go_back());
        assert!(hist.can_go_forward());

        // 6. Branching navigation from Page 1 to Page 3 truncates forward entries (p2, p2#sec1)
        hist.begin_normal_navigation();
        hist.record_commit("http://127.0.0.1:18923/p3", Some("Page 3"), false, false);
        assert_eq!(hist.len(), 2);
        assert_eq!(hist.current_index(), Some(1));
        assert!(hist.can_go_back());
        assert!(!hist.can_go_forward());
        assert_eq!(
            hist.current_entry().unwrap().url,
            "http://127.0.0.1:18923/p3"
        );
    }

    #[test]
    fn test_redirect_replaces_in_flight_entry_and_bounds_capacity() {
        let mut hist = TabNavigationHistory::new(8);
        hist.begin_normal_navigation();
        // Initial pre-redirect commit in epoch
        hist.record_commit("http://127.0.0.1:18923/start", None, false, false);
        // Redirect target in same epoch replaces the entry in place
        hist.record_commit(
            "http://127.0.0.1:18923/final",
            Some("Final Target"),
            false,
            true,
        );
        assert_eq!(hist.len(), 1);
        assert_eq!(
            hist.current_entry().unwrap().url,
            "http://127.0.0.1:18923/final"
        );

        // Push 20 more entries and verify capacity is strictly bounded at 8
        for i in 1..=20 {
            hist.begin_normal_navigation();
            hist.record_commit(
                &format!("http://127.0.0.1:18923/step/{i}"),
                Some(&format!("Step {i}")),
                false,
                false,
            );
        }
        assert_eq!(hist.len(), 8);
        assert_eq!(hist.current_index(), Some(7));
        assert_eq!(
            hist.entries().front().unwrap().url,
            "http://127.0.0.1:18923/step/13"
        );
        assert_eq!(
            hist.current_entry().unwrap().url,
            "http://127.0.0.1:18923/step/20"
        );
    }

    #[test]
    fn test_post_entry_marked_non_reconstructible() {
        let mut hist = TabNavigationHistory::new(16);
        hist.begin_normal_navigation();
        hist.record_commit("http://127.0.0.1:18923/form", Some("Form"), false, false);

        hist.begin_normal_navigation();
        hist.mark_pending_non_idempotent_post();
        hist.record_commit(
            "http://127.0.0.1:18923/submit",
            Some("Submitted"),
            false,
            false,
        );

        assert_eq!(hist.len(), 2);
        assert!(!hist.entries()[0].non_reconstructible_post);
        assert!(hist.entries()[1].non_reconstructible_post);
    }

    #[test]
    fn test_recently_closed_lifo_position_history_scroll_and_post_filtering() {
        let mut mgr = TabManager::new();

        // Populate Tab 0 with 2 GET history entries and a scroll offset on entry 2
        {
            let tab0 = mgr.active_tab_mut();
            let u1 = "http://127.0.0.1:18923/page1".to_string();
            tab0.update_committed_url(u1.clone());
            tab0.history
                .record_commit(&u1, Some("Tab0 Page 1"), false, false);
            tab0.update_saved_scroll(&u1, 0.0, 1200.0);

            tab0.history.begin_normal_navigation();
            let u2 = "http://127.0.0.1:18923/page2".to_string();
            tab0.update_committed_url(u2.clone());
            tab0.title = "Tab0 Page 2".to_string();
            tab0.history
                .record_commit(&u2, Some("Tab0 Page 2"), false, false);
            tab0.update_saved_scroll(&u2, 0.0, 2800.0);
        }

        // Add Tab 1 (middle tab) with a GET entry followed by a non-reconstructible POST entry
        mgr.add_blank_tab(true);
        {
            let tab1 = mgr.active_tab_mut();
            let u_get = "http://127.0.0.1:18923/form_get".to_string();
            tab1.update_committed_url(u_get.clone());
            tab1.history
                .record_commit(&u_get, Some("Safe GET Form"), false, false);
            tab1.update_saved_scroll(&u_get, 0.0, 640.0);

            tab1.history.begin_normal_navigation();
            tab1.history.mark_pending_non_idempotent_post();
            let u_post = "http://127.0.0.1:18923/form_post".to_string();
            tab1.update_committed_url(u_post.clone());
            tab1.title = "Unsafe POST Result".to_string();
            tab1.history
                .record_commit(&u_post, Some("Unsafe POST Result"), false, false);
        }

        // Add Tab 2 (pure POST tab with no safe GET entry — must NOT be recorded when closed)
        mgr.add_blank_tab(true);
        {
            let tab2 = mgr.active_tab_mut();
            tab2.history.begin_normal_navigation();
            tab2.history.mark_pending_non_idempotent_post();
            let u_post_only = "http://127.0.0.1:18923/only_post".to_string();
            tab2.update_committed_url(u_post_only.clone());
            tab2.history
                .record_commit(&u_post_only, Some("Only POST"), false, false);
        }

        // Add Tab 3 (blank tab — must NOT be recorded when closed)
        mgr.add_blank_tab(true);

        // Add Tab 4 (normal GET tab at end)
        mgr.add_parked_tab_with_scroll(
            "http://127.0.0.1:18923/tab4".to_string(),
            "Tab 4 End".to_string(),
            0.0,
            4100.0,
        );

        assert_eq!(mgr.tabs().len(), 5);

        // Close blank Tab 3 and pure-POST Tab 2 -> neither should be added to recently_closed
        mgr.close_index(3);
        mgr.close_index(2);
        assert_eq!(mgr.recently_closed().len(), 0);
        assert_eq!(mgr.tabs().len(), 3); // Remaining: [Tab0, Tab1, Tab4]

        // Close Tab 1 (at index 1), then close Tab 0 (at index 0)
        mgr.close_index(1);
        assert_eq!(mgr.recently_closed().len(), 1);
        mgr.close_index(0);
        assert_eq!(mgr.recently_closed().len(), 2);
        assert_eq!(mgr.tabs().len(), 1); // Only Tab 4 remains at index 0

        // First reopen (LIFO) must restore Tab 0 at its original index 0 with full 2-entry history and Y=2800
        let (_, pos0) = mgr.reopen_most_recent_closed_tab().expect("reopen Tab 0");
        assert_eq!(pos0, 0);
        assert_eq!(mgr.active_index(), 0);
        assert_eq!(
            mgr.active_tab().committed_url.as_deref(),
            Some("http://127.0.0.1:18923/page2")
        );
        assert_eq!(mgr.active_tab().title, "Tab0 Page 2");
        assert_eq!(mgr.active_tab().history.len(), 2);
        assert!(mgr.active_tab().can_go_back());
        assert_eq!(
            mgr.active_tab()
                .saved_scroll_for_url("http://127.0.0.1:18923/page2"),
            Some((0.0, 2800.0))
        );

        // Second reopen (LIFO) must restore Tab 1 at its original index 1, filtered back to its safe GET entry ("Safe GET Form" at Y=640)
        let (_, pos1) = mgr.reopen_most_recent_closed_tab().expect("reopen Tab 1");
        assert_eq!(pos1, 1);
        assert_eq!(mgr.active_index(), 1);
        assert_eq!(
            mgr.active_tab().committed_url.as_deref(),
            Some("http://127.0.0.1:18923/form_get")
        );
        assert_eq!(mgr.active_tab().title, "Safe GET Form");
        assert_eq!(mgr.active_tab().history.len(), 1);
        assert!(
            !mgr.active_tab()
                .history
                .current_entry()
                .unwrap()
                .non_reconstructible_post
        );
        assert_eq!(
            mgr.active_tab()
                .saved_scroll_for_url("http://127.0.0.1:18923/form_get"),
            Some((0.0, 640.0))
        );
    }

    #[test]
    fn test_recently_closed_capacity_and_memory_budget_eviction() {
        let mut mgr = TabManager::new();
        // Close 25 tabs and verify MAX_RECENTLY_CLOSED_TABS (16) cap evicts oldest entries 0..9
        for i in 0..25 {
            let url = format!("http://127.0.0.1:18923/cap_test?tab={i}");
            mgr.add_parked_tab_with_scroll(url, format!("Closed Tab {i}"), 0.0, (i * 100) as f64);
            let last_idx = mgr.tabs().len() - 1;
            mgr.close_index(last_idx);
        }
        assert_eq!(mgr.recently_closed().len(), MAX_RECENTLY_CLOSED_TABS);
        assert!(mgr.recently_closed_total_bytes() <= MAX_RECENTLY_CLOSED_TOTAL_BYTES);
        assert_eq!(
            mgr.recently_closed().front().unwrap().committed_url,
            "http://127.0.0.1:18923/cap_test?tab=9"
        );
        assert_eq!(
            mgr.recently_closed().back().unwrap().committed_url,
            "http://127.0.0.1:18923/cap_test?tab=24"
        );

        // Now enforce a tight 2,048-byte memory budget and verify older entries are evicted to stay under budget
        mgr.set_recently_closed_limits(MAX_RECENTLY_CLOSED_TABS, 2048);
        assert!(mgr.recently_closed_total_bytes() <= 2048);
        assert!(mgr.recently_closed().len() < MAX_RECENTLY_CLOSED_TABS);
        assert!(!mgr.recently_closed().is_empty());
        assert_eq!(
            mgr.recently_closed().back().unwrap().committed_url,
            "http://127.0.0.1:18923/cap_test?tab=24"
        );
    }

    #[test]
    fn test_stable_tab_id_lookup_across_reorder_close_and_reopen() {
        let mut mgr = TabManager::new();
        let id0 = mgr.tabs()[0].id;
        let id1 = mgr.add_parked_tab("https://example.com/1".into(), "Tab 1".into());
        let id2 = mgr.add_parked_tab("https://example.com/2".into(), "Tab 2".into());
        let id3 = mgr.add_parked_tab("https://example.com/3".into(), "Tab 3".into());

        assert_eq!(mgr.index_of_id(id0), Some(0));
        assert_eq!(mgr.index_of_id(id1), Some(1));
        assert_eq!(mgr.index_of_id(id2), Some(2));
        assert_eq!(mgr.index_of_id(id3), Some(3));

        // Reorder Tab 3 (index 3) to index 1
        assert!(mgr.move_tab(3, 1));
        assert_eq!(mgr.index_of_id(id0), Some(0));
        assert_eq!(mgr.index_of_id(id3), Some(1));
        assert_eq!(mgr.index_of_id(id1), Some(2));
        assert_eq!(mgr.index_of_id(id2), Some(3));

        // Close Tab 3 at index 1 and verify shifting indices still resolve by TabId accurately
        let (closed_id, _) = mgr.close_index(1);
        assert_eq!(closed_id, id3);
        assert_eq!(mgr.index_of_id(id3), None);
        assert_eq!(mgr.index_of_id(id0), Some(0));
        assert_eq!(mgr.index_of_id(id1), Some(1));
        assert_eq!(mgr.index_of_id(id2), Some(2));
    }

    #[test]
    fn test_tab_groups_collapse_keeps_parked_and_remove_keeps_tabs_open() {
        let mut mgr = TabManager::new();
        let id1 = mgr.add_parked_tab("https://example.com/g1".into(), "Group One".into());
        let id2 = mgr.add_parked_tab("https://example.com/g2".into(), "Group Two".into());
        let gid = mgr
            .create_group_with_tab(id1, "Work".into(), TabGroupColor::Sky)
            .expect("group created");
        assert!(mgr.move_tab_to_group(id2, Some(gid)));
        assert_eq!(mgr.tabs()[1].group_id, Some(gid));
        assert_eq!(mgr.tabs()[2].group_id, Some(gid));

        // Collapsing group must not wake parked tabs
        assert_eq!(mgr.toggle_group_collapsed(gid), Some(true));
        assert!(mgr.tabs()[1].is_parked);
        assert!(mgr.tabs()[2].is_parked);

        // Removing group must keep tabs open and clear their group_id
        assert!(mgr.remove_group(gid));
        assert!(mgr.groups().is_empty());
        assert_eq!(mgr.tabs().len(), 3);
        assert_eq!(mgr.tabs()[1].group_id, None);
        assert_eq!(mgr.tabs()[2].group_id, None);
    }

    #[test]
    fn test_tab_search_empty_query_orders_by_mru() {
        let mut mgr = TabManager::new();
        let id0 = mgr.tabs()[0].id;
        let id1 = mgr.add_parked_tab("https://example.com/1".into(), "Alpha".into());
        let id2 = mgr.add_parked_tab("https://example.com/2".into(), "Beta".into());
        assert!(mgr.select_index(1)); // Activate Alpha (id1)
        assert!(mgr.select_index(0)); // Activate id0 most recently

        let mru = mgr.search_tabs("");
        assert_eq!(mru.len(), 3);
        assert_eq!(mgr.tabs()[mru[0].0].id, id0);
        assert_eq!(mgr.tabs()[mru[1].0].id, id1);
        assert_eq!(mgr.tabs()[mru[2].0].id, id2);
    }

    #[test]
    fn test_keep_awake_limit_and_workspace_state_swap() {
        let mut mgr = TabManager::new();
        let id0 = mgr.tabs()[0].id;
        let id1 = mgr.add_parked_tab("https://example.com/1".into(), "One".into());
        let id2 = mgr.add_parked_tab("https://example.com/2".into(), "Two".into());
        let id3 = mgr.add_parked_tab("https://example.com/3".into(), "Three".into());

        assert_eq!(mgr.set_keep_awake(id0, true), Ok(true));
        assert_eq!(mgr.set_keep_awake(id1, true), Ok(true));
        assert_eq!(mgr.set_keep_awake(id2, true), Ok(true));
        assert!(mgr.set_keep_awake(id3, true).is_err());
        assert_eq!(mgr.retained_awake_count(), 3);
        assert_eq!(mgr.set_keep_awake(id1, false), Ok(false));
        assert_eq!(mgr.set_keep_awake(id3, true), Ok(true));

        let (ws1_tabs, ws1_groups, ws1_idx) = mgr.snapshot_workspace_state();
        mgr.load_workspace_state(Vec::new(), Vec::new(), 0);
        assert_eq!(mgr.tabs().len(), 1);
        mgr.load_workspace_state(ws1_tabs, ws1_groups, ws1_idx);
        assert_eq!(mgr.tabs().len(), 4);
        assert!(mgr.tabs()[1].is_parked);
    }

    #[test]
    fn test_superseded_navigation_id_cannot_overwrite_reload() {
        let mut tab = TabRecord::new_blank(1);
        tab.note_navigation_starting(101);
        assert!(!tab.should_ignore_navigation_completed(101, true, 0));

        // User triggers reload while nav 101 was active
        tab.begin_reload_nav_tracking();
        // Aborted pre-reload callback before new NavigationStarting arrives
        assert!(tab.should_ignore_navigation_completed(101, false, 9));
        assert!(tab.should_ignore_navigation_completed(0, false, 14));

        // New reload NavigationStarting arrives with id 102
        tab.note_navigation_starting(102);
        // Stale completion for 101 must be ignored
        assert!(tab.should_ignore_navigation_completed(101, false, 9));
        assert!(tab.should_ignore_navigation_completed(101, true, 0));
        // Latest reload 102 is accepted
        assert!(!tab.should_ignore_navigation_completed(102, true, 0));
        assert!(!tab.should_ignore_navigation_completed(102, false, 7));
    }

    #[test]
    fn test_waking_parked_tab_clears_parked_and_error_state() {
        let mut tab = TabRecord::new_blank(1);
        let url = "https://mail.google.com/mail/u/0/#inbox".to_string();
        tab.update_committed_url(url.clone());
        tab.is_parked = true;
        tab.set_error_for_url(Some(&url), "Navigation timed out".to_string());
        assert!(matches!(tab.visual_state, TabVisualState::Error(_)));
        assert_eq!(tab.target_url(), Some(url.as_str()));

        tab.begin_navigation(url.clone());
        assert!(!tab.is_parked);
        assert!(tab.failed_url.is_none());
        assert_eq!(tab.visual_state, TabVisualState::Loading);
        assert_eq!(tab.pending_url.as_deref(), Some(url.as_str()));
    }
}
