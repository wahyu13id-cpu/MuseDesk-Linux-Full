use crate::{
    context_cards::ContextCard, downloads::DownloadRecord, presets::SplitState, tabs::Tab,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default = "default_zoom")]
    pub zoom_factor: f64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub note: String,
    /// Audio muted for this account's WebViews. Stored per account
    /// so a muted account stays muted after a restart.
    #[serde(default)]
    pub muted: bool,
    pub created_at: u64,
}

impl Account {
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            url: url.into(),
            group: None,
            proxy_url: String::new(),
            zoom_factor: 1.0,
            pinned: false,
            note: String::new(),
            muted: false,
            created_at: now_millis(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    pub fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_config_version")]
    pub version: u32,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub active_account_id: Option<String>,
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default)]
    pub split: SplitState,
    #[serde(default)]
    pub context_cards: Vec<ContextCard>,
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub group_filter: Option<String>,
    /// Tabs saved per account so they survive a restart. Each tab
    /// keeps its original id, title and last URL; tabs whose
    /// account no longer exists are dropped by `normalize`.
    #[serde(default)]
    pub saved_tabs: Vec<Tab>,
    /// Active tab id per account id, matching `saved_tabs`.
    #[serde(default)]
    pub active_tab_by_account: BTreeMap<String, String>,
    /// Finished/failed downloads, newest first, capped in code.
    /// This is the history the Downloads dialog shows.
    #[serde(default)]
    pub download_history: Vec<DownloadRecord>,
    /// Groups the user hibernated manually. Hibernated accounts
    /// keep their tabs saved but have no live WebView until woken.
    #[serde(default)]
    pub hibernated_groups: Vec<String>,
    /// Last important status message (download finished/failed,
    /// broadcast result, error), kept so it is not lost when the
    /// floating pill hides.
    #[serde(default)]
    pub last_important_status: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let first = Account::new("Muse 1", "https://muse.ai");
        let second = Account::new("Muse 2", "https://muse.ai");
        Self {
            version: default_config_version(),
            active_account_id: Some(first.id.clone()),
            accounts: vec![first, second],
            theme: ThemePreference::System,
            split: SplitState::default(),
            context_cards: Vec::new(),
            download_dir: String::new(),
            group_filter: None,
            saved_tabs: Vec::new(),
            active_tab_by_account: BTreeMap::new(),
            download_history: Vec::new(),
            hibernated_groups: Vec::new(),
            last_important_status: String::new(),
        }
    }
}

impl AppConfig {
    pub fn normalize(&mut self) {
        self.version = default_config_version();
        let mut seen_ids = HashSet::new();
        for (index, account) in self.accounts.iter_mut().enumerate() {
            let parsed_id = Uuid::parse_str(&account.id).ok();
            if parsed_id.is_none_or(|id| !seen_ids.insert(id)) {
                account.id = Uuid::new_v4().to_string();
                seen_ids.insert(Uuid::parse_str(&account.id).expect("new UUID is valid"));
            } else if let Some(id) = parsed_id {
                account.id = id.to_string();
            }
            if account.name.trim().is_empty() {
                account.name = format!("Muse {}", index + 1);
            }
            if !account.zoom_factor.is_finite() || !(0.5..=2.0).contains(&account.zoom_factor) {
                account.zoom_factor = 1.0;
            }
            account.group = account
                .group
                .take()
                .map(|group| group.trim().to_owned())
                .filter(|group| !group.is_empty());
            account.proxy_url = account.proxy_url.trim().to_owned();
            account.note = account.note.chars().take(500).collect();
        }
        self.split.normalize();
        if self
            .split
            .left_account_id
            .as_ref()
            .is_some_and(|id| !self.accounts.iter().any(|account| &account.id == id))
        {
            self.split.left_account_id = None;
            self.split.enabled = false;
        }
        if self
            .split
            .right_account_id
            .as_ref()
            .is_some_and(|id| !self.accounts.iter().any(|account| &account.id == id))
        {
            self.split.right_account_id = None;
            self.split.enabled = false;
        }
        self.context_cards
            .retain(|card| !card.body.trim().is_empty() && !card.title.trim().is_empty());
        // Saved tabs: keep only tabs for accounts that still exist,
        // with a non-empty URL, deduplicated by id. A tab's title is
        // display-only and is capped by TabList on restore.
        let mut seen_tab_ids = HashSet::new();
        self.saved_tabs.retain(|tab| {
            !tab.url.trim().is_empty()
                && self
                    .accounts
                    .iter()
                    .any(|account| account.id == tab.account_id)
                && seen_tab_ids.insert(tab.id.clone())
        });
        self.active_tab_by_account.retain(|account_id, tab_id| {
            self.accounts
                .iter()
                .any(|account| &account.id == account_id)
                && self
                    .saved_tabs
                    .iter()
                    .any(|tab| &tab.id == tab_id && &tab.account_id == account_id)
        });
        self.download_history
            .truncate(crate::downloads::MAX_DOWNLOAD_HISTORY);
        self.hibernated_groups.retain(|group| {
            self.accounts
                .iter()
                .any(|account| account.group.as_deref() == Some(group.as_str()))
        });
        self.hibernated_groups.sort();
        self.hibernated_groups.dedup();
        self.last_important_status = self
            .last_important_status
            .chars()
            .take(500)
            .collect::<String>()
            .trim()
            .to_owned();
        self.group_filter = self
            .group_filter
            .take()
            .map(|filter| filter.trim().to_owned())
            .filter(|filter| !filter.is_empty());
        if !self
            .active_account_id
            .as_ref()
            .is_some_and(|id| self.accounts.iter().any(|account| &account.id == id))
        {
            self.active_account_id = self.accounts.first().map(|account| account.id.clone());
        }
    }
}

