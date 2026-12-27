//! Per-account tabs, kept in pure Rust so the rules are unit-testable.
//!
//! A tab always belongs to exactly one account and therefore always uses
//! that account's WebKit `NetworkSession`. Tabs never share a session
//! across accounts, and closing a tab never closes another account's tabs.

use crate::url_policy::normalize_web_url;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// One browser tab. `title` is display-only; `url` is the last known URL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tab {
    pub id: String,
    pub account_id: String,
    pub title: String,
    pub url: String,
    /// True when this tab is the split view's secondary tab. Secondary
    /// tabs are never persisted: they are recreated on demand by the
    /// split view, so saving one would restore it as a primary tab and
    /// then duplicate it when the split view reopens. Older saved
    /// configs have no such tab, so this defaults to false.
    #[serde(default)]
    pub is_secondary: bool,
}

impl Tab {
    pub fn new(account_id: &str, url: &str) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            account_id: account_id.to_owned(),
            title: String::new(),
            url: url.to_owned(),
            is_secondary: false,
        }
    }

    pub fn display_title(&self) -> String {
        if self.title.trim().is_empty() {
            self.url.clone()
        } else {
            self.title.clone()
        }
    }

    /// Short display title for the tab bar: at most 24 characters,
    /// with an ellipsis when the title is longer. The tab label
    /// itself also ellipsizes, so this is a second line of defence
    /// against a tab bar that overflows the stage.
    pub fn short_display_title(&self) -> String {
        let title = self.display_title();
        let mut chars = title.chars();
        let short: String = chars.by_ref().take(24).collect();
        if chars.next().is_some() {
            format!("{short}…")
        } else {
            short
        }
    }
}

/// In-memory tab list for one account, with the active tab tracked.
#[derive(Debug, Default, Clone)]
pub struct TabList {
    tabs: Vec<Tab>,
    active_id: Option<String>,
}

