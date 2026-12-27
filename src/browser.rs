use crate::{
    downloads::{
        DownloadHistory, DownloadRecord, plan_download, progress_fraction, safe_file_name,
    },
    notify,
    tabs::{Tab, TabList},
    url_policy::{WebUrlError, normalize_web_url},
};
use crate::{model::Account, storage::ProfileRoots};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};
use thiserror::Error;
use uuid::Uuid;
use webkit6::{NetworkSession, WebView, prelude::*};

#[derive(Debug, Error)]
pub enum BrowserError {
    #[error("could not create account profile directories: {0}")]
    Io(#[from] std::io::Error),
    #[error("account ID is not a valid UUID")]
    InvalidAccountId,
    #[error("account URL is invalid: {0}")]
    InvalidUrl(#[from] WebUrlError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Primary,
    Secondary,
}

/// Callback invoked when the active tab's title changes, so the
/// UI layer can rebuild the tab bar with the live title.
type TitleChangedCallback = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
/// Callback invoked with (account id, new zoom level) when the
/// context-menu zoom changes, so the UI layer can persist it.
type ZoomChangedCallback = Rc<RefCell<Option<Rc<dyn Fn(String, f64)>>>>;
/// Callback invoked when a download finishes or fails, so the UI
/// layer can persist the record in the download history.
type DownloadRecordCallback = Rc<RefCell<Option<Rc<dyn Fn(DownloadRecord)>>>>;

struct TabEntry {
    account_id: String,
    pane: Pane,
    view: WebView,
}

pub struct BrowserRegistry {
    primary_stack: gtk4::Stack,
    secondary_stack: Option<gtk4::Stack>,
    application: gtk4::Application,
    popup_windows: Rc<RefCell<Vec<(String, gtk4::ApplicationWindow)>>>,
    sessions: HashMap<String, NetworkSession>,
    tabs: HashMap<String, TabEntry>,
    tab_lists: HashMap<String, TabList>,
    secondary_tab: HashMap<String, String>,
    active_account_id: Option<String>,
    status_active_account_id: Rc<RefCell<Option<String>>>,
    download_dir: PathBuf,
    last_download: Rc<RefCell<Option<PathBuf>>>,
    download_history: Rc<RefCell<DownloadHistory>>,
    /// Account ids with an active download right now. A hibernate
    /// request is refused while an account is in this set.
    downloading_accounts: Rc<RefCell<HashSet<String>>>,
    /// Accounts whose WebViews were removed by manual hibernation.
    /// Their TabLists (titles + URLs) are kept, so waking recreates
    /// the views from the saved tabs.
    hibernated: HashSet<String>,
    /// Called (deferred to idle by the UI layer) when the active
    /// tab's title changes, so the tab bar shows the live title
    /// instead of the stale URL it was opened with.
    title_changed: TitleChangedCallback,
    zoom_changed: ZoomChangedCallback,
    download_recorded: DownloadRecordCallback,
}

impl BrowserRegistry {
    pub fn new(stack: gtk4::Stack, application: gtk4::Application) -> Self {
        Self {
            primary_stack: stack,
            secondary_stack: None,
            application,
            popup_windows: Rc::new(RefCell::new(Vec::new())),
            sessions: HashMap::new(),
            tabs: HashMap::new(),
            tab_lists: HashMap::new(),
            secondary_tab: HashMap::new(),
            active_account_id: None,
            status_active_account_id: Rc::new(RefCell::new(None)),
            download_dir: default_download_dir(),
            last_download: Rc::new(RefCell::new(None)),
            download_history: Rc::new(RefCell::new(DownloadHistory::new())),
            downloading_accounts: Rc::new(RefCell::new(HashSet::new())),
            hibernated: HashSet::new(),
            title_changed: Rc::new(RefCell::new(None)),
            zoom_changed: Rc::new(RefCell::new(None)),
            download_recorded: Rc::new(RefCell::new(None)),
        }
    }

    pub fn set_title_changed_callback(&mut self, callback: Rc<dyn Fn()>) {
        *self.title_changed.borrow_mut() = Some(callback);
    }

    pub fn set_zoom_changed_callback(&mut self, callback: Rc<dyn Fn(String, f64)>) {
        *self.zoom_changed.borrow_mut() = Some(callback);
    }

    pub fn set_download_recorded_callback(&mut self, callback: Rc<dyn Fn(DownloadRecord)>) {
        *self.download_recorded.borrow_mut() = Some(callback);
    }

    pub fn set_secondary_stack(&mut self, stack: gtk4::Stack) {
        self.secondary_stack = Some(stack);
    }

    pub fn set_download_dir(&mut self, dir: PathBuf) {
        self.download_dir = dir;
    }

    pub fn download_dir(&self) -> &Path {
        &self.download_dir
    }

    pub fn last_download(&self) -> Option<PathBuf> {
        self.last_download.borrow().clone()
    }

    pub fn is_hibernated(&self, account_id: &str) -> bool {
        self.hibernated.contains(account_id)
    }

    /// True when an account must not be hibernated: one of its
    /// views is still loading, or it has a download in progress.
    /// Playing audio alone is not busy: a muted or finished reply
    /// can still be playing audio, and hibernating it loses nothing
    /// the user typed.
    pub fn is_busy(&self, account_id: &str) -> bool {
        if self.downloading_accounts.borrow().contains(account_id) {
            return true;
        }
        self.tabs
            .values()
            .any(|entry| entry.account_id == account_id && entry.view.is_loading())
    }

    /// Mute or unmute every live view of one account. The persisted
    /// `Account.muted` flag is owned by the UI layer; this only
    /// applies it to the views that exist right now.
    pub fn set_muted_for_account(&self, account_id: &str, muted: bool) {
        for entry in self.tabs.values() {
            if entry.account_id == account_id {
                entry.view.set_is_muted(muted);
            }
        }
    }

    /// Snapshot of every account's tabs, for persistence across
    /// restarts. Returns (tabs in open order, active tab per account).
    pub fn snapshot_tabs(&self) -> (Vec<Tab>, BTreeMap<String, String>) {
        let mut tabs = Vec::new();
        let mut active = BTreeMap::new();
        for (account_id, list) in &self.tab_lists {
            let (tabs_for_account, active_id) = list.snapshot();
            tabs.extend(tabs_for_account);
            if let Some(id) = active_id {
                active.insert(account_id.clone(), id);
            }
        }
        (tabs, active)
    }

    /// The in-memory download history (newest first), as shown by
    /// the Downloads dialog. The same records are persisted to
    /// config through the download-recorded callback.
    pub fn download_history_records(&self) -> Vec<DownloadRecord> {
        self.download_history.borrow().records().to_vec()
    }

    /// The latest finished download, if any.
    pub fn latest_finished_download(&self) -> Option<DownloadRecord> {
        self.download_history.borrow().latest_finished().cloned()
    }

    /// Clear the in-memory download history (used together with
    /// clearing the persisted history from the Downloads dialog).
    pub fn clear_download_history(&mut self) {
        self.download_history.borrow_mut().clear();
    }

    fn session_for(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
    ) -> Result<NetworkSession, BrowserError> {
        if let Some(session) = self.sessions.get(&account.id) {
            return Ok(session.clone());
        }
        let profile_id = Uuid::parse_str(&account.id)
            .map_err(|_| BrowserError::InvalidAccountId)?
            .to_string();
        let data_dir_path = roots.data.join(&profile_id);
        let cache_dir = roots.cache.join(&profile_id);
        fs::create_dir_all(&data_dir_path)?;
        fs::create_dir_all(&cache_dir)?;
        let session = NetworkSession::new(
            Some(&path_string(&data_dir_path)),
            Some(&path_string(&cache_dir)),
        );
        configure_cookie_persistence(&session, &data_dir_path);
        apply_proxy_to_session(&session, &account.proxy_url);
        self.sessions.insert(account.id.clone(), session.clone());
        Ok(session)
    }

    /// Re-apply an account's proxy to its (already existing) session,
    /// for example after the user changes the proxy in the dialog.
    pub fn apply_proxy_for_account(&self, account_id: &str, proxy_url: &str) {
        if let Some(session) = self.sessions.get(account_id) {
            apply_proxy_to_session(session, proxy_url);
        }
    }

    fn create_tab_view(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
        url: &str,
        pane: Pane,
        restore: Option<&Tab>,
    ) -> Result<String, BrowserError> {
        let is_new_session = !self.sessions.contains_key(&account.id);
        let session = self.session_for(account, roots)?;
        let account_url = normalize_web_url(url)?;
        #[allow(clippy::unwrap_or_default)]
        let tab_id = match restore {
            Some(saved) => {
                let restored = self
                    .tab_lists
                    .entry(account.id.clone())
                    .or_insert_with(TabList::new)
                    .restore(&account.id, saved.clone());
                if restored {
                    saved.id.clone()
                } else {
                    self.tab_lists
                        .get_mut(&account.id)
                        .expect("tab list exists")
                        .open(&account.id, account_url.as_str())
                        .id
                }
            }
            None => {
                let list = self
                    .tab_lists
                    .entry(account.id.clone())
                    .or_insert_with(TabList::new);
                if pane == Pane::Secondary {
                    list.open_secondary(&account.id, account_url.as_str()).id
                } else {
                    list.open(&account.id, account_url.as_str()).id
                }
            }
        };
        // The split view's secondary tab lives in the same per-account
        // list as the primary tabs, but it is marked secondary so the
        // snapshot leaves it out of what gets persisted: saving it
        // would restore it as a primary tab and then duplicate it when
        // the split view reopens.
        if pane == Pane::Secondary {
            if let Some(list) = self.tab_lists.get_mut(&account.id) {
                list.mark_secondary(&tab_id);
            }
        }
        let view = WebView::builder().network_session(&session).build();
        configure_navigation_policy(&view);
        configure_popup_handling(
            &view,
            &session,
            Rc::downgrade(&self.popup_windows),
            self.application.clone(),
            &account.id,
        );
        configure_load_status(
            &view,
            &account.id,
            &account.name,
            Rc::clone(&self.status_active_account_id),
            status.clone(),
            self.application.clone(),
            Rc::clone(&self.title_changed),
        );
        // Downloads are a session signal: connect once per new session.
        if is_new_session {
            configure_downloads(
                &session,
                self.download_dir.clone(),
                Rc::clone(&self.last_download),
                Rc::clone(&self.download_history),
                Rc::clone(&self.download_recorded),
                Rc::clone(&self.downloading_accounts),
                account.id.clone(),
                status.clone(),
            );
        }
        configure_context_menu(&view, &account.id, Rc::clone(&self.zoom_changed));
        view.set_hexpand(true);
        view.set_vexpand(true);
        view.set_zoom_level(account.zoom_factor);
        view.set_is_muted(account.muted);
        view.load_uri(account_url.as_str());
        let stack = match pane {
            Pane::Primary => &self.primary_stack,
            Pane::Secondary => self.secondary_stack.as_ref().unwrap_or(&self.primary_stack),
        };
        stack.add_named(&view, Some(&tab_id));
        self.tabs.insert(
            tab_id.clone(),
            TabEntry {
                account_id: account.id.clone(),
                pane,
                view,
            },
        );
        Ok(tab_id)
    }

    pub fn activate(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
    ) -> Result<(), BrowserError> {
        // A hibernated account, or one whose tabs were restored from
        // config but have no live views yet, is woken by recreating
        // its saved tabs instead of opening a fresh account URL.
        if self.hibernated.contains(&account.id)
            || (self
                .tab_lists
                .get(&account.id)
                .is_some_and(|list| !list.tabs().is_empty())
                && !self
                    .tabs
                    .values()
                    .any(|entry| entry.account_id == account.id))
        {
            let saved = self
                .tab_lists
                .get(&account.id)
                .map(|list| list.tabs().to_vec())
                .unwrap_or_default();
            let active = self.active_tab_id(&account.id);
            self.hibernated.remove(&account.id);
            if !saved.is_empty() {
                return self.restore_tabs(account, roots, status, &saved, active.as_deref());
            }
        }
        // The active tab may be the split view's secondary tab (it was
        // made active when it was opened, or adopted from an older
        // snapshot); that view lives in the secondary stack, so show a
        // live primary tab instead, and only open a fresh tab when the
        // account has no live primary tab at all.
        let tab_id = match self.active_tab_id(&account.id) {
            Some(tab_id)
                if self
                    .tabs
                    .get(&tab_id)
                    .is_some_and(|entry| entry.pane == Pane::Primary) =>
            {
                tab_id
            }
            _ => {
                let live_primary = self.tab_lists.get(&account.id).and_then(|list| {
                    list.tabs()
                        .iter()
                        .find(|tab| {
                            self.tabs
                                .get(&tab.id)
                                .is_some_and(|entry| entry.pane == Pane::Primary)
                        })
                        .map(|tab| tab.id.clone())
                });
                match live_primary {
                    Some(tab_id) => tab_id,
                    None => self.create_tab_view(
                        account,
                        roots,
                        status,
                        &account.url,
                        Pane::Primary,
                        None,
                    )?,
                }
            }
        };
        self.active_account_id = Some(account.id.clone());
        *self.status_active_account_id.borrow_mut() = Some(account.id.clone());
        self.sync_tab_titles(&account.id);
        self.primary_stack.set_visible_child_name(&tab_id);
        Ok(())
    }

    /// Recreate an account's saved tabs (at most 10, to bound
    /// memory on startup) with their original ids, titles and
    /// URLs, and make `active_id` — or the last tab — active.
    /// Does nothing when the account already has live views.
    pub fn restore_tabs(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
        saved: &[Tab],
        active_id: Option<&str>,
    ) -> Result<(), BrowserError> {
        if self
            .tabs
            .values()
            .any(|entry| entry.account_id == account.id)
        {
            return Ok(());
        }
        // Drop the in-memory list first: create_tab_view inserts
        // each restored tab into it, so a pre-filled list would
        // make every restore look like a duplicate. The snapshot
        // filter drops foreign/duplicate/empty-URL tabs and caps
        // titles before anything is recreated.
        self.tab_lists.remove(&account.id);
        let restored =
            TabList::from_snapshot(&account.id, saved.to_vec(), active_id.map(str::to_owned));
        let (tabs_to_restore, restored_active) = restored.snapshot();
        let mut last_id: Option<String> = None;
        for tab in tabs_to_restore.iter().take(10) {
            let tab_id =
                self.create_tab_view(account, roots, status, &tab.url, Pane::Primary, Some(tab))?;
            last_id = Some(tab_id);
        }
        let Some(last_id) = last_id else {
            return self.activate(account, roots, status);
        };
        let target = restored_active
            .as_ref()
            .filter(|id| self.tabs.contains_key(id.as_str()))
            .unwrap_or(&last_id);
        self.active_account_id = Some(account.id.clone());
        *self.status_active_account_id.borrow_mut() = Some(account.id.clone());
        if let Some(list) = self.tab_lists.get_mut(&account.id) {
            list.switch(target);
        }
        self.sync_tab_titles(&account.id);
        self.primary_stack.set_visible_child_name(target);
        Ok(())
    }

    /// Remove an account's live WebViews, keeping its tab list
    /// (titles + URLs) so it can be woken later. Refused while the
    /// account is busy: a page still loading, or a download in
    /// progress. The session (cookies, logins) is kept, only the
    /// views are dropped.
    pub fn hibernate_account(&mut self, account_id: &str) -> Result<bool, String> {
        if self.hibernated.contains(account_id) {
            return Ok(false);
        }
        if self.is_busy(account_id) {
            return Err(
                "account is busy: a page is still loading or a download is in progress".to_owned(),
            );
        }
        let tab_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|(_, entry)| entry.account_id == account_id)
            .map(|(id, _)| id.clone())
            .collect();
        for tab_id in tab_ids {
            if let Some(entry) = self.tabs.remove(&tab_id) {
                let stack = match entry.pane {
                    Pane::Primary => &self.primary_stack,
                    Pane::Secondary => self.secondary_stack.as_ref().unwrap_or(&self.primary_stack),
                };
                stack.remove(&entry.view);
            }
        }
        self.secondary_tab.remove(account_id);
        self.hibernated.insert(account_id.to_owned());
        if self.active_account_id.as_deref() == Some(account_id) {
            self.show_empty();
        }
        Ok(true)
    }

    /// Recreate a hibernated account's views from its saved tabs.
    pub fn wake_account(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
    ) -> Result<(), BrowserError> {
        self.hibernated.remove(&account.id);
        self.activate(account, roots, status)
    }

    /// Open the account in the secondary (split) pane. The secondary pane
    /// uses its own tab, so the primary view is never moved between panes.
    pub fn activate_secondary(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
    ) -> Result<(), BrowserError> {
        if self.secondary_stack.is_none() {
            return self.activate(account, roots, status);
        }
        if let Some(tab_id) = self.secondary_tab.get(&account.id).cloned() {
            if self.tabs.contains_key(&tab_id) {
                if let Some(stack) = &self.secondary_stack {
                    stack.set_visible_child_name(&tab_id);
                }
                return Ok(());
            }
        }
        // Safety net for snapshots saved before the secondary tab was
        // excluded from persistence: on restart that tab is restored
        // as a primary tab, so adopt it (move its view into the
        // secondary stack and mark it secondary) instead of opening a
        // second tab for the same account URL. Only a tab with a live
        // view can be adopted; a hibernated account's list has tabs
        // but no views, and those fall through to a fresh tab below.
        let reuse_id = self
            .tab_lists
            .get(&account.id)
            .and_then(|list| list.find_by_url(&account.url))
            .filter(|tab| self.tabs.contains_key(&tab.id))
            .map(|tab| tab.id);
        if let Some(tab_id) = reuse_id {
            if let Some(mut entry) = self.tabs.remove(&tab_id) {
                self.primary_stack.remove(&entry.view);
                entry.pane = Pane::Secondary;
                if let Some(stack) = &self.secondary_stack {
                    stack.add_named(&entry.view, Some(&tab_id));
                    stack.set_visible_child_name(&tab_id);
                }
                self.tabs.insert(tab_id.clone(), entry);
            }
            if let Some(list) = self.tab_lists.get_mut(&account.id) {
                list.mark_secondary(&tab_id);
            }
            self.secondary_tab
                .insert(account.id.clone(), tab_id.clone());
            return Ok(());
        }
        let tab_id =
            self.create_tab_view(account, roots, status, &account.url, Pane::Secondary, None)?;
        self.secondary_tab
            .insert(account.id.clone(), tab_id.clone());
        if let Some(stack) = &self.secondary_stack {
            stack.set_visible_child_name(&tab_id);
        }
        Ok(())
    }

    pub fn open_new_tab(
        &mut self,
        account: &Account,
        roots: &ProfileRoots,
        status: &gtk4::Label,
        url: &str,
    ) -> Result<String, BrowserError> {
        let tab_id = self.create_tab_view(account, roots, status, url, Pane::Primary, None)?;
        self.active_account_id = Some(account.id.clone());
        *self.status_active_account_id.borrow_mut() = Some(account.id.clone());
        self.primary_stack.set_visible_child_name(&tab_id);
        Ok(tab_id)
    }

    pub fn tabs_for_account(&self, account_id: &str) -> Vec<Tab> {
        let mut out = Vec::new();
        if let Some(list) = self.tab_lists.get(account_id) {
            for tab in list.tabs() {
                let mut tab = tab.clone();
                if let Some(entry) = self.tabs.get(&tab.id) {
                    if let Some(title) = entry.view.title() {
                        if !title.is_empty() {
                            tab.title = title.to_string();
                        }
                    }
                    if let Some(uri) = entry.view.uri() {
                        tab.url = uri.to_string();
                    }
                }
                out.push(tab);
            }
        }
        out
    }

    pub fn active_tab_id(&self, account_id: &str) -> Option<String> {
        self.tab_lists
            .get(account_id)
            .and_then(|list| list.active().map(|tab| tab.id.clone()))
    }

    /// Copy the live page title/URL from each WebView into the tab list,
    /// so the tab bar shows current titles instead of stale ones.
    fn sync_tab_titles(&mut self, account_id: &str) {
        let Some(list) = self.tab_lists.get_mut(account_id) else {
            return;
        };
        for tab in list.tabs().to_vec() {
            if let Some(entry) = self.tabs.get(&tab.id) {
                if let Some(title) = entry.view.title() {
                    list.set_title(&tab.id, title.as_str());
                }
                if let Some(uri) = entry.view.uri() {
                    list.set_url(&tab.id, uri.as_str());
                }
            }
        }
    }

    pub fn switch_tab(&mut self, account_id: &str, tab_id: &str) -> bool {
        if !self
            .tabs
            .get(tab_id)
            .is_some_and(|entry| entry.account_id == account_id && entry.pane == Pane::Primary)
        {
            return false;
        }
        let switched = self
            .tab_lists
            .get_mut(account_id)
            .map(|list| list.switch(tab_id))
            .unwrap_or(false);
        if !switched {
            return false;
        }
        self.sync_tab_titles(account_id);
        self.active_account_id = Some(account_id.to_owned());
        *self.status_active_account_id.borrow_mut() = Some(account_id.to_owned());
        self.primary_stack.set_visible_child_name(tab_id);
        true
    }

    /// Close a tab. Closing the last primary tab of an account shows the
    /// empty state; the account itself is not deleted.
    pub fn close_tab(&mut self, tab_id: &str) -> bool {
        let Some(entry) = self.tabs.remove(tab_id) else {
            return false;
        };
        let stack = match entry.pane {
            Pane::Primary => &self.primary_stack,
            Pane::Secondary => self.secondary_stack.as_ref().unwrap_or(&self.primary_stack),
        };
        stack.remove(&entry.view);
        let was_active = self
            .tab_lists
            .get(&entry.account_id)
            .and_then(|list| list.active_id())
            .is_some_and(|id| id == tab_id);
        if let Some(list) = self.tab_lists.get_mut(&entry.account_id) {
            list.close(tab_id);
            if list.tabs().is_empty() {
                self.tab_lists.remove(&entry.account_id);
            }
        }
        if was_active {
            match self.active_tab_id(&entry.account_id) {
                Some(next_id) => {
                    self.primary_stack.set_visible_child_name(&next_id);
                }
                None => {
                    if self.active_account_id.as_deref() == Some(entry.account_id.as_str()) {
                        self.show_empty();
                    }
                }
            }
        }
        if self
            .secondary_tab
            .get(&entry.account_id)
            .is_some_and(|id| id == tab_id)
        {
            self.secondary_tab.remove(&entry.account_id);
        }
        true
    }

    /// Cycle to the next (or previous) tab of an account, wrapping
    /// around. This is the Ctrl+Tab / Ctrl+Shift+Tab path now that
    /// there is no tab bar in the header.
    pub fn cycle_tab(&mut self, account_id: &str, forward: bool) -> bool {
        let Some(list) = self.tab_lists.get_mut(account_id) else {
            return false;
        };
        if forward {
            list.cycle_next();
        } else {
            list.cycle_prev();
        }
        let Some(tab_id) = self.active_tab_id(account_id) else {
            return false;
        };
        self.switch_tab(account_id, &tab_id)
    }

    pub fn active_view(&self) -> Option<WebView> {
        let id = self.active_account_id.as_ref()?;
        let tab_id = self.active_tab_id(id)?;
        self.tabs.get(&tab_id).map(|entry| entry.view.clone())
    }

    pub fn active_account_id(&self) -> Option<&str> {
        self.active_account_id.as_deref()
    }

    pub fn zoom_active(&self, factor: f64) {
        if let Some(view) = self.active_view() {
            view.set_zoom_level(factor.clamp(0.5, 2.0));
        }
    }

    pub fn zoom_active_by(&self, delta: f64) {
        if let Some(view) = self.active_view() {
            view.set_zoom_level((view.zoom_level() + delta).clamp(0.5, 2.0));
        }
    }

    pub fn active_zoom(&self) -> Option<f64> {
        self.active_view().map(|view| view.zoom_level())
    }

    pub fn find_in_page(&self, text: &str) -> bool {
        let Some(view) = self.active_view() else {
            return false;
        };
        let Some(controller) = view.find_controller() else {
            return false;
        };
        if text.trim().is_empty() {
            controller.search_finish();
            return false;
        }
        controller.search(text, webkit6::FindOptions::CASE_INSENSITIVE.bits(), 500);
        true
    }

    pub fn find_next(&self) {
        if let Some(view) = self.active_view() {
            if let Some(controller) = view.find_controller() {
                controller.search_next();
            }
        }
    }

    pub fn find_previous(&self) {
        if let Some(view) = self.active_view() {
            if let Some(controller) = view.find_controller() {
                controller.search_previous();
            }
        }
    }

    pub fn find_finish(&self) {
        if let Some(view) = self.active_view() {
            if let Some(controller) = view.find_controller() {
                controller.search_finish();
            }
        }
    }

    pub fn remove_account(&mut self, id: &str) {
        let popups_to_close: Vec<gtk4::ApplicationWindow> = {
            let mut windows = self.popup_windows.borrow_mut();
            let mut closing = Vec::new();
            windows.retain(|(owner, window)| {
                if owner == id {
                    closing.push(window.clone());
                    false
                } else {
                    true
                }
            });
            closing
        };
        for window in popups_to_close {
            window.close();
        }

        let tab_ids: Vec<String> = self
            .tab_lists
            .remove(id)
            .map(|list| list.tabs().iter().map(|tab| tab.id.clone()).collect())
            .unwrap_or_default();
        for tab_id in tab_ids {
            if let Some(entry) = self.tabs.remove(&tab_id) {
                let stack = match entry.pane {
                    Pane::Primary => &self.primary_stack,
                    Pane::Secondary => self.secondary_stack.as_ref().unwrap_or(&self.primary_stack),
                };
                stack.remove(&entry.view);
            }
        }
        self.secondary_tab.remove(id);
        self.hibernated.remove(id);
        self.sessions.remove(id);
        if self.active_account_id.as_deref() == Some(id) {
            self.show_empty();
        }
    }

    pub fn clear_all(&mut self) {
        let popups_to_close: Vec<gtk4::ApplicationWindow> = self
            .popup_windows
            .borrow_mut()
            .drain(..)
            .map(|(_, window)| window)
            .collect();
        for window in popups_to_close {
            window.close();
        }
        let tabs = std::mem::take(&mut self.tabs);
        for (_, entry) in tabs {
            let stack = match entry.pane {
                Pane::Primary => &self.primary_stack,
                Pane::Secondary => self.secondary_stack.as_ref().unwrap_or(&self.primary_stack),
            };
            stack.remove(&entry.view);
        }
        self.tab_lists.clear();
        self.secondary_tab.clear();
        self.hibernated.clear();
        self.sessions.clear();
        self.show_empty();
    }

    pub fn show_empty(&mut self) {
        self.active_account_id = None;
        *self.status_active_account_id.borrow_mut() = None;
        self.primary_stack.set_visible_child_name("empty");
    }
}

fn default_download_dir() -> PathBuf {
    gtk4::glib::user_special_dir(gtk4::glib::UserDirectory::Downloads)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Apply a per-account proxy to a WebKit session. Each account has
/// its own session, so the proxy never leaks into another account.
/// An empty proxy URL restores the default (system) proxy mode.
/// TLS is still validated by WebKit; the proxy only carries the TCP
/// connection, it never disables certificate checks.
fn apply_proxy_to_session(session: &NetworkSession, proxy_url: &str) {
    let proxy_url = proxy_url.trim();
    if proxy_url.is_empty() {
        session.set_proxy_settings(webkit6::NetworkProxyMode::Default, None);
        return;
    }
    let Ok(config) = crate::proxy::ProxyConfig::parse(proxy_url) else {
        session.set_proxy_settings(webkit6::NetworkProxyMode::Default, None);
        return;
    };
    let uri = config.display();
    let mut settings = webkit6::NetworkProxySettings::new(Some(&uri), &[]);
    settings.add_proxy_for_scheme("http", &uri);
    settings.add_proxy_for_scheme("https", &uri);
    session.set_proxy_settings(webkit6::NetworkProxyMode::Custom, Some(&settings));
}

fn configure_cookie_persistence(session: &NetworkSession, data_dir: &Path) {
    if let Some(cookie_manager) = session.cookie_manager() {
        let cookie_store = data_dir.join("cookies.sqlite");
        cookie_manager.set_persistent_storage(
            &path_string(&cookie_store),
            webkit6::CookiePersistentStorage::Sqlite,
        );
    }
}

fn configure_navigation_policy(view: &WebView) {
    view.connect_decide_policy(|_, decision, decision_type| {
        if !matches!(
            decision_type,
            webkit6::PolicyDecisionType::NavigationAction
                | webkit6::PolicyDecisionType::NewWindowAction
        ) {
            return false;
        }

        let Some(navigation) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else {
            return false;
        };
        let target = navigation
            .navigation_action()
            .and_then(|mut action| action.request())
            .and_then(|request| request.uri());
        if target
            .as_deref()
            .is_some_and(|uri| normalize_web_url(uri).is_ok())
        {
            return false;
        }

        decision.ignore();
        true
    });
}

fn configure_load_status(
    view: &WebView,
    account_id: &str,
    account_name: &str,
    active_account_id: Rc<RefCell<Option<String>>>,
    status: gtk4::Label,
    application: gtk4::Application,
    title_changed: TitleChangedCallback,
) {
    let account_id_for_load = account_id.to_owned();
    let account_name_for_load = account_name.to_owned();
    let active_id_for_load = Rc::clone(&active_account_id);
    let status_for_load = status.clone();
    let title_changed_for_load = Rc::clone(&title_changed);
    view.connect_load_changed(move |view, event| {
        if active_id_for_load.borrow().as_deref() != Some(account_id_for_load.as_str()) {
            return;
        }

        let message = match event {
            webkit6::LoadEvent::Started => format!("{} · Loading…", account_name_for_load),
            webkit6::LoadEvent::Redirected => format!("{} · Redirecting…", account_name_for_load),
            webkit6::LoadEvent::Committed => format!("{} · Page opened", account_name_for_load),
            webkit6::LoadEvent::Finished => view
                .title()
                .map(|title| format!("{} · {title}", account_name_for_load))
                .unwrap_or_else(|| format!("{} · Page loaded", account_name_for_load)),
            _ => format!("{} · Browser status updated", account_name_for_load),
        };
        status_for_load.set_text(&message);
        if event == webkit6::LoadEvent::Finished {
            if let Some(callback) = title_changed_for_load.borrow().as_ref() {
                callback();
            }
        }
    });

    let account_id_for_error = account_id.to_owned();
    let account_name_for_error = account_name.to_owned();
    let status_for_error = status;
    let active_account_id_for_error = Rc::clone(&active_account_id);
    view.connect_load_failed(move |_, _, failing_uri, error| {
        if active_account_id_for_error.borrow().as_deref() == Some(account_id_for_error.as_str()) {
            status_for_error.set_text(&format!(
                "{} · Could not load {failing_uri}: {error}",
                account_name_for_error
            ));
        }
        false
    });

    // Background title change hint: a title change while the account is
    // not active is only a hint that the page changed, never proof that
    // a reply finished. See src/notify.rs.
    let account_id_for_title = account_id.to_owned();
    let account_name_for_title = account_name.to_owned();
    let active_id_for_title = Rc::clone(&active_account_id);
    let title_changed_for_title = Rc::clone(&title_changed);
    view.connect_title_notify(move |view| {
        if active_id_for_title.borrow().as_deref() == Some(account_id_for_title.as_str()) {
            if let Some(callback) = title_changed_for_title.borrow().as_ref() {
                callback();
            }
            return;
        }
        let title = view.title().unwrap_or_default().to_string();
        if title.trim().is_empty() {
            return;
        }
        notify::send_reply_hint(
            &application,
            &account_id_for_title,
            &account_name_for_title,
            &title,
        );
    });
}

#[allow(clippy::too_many_arguments)]
// Eight arguments because a download needs the session, the
// folder, the in-memory history, the persistence callback, the
// busy-account set and the status label together; grouping them
// would only move the same fields into a one-off struct.
fn configure_downloads(
    session: &NetworkSession,
    download_dir: PathBuf,
    last_download: Rc<RefCell<Option<PathBuf>>>,
    download_history: Rc<RefCell<DownloadHistory>>,
    download_recorded: DownloadRecordCallback,
    downloading_accounts: Rc<RefCell<HashSet<String>>>,
    account_id: String,
    status: gtk4::Label,
) {
    let download_dir_for_start = download_dir.clone();
    let last_download_for_start = Rc::clone(&last_download);
    let history_for_start = Rc::clone(&download_history);
    let recorded_for_start = Rc::clone(&download_recorded);
    let downloading_for_start = Rc::clone(&downloading_accounts);
    let account_for_start = account_id.clone();
    let status_for_start = status.clone();
    session.connect_download_started(move |_, download| {
        downloading_for_start
            .borrow_mut()
            .insert(account_for_start.clone());
        let suggested = download
            .response()
            .and_then(|response| response.suggested_filename())
            .map(|name| name.to_string())
            .unwrap_or_else(|| "download".to_owned());
        let file_name = safe_file_name(&suggested);
        let plan = match plan_download(&download_dir_for_start, &file_name) {
            Ok(plan) => plan,
            Err(error) => {
                downloading_for_start
                    .borrow_mut()
                    .remove(&account_for_start);
                status_for_start.set_text(&format!("Could not start download: {error}"));
                return;
            }
        };
        // Avoid overwriting an existing file: append -1, -2, …
        let mut destination = plan.destination.clone();
        let mut counter = 1;
        while destination.exists() {
            let stem = plan
                .destination
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("download");
            let extension = plan
                .destination
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| format!(".{ext}"))
                .unwrap_or_default();
            destination = download_dir_for_start.join(format!("{stem}-{counter}{extension}"));
            counter += 1;
        }
        download.set_destination(&path_string(&destination));
        *last_download_for_start.borrow_mut() = Some(destination.clone());
        status_for_start.set_text(&format!("Downloading {}…", file_name));

        let status_for_progress = status_for_start.clone();
        let file_name_for_progress = file_name.clone();
        download.connect_received_data(move |download, _| {
            let received = download.received_data_length();
            let total = download
                .response()
                .map(|response| response.content_length())
                .filter(|total| *total > 0);
            let message = match progress_fraction(received, total) {
                Some(fraction) => format!(
                    "Downloading {file_name_for_progress}… {:.0}%",
                    fraction * 100.0
                ),
                None => format!("Downloading {file_name_for_progress}… {received} bytes received"),
            };
            status_for_progress.set_text(&message);
        });

        let status_for_finished = status_for_start.clone();
        let destination_for_finished = destination.clone();
        let file_name_for_finished = file_name.clone();
        let history_for_finished = Rc::clone(&history_for_start);
        let recorded_for_finished = Rc::clone(&recorded_for_start);
        let downloading_for_finished = Rc::clone(&downloading_for_start);
        let account_for_finished = account_for_start.clone();
        download.connect_finished(move |_| {
            downloading_for_finished
                .borrow_mut()
                .remove(&account_for_finished);
            let record =
                DownloadRecord::finished(&file_name_for_finished, &destination_for_finished);
            history_for_finished.borrow_mut().push(record.clone());
            if let Some(callback) = recorded_for_finished.borrow().as_ref() {
                callback(record);
            }
            status_for_finished.set_text(&format!(
                "Download finished: {}",
                destination_for_finished.display()
            ));
        });

        let status_for_failed = status_for_start.clone();
        let file_name_for_failed = file_name.clone();
        let destination_for_failed = destination.clone();
        let history_for_failed = Rc::clone(&history_for_start);
        let recorded_for_failed = Rc::clone(&recorded_for_start);
        let downloading_for_failed = Rc::clone(&downloading_for_start);
        let account_for_failed = account_for_start.clone();
        download.connect_failed(move |_, error| {
            downloading_for_failed
                .borrow_mut()
                .remove(&account_for_failed);
            let record = DownloadRecord::failed(
                &file_name_for_failed,
                &destination_for_failed,
                &error.to_string(),
            );
            history_for_failed.borrow_mut().push(record.clone());
            if let Some(callback) = recorded_for_failed.borrow().as_ref() {
                callback(record);
            }
            status_for_failed.set_text(&format!("Download failed: {error}"));
        });
    });
}

fn configure_context_menu(view: &WebView, account_id: &str, zoom_changed: ZoomChangedCallback) {
    // Zoom actions live in a "musedesk" action group on the view, so
    // the context menu can offer them without any header toolbar.
    // Context-menu zoom now persists per account exactly like the
    // keyboard shortcuts do: the callback lets the UI layer save it.
    let group = gtk4::gio::SimpleActionGroup::new();
    let zoom_in = gtk4::gio::SimpleAction::new("zoom-in", None);
    let zoom_out = gtk4::gio::SimpleAction::new("zoom-out", None);
    let zoom_reset = gtk4::gio::SimpleAction::new("zoom-reset", None);
    let account_for_zoom_in = account_id.to_owned();
    let zoom_changed_for_in = Rc::clone(&zoom_changed);
    let view_for_zoom_in = view.clone();
    zoom_in.connect_activate(move |_, _| {
        view_for_zoom_in.set_zoom_level((view_for_zoom_in.zoom_level() + 0.1).clamp(0.5, 2.0));
        if let Some(callback) = zoom_changed_for_in.borrow().as_ref() {
            callback(account_for_zoom_in.clone(), view_for_zoom_in.zoom_level());
        }
    });
    let account_for_zoom_out = account_id.to_owned();
    let zoom_changed_for_out = Rc::clone(&zoom_changed);
    let view_for_zoom_out = view.clone();
    zoom_out.connect_activate(move |_, _| {
        view_for_zoom_out.set_zoom_level((view_for_zoom_out.zoom_level() - 0.1).clamp(0.5, 2.0));
        if let Some(callback) = zoom_changed_for_out.borrow().as_ref() {
            callback(account_for_zoom_out.clone(), view_for_zoom_out.zoom_level());
        }
    });
    let account_for_zoom_reset = account_id.to_owned();
    let zoom_changed_for_reset = Rc::clone(&zoom_changed);
    let view_for_zoom_reset = view.clone();
    zoom_reset.connect_activate(move |_, _| {
        view_for_zoom_reset.set_zoom_level(1.0);
        if let Some(callback) = zoom_changed_for_reset.borrow().as_ref() {
            callback(account_for_zoom_reset.clone(), 1.0);
        }
    });
    group.add_action(&zoom_in);
    group.add_action(&zoom_out);
    group.add_action(&zoom_reset);
    view.insert_action_group("musedesk", Some(&group));
    view.connect_context_menu(move |_, menu, _| {
        // Keep the site's own menu, but add the actions users expect
        // from a browser: reload, back, forward, and zoom.
        for action in [
            webkit6::ContextMenuAction::Reload,
            webkit6::ContextMenuAction::GoBack,
            webkit6::ContextMenuAction::GoForward,
        ] {
            menu.append(&webkit6::ContextMenuItem::from_stock_action(action));
        }
        menu.append(&webkit6::ContextMenuItem::new_separator());
        menu.append(&webkit6::ContextMenuItem::from_gaction(
            &zoom_in, "Zoom in", None,
        ));
        menu.append(&webkit6::ContextMenuItem::from_gaction(
            &zoom_out, "Zoom out", None,
        ));
        menu.append(&webkit6::ContextMenuItem::from_gaction(
            &zoom_reset,
            "Reset zoom",
            None,
        ));
        false
    });
}

fn configure_popup_handling(
    view: &WebView,
    session: &NetworkSession,
    popup_windows: Weak<RefCell<Vec<(String, gtk4::ApplicationWindow)>>>,
    application: gtk4::Application,
    account_id: &str,
) {
    let session = session.clone();
    let account_id = account_id.to_owned();
    view.connect_create(move |_, _| {
        let popup = WebView::builder().network_session(&session).build();
        configure_navigation_policy(&popup);
        configure_popup_handling(
            &popup,
            &session,
            popup_windows.clone(),
            application.clone(),
            &account_id,
        );
        popup.set_hexpand(true);
        popup.set_vexpand(true);

        let window = gtk4::ApplicationWindow::builder()
            .application(&application)
            .title("MuseDesk sign-in")
            .default_width(960)
            .default_height(720)
            .build();
        window.set_child(Some(&popup));

        let weak_window = window.downgrade();
        popup.connect_close(move |_| {
            if let Some(window) = weak_window.upgrade() {
                window.close();
            }
        });

        let window_id = window.as_ptr() as usize;
        let windows_for_close = popup_windows.clone();
        window.connect_close_request(move |_| {
            if let Some(windows) = windows_for_close.upgrade() {
                windows
                    .borrow_mut()
                    .retain(|(_, open)| open.as_ptr() as usize != window_id);
            }
            gtk4::glib::Propagation::Proceed
        });

        if let Some(windows) = popup_windows.upgrade() {
            windows
                .borrow_mut()
                .push((account_id.clone(), window.clone()));
        }
        window.present();
        popup.upcast()
    });
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