fn default_zoom() -> f64 {
    1.0
}

fn default_config_version() -> u32 {
    1
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_replaces_unsafe_and_duplicate_account_ids() {
        let mut config = AppConfig::default();
        config.accounts[0].id = "../../outside".to_owned();
        config.accounts[1].id = config.accounts[0].id.clone();
        config.normalize();

        assert_ne!(config.accounts[0].id, config.accounts[1].id);
        assert!(
            config
                .accounts
                .iter()
                .all(|account| Uuid::parse_str(&account.id).is_ok())
        );
    }

    #[test]
    fn normalize_prunes_saved_tabs_downloads_and_hibernated_groups() {
        let mut config = AppConfig::default();
        let first_id = config.accounts[0].id.clone();
        let tab = crate::tabs::Tab::new(&first_id, "https://muse.ai");
        let foreign = crate::tabs::Tab::new("missing-account", "https://example.com");
        let empty = crate::tabs::Tab::new(&first_id, "");
        config.saved_tabs = vec![tab.clone(), tab.clone(), foreign, empty];
        config
            .active_tab_by_account
            .insert(first_id.clone(), tab.id.clone());
        config
            .active_tab_by_account
            .insert("missing-account".to_owned(), "nope".to_owned());
        config.download_history = (0..25)
            .map(|i| {
                crate::downloads::DownloadRecord::finished(
                    &format!("f{i}.txt"),
                    std::path::Path::new(&format!("/tmp/f{i}.txt")),
                )
            })
            .collect();
        config.hibernated_groups = vec!["Work".to_owned(), "Ghost".to_owned(), "Work".to_owned()];
        config.accounts[0].group = Some("Work".to_owned());
        config.last_important_status = "  Download finished: f.txt  ".to_owned();
        config.normalize();
        assert_eq!(config.saved_tabs.len(), 1);
        assert_eq!(config.saved_tabs[0].id, tab.id);
        assert_eq!(config.active_tab_by_account.len(), 1);
        assert_eq!(
            config.download_history.len(),
            crate::downloads::MAX_DOWNLOAD_HISTORY
        );
        assert_eq!(config.hibernated_groups, vec!["Work".to_owned()]);
        assert_eq!(config.last_important_status, "Download finished: f.txt");
    }

    #[test]
    fn legacy_config_without_new_fields_defaults_cleanly() {
        let json = r#"{"version":1,"accounts":[],"theme":"system","split":{"enabled":false,"ratio":0.5},"context_cards":[],"download_dir":"","group_filter":null}"#;
        let config: AppConfig = serde_json::from_str(json).expect("legacy config parses");
        assert!(config.saved_tabs.is_empty());
        assert!(config.download_history.is_empty());
        assert!(config.hibernated_groups.is_empty());
        assert!(config.accounts.iter().all(|account| !account.muted));
    }
}