impl TabList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    pub fn active(&self) -> Option<&Tab> {
        self.active_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|tab| tab.id == id))
    }

    /// Open a new tab and make it active.
    pub fn open(&mut self, account_id: &str, url: &str) -> Tab {
        let tab = Tab::new(account_id, url);
        self.active_id = Some(tab.id.clone());
        self.tabs.push(tab.clone());
        tab
    }

    /// Open a tab for the split view's secondary pane and mark it
    /// secondary, so `snapshot` leaves it out of what gets persisted.
    pub fn open_secondary(&mut self, account_id: &str, url: &str) -> Tab {
        let mut tab = self.open(account_id, url);
        tab.is_secondary = true;
        self.mark_secondary(&tab.id);
        tab
    }

    /// Mark an existing tab as the split view's secondary tab.
    /// Returns false when the tab is not in this list.
    pub fn mark_secondary(&mut self, tab_id: &str) -> bool {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            tab.is_secondary = true;
            true
        } else {
            false
        }
    }

    /// First primary tab whose URL is the same account URL, ignoring
    /// spelling differences such as a missing trailing slash. The
    /// split view uses this to adopt a tab restored from an older
    /// snapshot (where the secondary tab was saved as a primary tab)
    /// instead of opening a duplicate tab for the same URL. Tabs
    /// already marked secondary are never offered.
    pub fn find_by_url(&self, url: &str) -> Option<Tab> {
        let wanted = normalize_web_url(url).ok();
        self.tabs
            .iter()
            .filter(|tab| !tab.is_secondary)
            .find(|tab| {
                if tab.url == url {
                    return true;
                }
                match (&wanted, normalize_web_url(&tab.url).ok()) {
                    (Some(wanted), Some(found)) => wanted == &found,
                    _ => false,
                }
            })
            .cloned()
    }

    /// Switch to an existing tab. Returns false when the tab is not in
    /// this list, so a caller can never activate another account's tab.
    pub fn switch(&mut self, tab_id: &str) -> bool {
        if self.tabs.iter().any(|tab| tab.id == tab_id) {
            self.active_id = Some(tab_id.to_owned());
            true
        } else {
            false
        }
    }

    /// Close a tab. The next tab becomes active; closing the last tab
    /// leaves the list empty and clears the active tab.
    pub fn close(&mut self, tab_id: &str) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return false;
        };
        let was_active = self.active_id.as_deref() == Some(tab_id);
        self.tabs.remove(index);
        if was_active {
            self.active_id = self
                .tabs
                .get(index)
                .or_else(|| self.tabs.last())
                .map(|tab| tab.id.clone());
        }
        true
    }

    /// Move to the next tab, wrapping from the last tab to the first.
    /// Returns false when there are no tabs. This is how Ctrl+Tab
    /// switches tabs now that there is no tab bar in the header.
    pub fn cycle_next(&mut self) -> bool {
        self.cycle(1)
    }

    /// Move to the previous tab, wrapping from the first tab to the last.
    /// Returns false when there are no tabs.
    pub fn cycle_prev(&mut self) -> bool {
        self.cycle(-1)
    }

    fn cycle(&mut self, step: isize) -> bool {
        if self.tabs.is_empty() {
            return false;
        }
        let current = self
            .active_id
            .as_deref()
            .and_then(|id| self.tabs.iter().position(|tab| tab.id == id))
            .unwrap_or(0);
        let len = self.tabs.len() as isize;
        let next = (current as isize + step).rem_euclid(len) as usize;
        self.active_id = Some(self.tabs[next].id.clone());
        true
    }

    /// Insert a previously saved tab with its original id, title and
    /// URL, for example when restoring tabs after a restart. The
    /// tab is not made active; callers activate it explicitly.
    /// Returns false when a tab with that id already exists, or when
    /// the tab belongs to another account.
    pub fn restore(&mut self, account_id: &str, tab: Tab) -> bool {
        if tab.account_id != account_id {
            return false;
        }
        if self.tabs.iter().any(|existing| existing.id == tab.id) {
            return false;
        }
        self.tabs.push(tab);
        true
    }

    /// Snapshot of every primary tab plus the active tab id, for
    /// persistence. Tabs are returned in open order. The split view's
    /// secondary tab is left out: it is recreated on demand, and
    /// saving it would restore it as a primary tab and then duplicate
    /// it when the split view reopens. The active id is kept only
    /// when it names a surviving primary tab, and otherwise falls
    /// back to the last primary tab.
    pub fn snapshot(&self) -> (Vec<Tab>, Option<String>) {
        let tabs: Vec<Tab> = self
            .tabs
            .iter()
            .filter(|tab| !tab.is_secondary)
            .cloned()
            .collect();
        let active_id = self
            .active_id
            .clone()
            .filter(|id| tabs.iter().any(|tab| &tab.id == id))
            .or_else(|| tabs.last().map(|tab| tab.id.clone()));
        (tabs, active_id)
    }

    /// Rebuild a list from a persisted snapshot. Tabs for another
    /// account and duplicate ids are dropped; the active id is kept
    /// only when it names one of the restored tabs.
    pub fn from_snapshot(account_id: &str, tabs: Vec<Tab>, active_id: Option<String>) -> Self {
        let mut list = Self::new();
        let mut seen = std::collections::HashSet::new();
        for mut tab in tabs {
            if tab.account_id != account_id || tab.url.trim().is_empty() {
                continue;
            }
            if !seen.insert(tab.id.clone()) {
                continue;
            }
            tab.title = tab.title.chars().take(120).collect();
            list.tabs.push(tab);
        }
        list.active_id = active_id.filter(|id| list.tabs.iter().any(|tab| &tab.id == id));
        if list.active_id.is_none() {
            list.active_id = list.tabs.last().map(|tab| tab.id.clone());
        }
        list
    }

    pub fn set_title(&mut self, tab_id: &str, title: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            tab.title = title.chars().take(120).collect();
        }
    }

    pub fn set_url(&mut self, tab_id: &str, url: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            tab.url = url.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_switch_close_keeps_one_active_tab() {
        let mut list = TabList::new();
        let first = list.open("acc-a", "https://muse.ai");
        let second = list.open("acc-a", "https://chatgpt.com");
        assert_eq!(list.active_id(), Some(second.id.as_str()));
        assert!(list.switch(&first.id));
        assert_eq!(list.active_id(), Some(first.id.as_str()));
        assert!(!list.switch("missing"));
        assert!(list.close(&first.id));
        assert_eq!(list.active_id(), Some(second.id.as_str()));
        assert!(list.close(&second.id));
        assert!(list.tabs().is_empty());
        assert_eq!(list.active_id(), None);
    }

    #[test]
    fn tab_display_title_falls_back_to_url() {
        let tab = Tab::new("acc-a", "https://muse.ai");
        assert_eq!(tab.display_title(), "https://muse.ai");
        let mut list = TabList::new();
        let tab = list.open("acc-a", "https://muse.ai");
        list.set_title(&tab.id, "Muse chat");
        assert_eq!(list.active().unwrap().display_title(), "Muse chat");
    }

    #[test]
    fn cycle_next_and_prev_wrap_around_without_a_tab_bar() {
        let mut list = TabList::new();
        assert!(!list.cycle_next());
        assert!(!list.cycle_prev());
        let first = list.open("acc-a", "https://muse.ai");
        let second = list.open("acc-a", "https://chatgpt.com");
        let third = list.open("acc-a", "https://claude.ai");
        assert_eq!(list.active_id(), Some(third.id.as_str()));
        assert!(list.cycle_next());
        assert_eq!(list.active_id(), Some(first.id.as_str()));
        assert!(list.cycle_prev());
        assert_eq!(list.active_id(), Some(third.id.as_str()));
        assert!(list.cycle_prev());
        assert_eq!(list.active_id(), Some(second.id.as_str()));
    }

    #[test]
    fn short_display_title_truncates_long_titles_with_ellipsis() {
        let mut tab = Tab::new("acc-a", "https://example.test/page");
        tab.title = "012345678901234567890123456789".to_owned();
        assert_eq!(tab.short_display_title(), "012345678901234567890123…");
        let short = Tab::new("acc-a", "https://muse.ai");
        assert_eq!(short.short_display_title(), "https://muse.ai");
    }

    #[test]
    fn snapshot_round_trips_and_drops_foreign_or_duplicate_tabs() {
        let mut list = TabList::new();
        let first = list.open("acc-a", "https://muse.ai");
        list.set_title(&first.id, "Muse chat");
        let second = list.open("acc-a", "https://claude.ai");
        let (tabs, active) = list.snapshot();
        assert_eq!(tabs.len(), 2);
        assert_eq!(active, Some(second.id.clone()));

        // A foreign tab, a duplicate id and an empty URL are dropped.
        let mut saved = tabs.clone();
        saved.push(Tab::new("acc-b", "https://example.com"));
        saved.push(tabs[0].clone());
        saved.push(Tab {
            id: Uuid::new_v4().to_string(),
            account_id: "acc-a".to_owned(),
            title: String::new(),
            url: String::new(),
            is_secondary: false,
        });
        let restored = TabList::from_snapshot("acc-a", saved, active);
        assert_eq!(restored.tabs().len(), 2);
        assert_eq!(restored.active_id(), Some(second.id.as_str()));
        assert_eq!(restored.tabs()[0].title, "Muse chat");
    }

    #[test]
    fn restore_rejects_wrong_account_and_duplicate_ids() {
        let mut list = TabList::new();
        let tab = Tab::new("acc-a", "https://muse.ai");
        assert!(!list.restore("acc-b", tab.clone()));
        assert!(list.restore("acc-a", tab.clone()));
        assert!(!list.restore("acc-a", tab));
        assert_eq!(list.tabs().len(), 1);
    }

    #[test]
    fn snapshot_excludes_the_secondary_tab_and_keeps_a_primary_active() {
        let mut list = TabList::new();
        let first = list.open("acc-a", "https://muse.ai");
        let second = list.open("acc-a", "https://claude.ai");
        let secondary = list.open_secondary("acc-a", "https://chatgpt.com");
        // Opening the secondary tab made it active, as before.
        assert_eq!(list.active_id(), Some(secondary.id.as_str()));
        let (tabs, active) = list.snapshot();
        assert_eq!(tabs.len(), 2);
        assert!(tabs.iter().all(|tab| !tab.is_secondary));
        assert_eq!(tabs[0].id, first.id);
        // The saved active tab falls back to the last primary tab.
        assert_eq!(active, Some(second.id.clone()));
    }

    #[test]
    fn mark_secondary_keeps_the_tab_in_the_list_but_out_of_the_snapshot() {
        let mut list = TabList::new();
        let first = list.open("acc-a", "https://muse.ai");
        let second = list.open("acc-a", "https://claude.ai");
        assert!(list.mark_secondary(&first.id));
        assert!(!list.mark_secondary("missing"));
        assert_eq!(list.tabs().len(), 2);
        let (tabs, _) = list.snapshot();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].id, second.id);
    }

    #[test]
    fn restart_after_split_does_not_restore_the_secondary_tab() {
        let mut list = TabList::new();
        let primary = list.open("acc-a", "https://muse.ai");
        list.open_secondary("acc-a", "https://chatgpt.com");
        let (saved, active) = list.snapshot();
        assert_eq!(saved.len(), 1);
        let restored = TabList::from_snapshot("acc-a", saved, active);
        assert_eq!(restored.tabs().len(), 1);
        assert_eq!(restored.tabs()[0].id, primary.id);
        // Nothing with the split URL is restored, so the split view
        // opens exactly one fresh tab for it instead of duplicating.
        assert!(restored.find_by_url("https://chatgpt.com").is_none());
    }

    #[test]
    fn find_by_url_matches_spelling_variants_and_skips_secondary_tabs() {
        let mut list = TabList::new();
        let tab = list.open("acc-a", "https://muse.ai");
        assert_eq!(
            list.find_by_url("https://muse.ai/").map(|found| found.id),
            Some(tab.id.clone())
        );
        assert_eq!(
            list.find_by_url("https://muse.ai").map(|found| found.id),
            Some(tab.id.clone())
        );
        assert!(list.find_by_url("https://chatgpt.com").is_none());
        list.open_secondary("acc-a", "https://claude.ai");
        assert!(list.find_by_url("https://claude.ai").is_none());
        assert!(list.find_by_url("https://claude.ai/").is_none());
    }
}
