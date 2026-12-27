use crate::model::{Account, AppConfig, ThemePreference};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;

const BACKUP_FORMAT: &str = "musedesk-backup";
const BACKUP_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct ProfileRoots {
    pub data: PathBuf,
    pub cache: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ImportSummary {
    pub account_count: usize,
    pub config_backup: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BackupManifest {
    format: String,
    version: u32,
    exported_at: u64,
    account_count: usize,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("could not determine XDG application directories")]
    ProjectDirsUnavailable,
    #[error("filesystem error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid config JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("account ID is not a valid UUID")]
    InvalidAccountId,
    #[error("account no longer exists")]
    AccountNotFound,
    #[error("account name cannot be empty")]
    InvalidAccountName,
    #[error("invalid backup: {0}")]
    InvalidBackup(String),
}

pub struct ConfigStore {
    config_path: PathBuf,
    profile_roots: ProfileRoots,
    config: AppConfig,
    recovery_notice: Option<String>,
}

impl ConfigStore {
    pub fn open() -> Result<Self, StorageError> {
        let dirs = ProjectDirs::from("io.github", "Uki1206", "MuseDesk")
            .ok_or(StorageError::ProjectDirsUnavailable)?;
        Self::open_at(
            dirs.config_dir().join("config.json"),
            ProfileRoots {
                data: dirs.data_local_dir().join("profiles"),
                cache: dirs.cache_dir().join("profiles"),
            },
        )
    }

    fn open_at(config_path: PathBuf, profile_roots: ProfileRoots) -> Result<Self, StorageError> {
        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir_all(&profile_roots.data)?;
        fs::create_dir_all(&profile_roots.cache)?;

        let mut recovery_notice = None;
        let mut config = if config_path.exists() {
            let contents = fs::read(&config_path)?;
            match serde_json::from_slice(&contents) {
                Ok(config) => config,
                Err(error) => {
                    let backup_path = preserve_corrupt_config(&config_path)?;
                    recovery_notice = Some(format!(
                        "The configuration file was invalid ({error}). A recovery copy was saved to {}.",
                        backup_path.display()
                    ));
                    AppConfig::default()
                }
            }
        } else {
            AppConfig::default()
        };
        config.normalize();

        let store = Self {
            config_path,
            profile_roots,
            config,
            recovery_notice,
        };
        if !store.config_path.exists() {
            store.save()?;
        }
        Ok(store)
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn profile_roots(&self) -> &ProfileRoots {
        &self.profile_roots
    }

    pub fn recovery_notice(&self) -> Option<&str> {
        self.recovery_notice.as_deref()
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.config.accounts.iter().find(|account| account.id == id)
    }

    pub fn add_account(&mut self, name: String, url: String) -> Result<Account, StorageError> {
        let account = Account::new(name, url);
        self.config.accounts.push(account.clone());
        self.config.active_account_id = Some(account.id.clone());
        self.save()?;
        Ok(account)
    }

    pub fn set_active_account(&mut self, id: &str) -> Result<(), StorageError> {
        if self.account(id).is_some() {
            self.config.active_account_id = Some(id.to_owned());
            self.save()?;
        }
        Ok(())
    }

    pub fn rename_account(&mut self, id: &str, name: &str) -> Result<Account, StorageError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(StorageError::InvalidAccountName);
        }
        let index = self
            .config
            .accounts
            .iter()
            .position(|account| account.id == id)
            .ok_or(StorageError::AccountNotFound)?;
        let previous_name = self.config.accounts[index].name.clone();
        self.config.accounts[index].name = trimmed.chars().take(80).collect();
        if let Err(error) = self.save() {
            self.config.accounts[index].name = previous_name;
            return Err(error);
        }
        Ok(self.config.accounts[index].clone())
    }

    pub fn delete_account(&mut self, id: &str) -> Result<Option<Account>, StorageError> {
        let Some(index) = self
            .config
            .accounts
            .iter()
            .position(|account| account.id == id)
        else {
            return Ok(None);
        };

        let previous_config = self.config.clone();
        let removed = self.config.accounts.remove(index);
        if self.config.active_account_id.as_deref() == Some(id) {
            self.config.active_account_id = self
                .config
                .accounts
                .get(index)
                .or_else(|| self.config.accounts.last())
                .map(|account| account.id.clone());
        }
        if let Err(error) = self.save() {
            self.config = previous_config;
            return Err(error);
        }
        Ok(Some(removed))
    }

    pub fn remove_account_profile(&self, id: &str) -> Result<(), StorageError> {
        let profile_id = uuid::Uuid::parse_str(id)
            .map_err(|_| StorageError::InvalidAccountId)?
            .to_string();
        for root in [&self.profile_roots.data, &self.profile_roots.cache] {
            match fs::remove_dir_all(root.join(&profile_id)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(StorageError::Io(error)),
            }
        }
        Ok(())
    }

    pub fn export_workspace(&self, destination_parent: &Path) -> Result<PathBuf, StorageError> {
        if !destination_parent.is_dir() {
            return Err(StorageError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "export destination folder does not exist",
            )));
        }
        let export_dir = create_unique_export_dir(destination_parent)?;
        let result = (|| -> Result<(), StorageError> {
            let data_root = export_dir.join("profiles").join("data");
            fs::create_dir_all(&data_root)?;
            let manifest = BackupManifest {
                format: BACKUP_FORMAT.to_owned(),
                version: BACKUP_VERSION,
                exported_at: now_seconds(),
                account_count: self.config.accounts.len(),
            };
            fs::write(
                export_dir.join("manifest.json"),
                serde_json::to_vec_pretty(&manifest)?,
            )?;
            fs::write(
                export_dir.join("config.json"),
                serde_json::to_vec_pretty(&self.config)?,
            )?;
            for account in &self.config.accounts {
                let profile_id = uuid::Uuid::parse_str(&account.id)
                    .map_err(|_| StorageError::InvalidAccountId)?
                    .to_string();
                let source = self.profile_roots.data.join(&profile_id);
                if source.is_dir() {
                    copy_profile_tree(&source, &data_root.join(&profile_id))?;
                }
            }
            set_private_dir_permissions(&export_dir)?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&export_dir);
            return Err(error);
        }
        Ok(export_dir)
    }

    pub fn import_workspace(&mut self, backup_dir: &Path) -> Result<ImportSummary, StorageError> {
        if !backup_dir.is_dir() {
            return Err(StorageError::InvalidBackup(
                "selected backup folder does not exist".to_owned(),
            ));
        }
        let manifest: BackupManifest = read_backup_json(backup_dir, "manifest.json")?;
        if manifest.format != BACKUP_FORMAT || manifest.version != BACKUP_VERSION {
            return Err(StorageError::InvalidBackup(format!(
                "unsupported backup format {} version {}",
                manifest.format, manifest.version
            )));
        }
        let mut imported: AppConfig = read_backup_json(backup_dir, "config.json")?;
        imported.normalize();

        let staging_root = self
            .profile_roots
            .data
            .join(format!(".import-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&staging_root)?;

        let prepare_result = (|| -> Result<Vec<String>, StorageError> {
            let mut staged = Vec::new();
            for account in &imported.accounts {
                let profile_id = uuid::Uuid::parse_str(&account.id)
                    .map_err(|_| StorageError::InvalidAccountId)?
                    .to_string();
                let source = backup_dir.join("profiles").join("data").join(&profile_id);
                if source.is_dir() {
                    copy_profile_tree(&source, &staging_root.join(&profile_id))?;
                    staged.push(profile_id);
                }
            }
            Ok(staged)
        })();
        let staged = match prepare_result {
            Ok(staged) => staged,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging_root);
                return Err(error);
            }
        };

        let previous_config = self.config.clone();
        let config_backup = match self.backup_config_before_import() {
            Ok(backup) => backup,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging_root);
                return Err(error);
            }
        };

        let mut swapped_old: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut swapped_new: Vec<PathBuf> = Vec::new();
        let swap_nonce = uuid::Uuid::new_v4();
        for profile_id in &staged {
            let target = self.profile_roots.data.join(profile_id);
            let old_temp = self
                .profile_roots
                .data
                .join(format!(".old-{profile_id}-{swap_nonce}"));
            if target.exists() {
                if let Err(error) = fs::rename(&target, &old_temp) {
                    rollback_profile_swaps(&swapped_old, &swapped_new);
                    let _ = fs::remove_dir_all(&staging_root);
                    return Err(error.into());
                }
                swapped_old.push((target.clone(), old_temp));
            }
            if let Err(error) = fs::rename(staging_root.join(profile_id), &target) {
                rollback_profile_swaps(&swapped_old, &swapped_new);
                let _ = fs::remove_dir_all(&staging_root);
                return Err(error.into());
            }
            swapped_new.push(target);
        }

        self.config = imported;
        if let Err(error) = self.save() {
            rollback_profile_swaps(&swapped_old, &swapped_new);
            let _ = fs::remove_dir_all(&staging_root);
            self.config = previous_config;
            return Err(error);
        }

        for (_, old_temp) in &swapped_old {
            let _ = fs::remove_dir_all(old_temp);
        }
        let _ = fs::remove_dir_all(&staging_root);
        for profile_id in &staged {
            let _ = fs::remove_dir_all(self.profile_roots.cache.join(profile_id));
        }

        Ok(ImportSummary {
            account_count: self.config.accounts.len(),
            config_backup,
        })
    }

    fn backup_config_before_import(&self) -> Result<Option<PathBuf>, StorageError> {
        if !self.config_path.exists() {
            return Ok(None);
        }
        let parent = self
            .config_path
            .parent()
            .ok_or_else(|| io::Error::other("config path has no parent directory"))?;
        for _ in 0..8 {
            let backup_path =
                parent.join(format!("config.pre-import-{}.json", uuid::Uuid::new_v4()));
            let mut backup = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&backup_path)
            {
                Ok(backup) => backup,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            };
            let copy_result = (|| -> io::Result<()> {
                let mut original = fs::File::open(&self.config_path)?;
                io::copy(&mut original, &mut backup)?;
                backup.sync_all()?;
                Ok(())
            })();
            match copy_result {
                Ok(()) => return Ok(Some(backup_path)),
                Err(error) => {
                    let _ = fs::remove_file(&backup_path);
                    return Err(error.into());
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a unique pre-import config backup filename",
        )
        .into())
    }

    pub fn set_theme(&mut self, theme: ThemePreference) -> Result<(), StorageError> {
        let previous = self.config.theme;
        self.config.theme = theme;
        if let Err(error) = self.save() {
            self.config.theme = previous;
            return Err(error);
        }
        Ok(())
    }

    fn mutate_account(
        &mut self,
        id: &str,
        mutate: impl FnOnce(&mut Account),
    ) -> Result<Account, StorageError> {
        let index = self
            .config
            .accounts
            .iter()
            .position(|account| account.id == id)
            .ok_or(StorageError::AccountNotFound)?;
        let previous = self.config.accounts[index].clone();
        mutate(&mut self.config.accounts[index]);
        if let Err(error) = self.save() {
            self.config.accounts[index] = previous;
            return Err(error);
        }
        Ok(self.config.accounts[index].clone())
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<Account, StorageError> {
        self.mutate_account(id, |account| account.pinned = pinned)
    }

    pub fn set_group(&mut self, id: &str, group: Option<String>) -> Result<Account, StorageError> {
        let group = group
            .map(|group| group.trim().to_owned())
            .filter(|group| !group.is_empty());
        self.mutate_account(id, |account| account.group = group)
    }

    pub fn set_proxy_url(&mut self, id: &str, proxy_url: String) -> Result<Account, StorageError> {
        let proxy_url = proxy_url.trim().to_owned();
        if !proxy_url.is_empty() {
            crate::proxy::ProxyConfig::parse(&proxy_url).map_err(StorageError::InvalidBackup)?;
        }
        self.mutate_account(id, |account| account.proxy_url = proxy_url)
    }

    pub fn set_zoom(&mut self, id: &str, zoom: f64) -> Result<Account, StorageError> {
        let zoom = if zoom.is_finite() {
            zoom.clamp(0.5, 2.0)
        } else {
            1.0
        };
        self.mutate_account(id, |account| account.zoom_factor = zoom)
    }

    pub fn set_muted(&mut self, id: &str, muted: bool) -> Result<Account, StorageError> {
        self.mutate_account(id, |account| account.muted = muted)
    }

    /// Persist the live tabs of every account. Called when tabs
    /// open, close, switch or change title/URL; the config write
    /// is atomic, so a crash cannot leave a half-written tab list.
    pub fn set_saved_tabs(
        &mut self,
        tabs: Vec<crate::tabs::Tab>,
        active_by_account: std::collections::BTreeMap<String, String>,
    ) -> Result<(), StorageError> {
        let previous_tabs = self.config.saved_tabs.clone();
        let previous_active = self.config.active_tab_by_account.clone();
        self.config.saved_tabs = tabs;
        self.config.active_tab_by_account = active_by_account;
        self.config.normalize();
        if let Err(error) = self.save() {
            self.config.saved_tabs = previous_tabs;
            self.config.active_tab_by_account = previous_active;
            return Err(error);
        }
        Ok(())
    }

    /// Record a finished/failed download in the persisted history,
    /// newest first and capped.
    pub fn add_download_record(
        &mut self,
        record: crate::downloads::DownloadRecord,
    ) -> Result<(), StorageError> {
        let previous = self.config.download_history.clone();
        self.config.download_history.insert(0, record);
        self.config
            .download_history
            .truncate(crate::downloads::MAX_DOWNLOAD_HISTORY);
        if let Err(error) = self.save() {
            self.config.download_history = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn clear_download_history(&mut self) -> Result<(), StorageError> {
        let previous = self.config.download_history.clone();
        self.config.download_history.clear();
        if let Err(error) = self.save() {
            self.config.download_history = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_hibernated_group(
        &mut self,
        group: &str,
        hibernated: bool,
    ) -> Result<(), StorageError> {
        let previous = self.config.hibernated_groups.clone();
        if hibernated {
            if !self.config.hibernated_groups.iter().any(|g| g == group) {
                self.config.hibernated_groups.push(group.to_owned());
            }
        } else {
            self.config.hibernated_groups.retain(|g| g != group);
        }
        self.config.normalize();
        if let Err(error) = self.save() {
            self.config.hibernated_groups = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_last_important_status(&mut self, text: &str) -> Result<(), StorageError> {
        let previous = self.config.last_important_status.clone();
        self.config.last_important_status = text.chars().take(500).collect();
        self.config.normalize();
        if let Err(error) = self.save() {
            self.config.last_important_status = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_note(&mut self, id: &str, note: &str) -> Result<Account, StorageError> {
        let note: String = note.chars().take(500).collect();
        self.mutate_account(id, |account| account.note = note)
    }

    /// Move an account to a new position in the sidebar order.
    /// Pinned accounts always sort before unpinned ones in the UI;
    /// this only changes the order inside each pinned/unpinned group.
    pub fn move_account(&mut self, id: &str, new_index: usize) -> Result<(), StorageError> {
        let index = self
            .config
            .accounts
            .iter()
            .position(|account| account.id == id)
            .ok_or(StorageError::AccountNotFound)?;
        let previous = self.config.accounts.clone();
        let account = self.config.accounts.remove(index);
        let target = new_index.min(self.config.accounts.len());
        self.config.accounts.insert(target, account);
        if let Err(error) = self.save() {
            self.config.accounts = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Accounts in display order: pinned first, then the stored order,
    /// optionally filtered to one group.
    pub fn visible_accounts(&self) -> Vec<Account> {
        let mut accounts: Vec<Account> = self
            .config
            .accounts
            .iter()
            .filter(|account| match &self.config.group_filter {
                Some(filter) => account.group.as_deref() == Some(filter.as_str()),
                None => true,
            })
            .cloned()
            .collect();
        accounts.sort_by_key(|account| !account.pinned);
        accounts
    }

    pub fn groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = self
            .config
            .accounts
            .iter()
            .filter_map(|account| account.group.clone())
            .collect();
        groups.sort();
        groups.dedup();
        groups
    }

    pub fn set_group_filter(&mut self, filter: Option<String>) -> Result<(), StorageError> {
        let previous = self.config.group_filter.clone();
        self.config.group_filter = filter
            .map(|filter| filter.trim().to_owned())
            .filter(|filter| !filter.is_empty());
        if let Err(error) = self.save() {
            self.config.group_filter = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_split(&mut self, split: crate::presets::SplitState) -> Result<(), StorageError> {
        let previous = self.config.split.clone();
        let mut split = split;
        split.normalize();
        self.config.split = split;
        if let Err(error) = self.save() {
            self.config.split = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_download_dir(&mut self, dir: String) -> Result<(), StorageError> {
        let previous = self.config.download_dir.clone();
        self.config.download_dir = dir.trim().to_owned();
        if let Err(error) = self.save() {
            self.config.download_dir = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn add_context_card(
        &mut self,
        title: &str,
        body: &str,
    ) -> Result<crate::context_cards::ContextCard, StorageError> {
        let previous = self.config.context_cards.clone();
        let card = crate::context_cards::add_card(&mut self.config.context_cards, title, body)
            .map_err(StorageError::InvalidBackup)?;
        if let Err(error) = self.save() {
            self.config.context_cards = previous;
            return Err(error);
        }
        Ok(card)
    }

    pub fn update_context_card(
        &mut self,
        id: &str,
        title: &str,
        body: &str,
    ) -> Result<crate::context_cards::ContextCard, StorageError> {
        let previous = self.config.context_cards.clone();
        let card =
            crate::context_cards::update_card(&mut self.config.context_cards, id, title, body)
                .map_err(StorageError::InvalidBackup)?;
        if let Err(error) = self.save() {
            self.config.context_cards = previous;
            return Err(error);
        }
        Ok(card)
    }

    pub fn delete_context_card(&mut self, id: &str) -> Result<bool, StorageError> {
        let previous = self.config.context_cards.clone();
        let deleted = crate::context_cards::delete_card(&mut self.config.context_cards, id);
        if deleted {
            if let Err(error) = self.save() {
                self.config.context_cards = previous;
                return Err(error);
            }
        }
        Ok(deleted)
    }

    fn save(&self) -> Result<(), StorageError> {
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let temporary_path = self.config_path.with_extension("json.tmp");
        let payload = serde_json::to_vec_pretty(&self.config)?;
        let mut file = fs::File::create(&temporary_path)?;
        file.write_all(&payload)?;
        file.sync_all()?;
        fs::rename(temporary_path, &self.config_path)?;
        Ok(())
    }
}

fn create_unique_export_dir(parent: &Path) -> Result<PathBuf, StorageError> {
    for attempt in 0..100 {
        let name = if attempt == 0 {
            "MuseDesk-backup".to_owned()
        } else {
            format!("MuseDesk-backup-{}", attempt + 1)
        };
        let candidate = parent.join(name);
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique backup folder name",
    )
    .into())
}

fn read_backup_json<T: serde::de::DeserializeOwned>(
    backup_dir: &Path,
    file_name: &str,
) -> Result<T, StorageError> {
    let bytes = fs::read(backup_dir.join(file_name)).map_err(|error| {
        StorageError::InvalidBackup(format!("could not read {file_name}: {error}"))
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        StorageError::InvalidBackup(format!("{file_name} is not valid JSON: {error}"))
    })
}

fn copy_profile_tree(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    if !metadata.is_dir() {
        return Err(io::Error::other("profile data path is not a directory"));
    }
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_profile_tree(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn rollback_profile_swaps(swapped_old: &[(PathBuf, PathBuf)], swapped_new: &[PathBuf]) {
    for target in swapped_new {
        let _ = fs::remove_dir_all(target);
    }
    for (target, old_temp) in swapped_old.iter().rev() {
        if old_temp.exists() {
            let _ = fs::rename(old_temp, target);
        }
    }
}

#[cfg(unix)]
fn set_private_dir_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn set_private_dir_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn preserve_corrupt_config(config_path: &Path) -> io::Result<PathBuf> {
    let parent = config_path
        .parent()
        .ok_or_else(|| io::Error::other("config path has no parent directory"))?;

    for _ in 0..8 {
        let backup_path = parent.join(format!("config.corrupt-{}.json", uuid::Uuid::new_v4()));
        let mut backup = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup_path)
        {
            Ok(backup) => backup,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };

        let copy_result = (|| {
            let mut original = fs::File::open(config_path)?;
            io::copy(&mut original, &mut backup)?;
            backup.sync_all()
        })();
        if let Err(error) = copy_result {
            let _ = fs::remove_file(&backup_path);
            return Err(error);
        }
        drop(backup);
        fs::remove_file(config_path)?;
        return Ok(backup_path);
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique config recovery filename",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn config_round_trips_through_disk() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };

        let account_id = {
            let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
            let account = store
                .add_account("Test account".to_owned(), "https://example.com".to_owned())
                .unwrap();
            account.id
        };

        let reopened = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(reopened.account(&account_id).unwrap().name, "Test account");
        assert_eq!(
            reopened.config().active_account_id.as_deref(),
            Some(account_id.as_str())
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_config_is_preserved_and_recovered() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let damaged_contents = b"\xff not valid JSON";
        fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        fs::write(&config_path, damaged_contents).unwrap();

        let store = ConfigStore::open_at(config_path.clone(), profiles).unwrap();

        assert!(store.recovery_notice().is_some());
        assert!(config_path.exists());
        let recovered: AppConfig =
            serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
        assert!(!recovered.accounts.is_empty());

        let backup_path = fs::read_dir(config_path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("config.corrupt-"))
            })
            .expect("corrupt config backup should exist");
        assert_eq!(fs::read(backup_path).unwrap(), damaged_contents);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_account_is_repaired_when_missing() {
        let mut config = AppConfig {
            active_account_id: Some("not-an-account".to_owned()),
            ..AppConfig::default()
        };
        config.normalize();
        assert_eq!(
            config.active_account_id.as_deref(),
            config.accounts.first().map(|account| account.id.as_str())
        );
    }

    #[test]
    fn theme_preference_round_trips_and_legacy_config_defaults_to_system() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };

        {
            let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
            assert_eq!(store.config().theme, ThemePreference::System);
            store.set_theme(ThemePreference::Dark).unwrap();
        }
        let reopened = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        assert_eq!(reopened.config().theme, ThemePreference::Dark);

        // A config written before the theme field existed must keep working.
        let legacy = serde_json::json!({
            "version": 1,
            "accounts": [],
            "active_account_id": null
        });
        fs::write(&config_path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let migrated = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(migrated.config().theme, ThemePreference::System);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_theme_save_keeps_previous_preference() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(store.config().theme, ThemePreference::System);

        fs::remove_dir_all(root.join("config")).unwrap();
        fs::write(root.join("config"), b"not a directory").unwrap();

        assert!(store.set_theme(ThemePreference::Dark).is_err());
        assert_eq!(store.config().theme, ThemePreference::System);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_accounts_updates_config_and_active_selection() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let (first_id, second_id) = {
            let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
            let first = store.config().accounts[0].clone();
            let second = store.config().accounts[1].clone();
            store.set_active_account(&first.id).unwrap();

            let deleted = store.delete_account(&first.id).unwrap().unwrap();
            assert_eq!(deleted.id, first.id);
            assert!(store.account(&first.id).is_none());
            assert_eq!(
                store.config().active_account_id.as_deref(),
                Some(second.id.as_str())
            );

            assert!(store.delete_account(&second.id).unwrap().is_some());
            assert!(store.config().accounts.is_empty());
            assert!(store.config().active_account_id.is_none());
            assert!(store.delete_account(&second.id).unwrap().is_none());
            (first.id, second.id)
        };

        let reopened = ConfigStore::open_at(config_path, profiles).unwrap();
        assert!(reopened.account(&first_id).is_none());
        assert!(reopened.account(&second_id).is_none());
        assert!(reopened.config().accounts.is_empty());
        assert!(reopened.config().active_account_id.is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_background_account_keeps_active_selection() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path, profiles).unwrap();
        let active_id = store.config().accounts[0].id.clone();
        let background_id = store.config().accounts[1].id.clone();

        store.delete_account(&background_id).unwrap().unwrap();

        assert_eq!(
            store.config().active_account_id.as_deref(),
            Some(active_id.as_str())
        );
        assert!(store.account(&background_id).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleting_account_rolls_back_when_save_fails() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path, profiles).unwrap();
        let account_id = store.config().accounts[0].id.clone();
        let account_count = store.config().accounts.len();

        fs::remove_dir_all(root.join("config")).unwrap();
        fs::write(root.join("config"), b"not a directory").unwrap();

        assert!(store.delete_account(&account_id).is_err());
        assert_eq!(store.config().accounts.len(), account_count);
        assert!(store.account(&account_id).is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removing_account_profile_deletes_only_valid_target_profile() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let store = ConfigStore::open_at(config_path, profiles.clone()).unwrap();
        let account = store.config().accounts[0].clone();
        let other = store.config().accounts[1].clone();
        let data_dir = profiles.data.join(&account.id);
        let cache_dir = profiles.cache.join(&account.id);
        let other_dir = profiles.data.join(&other.id);
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&other_dir).unwrap();
        fs::write(data_dir.join("cookie-store"), b"private").unwrap();

        assert!(store.remove_account_profile("../../outside").is_err());
        assert!(store.remove_account_profile(&account.id).is_ok());
        assert!(!data_dir.exists());
        assert!(!cache_dir.exists());
        assert!(other_dir.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rename_account_updates_config_and_rejects_empty_name() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        let account_id = store.config().accounts[0].id.clone();

        let renamed = store.rename_account(&account_id, "  Work Muse  ").unwrap();
        assert_eq!(renamed.name, "Work Muse");
        assert!(matches!(
            store.rename_account(&account_id, "   "),
            Err(StorageError::InvalidAccountName)
        ));
        assert!(matches!(
            store.rename_account("not-an-account", "Nope"),
            Err(StorageError::AccountNotFound)
        ));

        let reopened = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(reopened.account(&account_id).unwrap().name, "Work Muse");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_and_import_restores_accounts_and_profile_data() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let source_config = root.join("source/config/config.json");
        let source_profiles = ProfileRoots {
            data: root.join("source/data/profiles"),
            cache: root.join("source/cache/profiles"),
        };
        let mut source =
            ConfigStore::open_at(source_config.clone(), source_profiles.clone()).unwrap();
        let account_id = source.config().accounts[0].id.clone();
        let other_id = source.config().accounts[1].id.clone();
        source
            .rename_account(&account_id, "Travel account")
            .unwrap();
        source.set_theme(ThemePreference::Dark).unwrap();
        let account_data = source_profiles.data.join(&account_id);
        fs::create_dir_all(account_data.join("localstorage")).unwrap();
        fs::write(account_data.join("cookies.sqlite"), b"session-cookie").unwrap();
        fs::write(account_data.join("localstorage/data.txt"), b"storage-value").unwrap();
        let account_cache = source_profiles.cache.join(&account_id);
        fs::create_dir_all(&account_cache).unwrap();
        fs::write(account_cache.join("cache.bin"), b"do not export").unwrap();

        let exports_parent = root.join("exports");
        fs::create_dir_all(&exports_parent).unwrap();
        let exported = source.export_workspace(&exports_parent).unwrap();
        assert_eq!(exported.file_name().unwrap(), "MuseDesk-backup");
        assert!(exported.join("manifest.json").is_file());
        assert!(exported.join("config.json").is_file());
        assert!(
            exported
                .join("profiles/data")
                .join(&account_id)
                .join("cookies.sqlite")
                .is_file()
        );
        assert!(!exported.join("profiles/cache").exists());

        let destination_config = root.join("destination/config/config.json");
        let destination_profiles = ProfileRoots {
            data: root.join("destination/data/profiles"),
            cache: root.join("destination/cache/profiles"),
        };
        let mut destination =
            ConfigStore::open_at(destination_config.clone(), destination_profiles.clone()).unwrap();
        assert_ne!(destination.config().accounts[0].id, account_id);

        let summary = destination.import_workspace(&exported).unwrap();
        assert_eq!(summary.account_count, 2);
        assert!(summary.config_backup.is_some());
        assert_eq!(destination.config().theme, ThemePreference::Dark);
        assert_eq!(
            destination.config().active_account_id.as_deref(),
            Some(account_id.as_str())
        );
        assert_eq!(
            destination.account(&account_id).unwrap().name,
            "Travel account"
        );
        assert!(destination.account(&other_id).is_some());
        let imported_data = destination_profiles.data.join(&account_id);
        assert_eq!(
            fs::read(imported_data.join("cookies.sqlite")).unwrap(),
            b"session-cookie"
        );
        assert_eq!(
            fs::read(imported_data.join("localstorage/data.txt")).unwrap(),
            b"storage-value"
        );
        assert!(!destination_profiles.cache.join(&account_id).exists());

        let reopened = ConfigStore::open_at(destination_config, destination_profiles).unwrap();
        assert_eq!(
            reopened.account(&account_id).unwrap().name,
            "Travel account"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn account_management_reorder_pin_group_proxy_zoom_and_cards() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        let first_id = store.config().accounts[0].id.clone();
        let second_id = store.config().accounts[1].id.clone();

        store.set_pinned(&second_id, true).unwrap();
        store
            .set_group(&second_id, Some("  Work ".to_owned()))
            .unwrap();
        assert_eq!(store.visible_accounts()[0].id, second_id);
        assert_eq!(store.groups(), vec!["Work".to_owned()]);
        store.set_group_filter(Some("Work".to_owned())).unwrap();
        assert_eq!(store.visible_accounts().len(), 1);
        store.set_group_filter(None).unwrap();

        store.move_account(&second_id, 0).unwrap();
        assert_eq!(store.config().accounts[0].id, second_id);

        store
            .set_proxy_url(&first_id, "http://127.0.0.1:8080".to_owned())
            .unwrap();
        assert!(
            store
                .set_proxy_url(&first_id, "http://user:pass@127.0.0.1:8080".to_owned())
                .is_err()
        );
        assert_eq!(
            store.account(&first_id).unwrap().proxy_url,
            "http://127.0.0.1:8080"
        );

        store.set_zoom(&first_id, 5.0).unwrap();
        assert_eq!(store.account(&first_id).unwrap().zoom_factor, 2.0);

        let card = store.add_context_card("Hello", "Be concise.").unwrap();
        assert_eq!(store.config().context_cards.len(), 1);
        store
            .update_context_card(&card.id, "Hello v2", "Be very concise.")
            .unwrap();
        assert_eq!(store.config().context_cards[0].title, "Hello v2");
        assert!(store.delete_context_card(&card.id).unwrap());
        assert!(store.config().context_cards.is_empty());

        let reopened = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(reopened.config().accounts[0].id, second_id);
        assert!(reopened.account(&second_id).unwrap().pinned);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn split_state_persists_and_rejects_same_account_both_sides() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        let first_id = store.config().accounts[0].id.clone();
        let second_id = store.config().accounts[1].id.clone();
        let mut split = crate::presets::SplitState {
            enabled: true,
            left_account_id: Some(first_id.clone()),
            right_account_id: Some(second_id.clone()),
            ratio: 0.9,
        };
        split.set_ratio(0.9);
        store.set_split(split).unwrap();
        assert_eq!(store.config().split.ratio, 0.75);
        assert!(store.config().split.enabled);

        let reopened = ConfigStore::open_at(config_path, profiles).unwrap();
        assert_eq!(
            reopened.config().split.right_account_id.as_deref(),
            Some(second_id.as_str())
        );
        assert_eq!(
            reopened.config().split.left_account_id.as_deref(),
            Some(first_id.as_str())
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn import_rejects_invalid_backup_without_changing_config() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path, profiles).unwrap();
        let original_ids: Vec<String> = store
            .config()
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        let bogus_backup = root.join("not-a-backup");
        fs::create_dir_all(&bogus_backup).unwrap();

        assert!(matches!(
            store.import_workspace(&bogus_backup),
            Err(StorageError::InvalidBackup(_))
        ));
        let ids: Vec<String> = store
            .config()
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        assert_eq!(ids, original_ids);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn saved_tabs_mute_downloads_and_hibernation_persist() {
        let root = std::env::temp_dir().join(format!("musedesk-test-{}", Uuid::new_v4()));
        let config_path = root.join("config/config.json");
        let profiles = ProfileRoots {
            data: root.join("data/profiles"),
            cache: root.join("cache/profiles"),
        };
        let mut store = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        let first_id = store.config().accounts[0].id.clone();
        let second_id = store.config().accounts[1].id.clone();

        // Mute persists and rename does not touch the note.
        store.set_muted(&first_id, true).unwrap();
        assert!(store.account(&first_id).unwrap().muted);
        store.set_note(&first_id, "keep me").unwrap();
        store.rename_account(&first_id, "Renamed").unwrap();
        assert_eq!(store.account(&first_id).unwrap().note, "keep me");

        // Saved tabs round-trip through a reopen.
        let mut tab = crate::tabs::Tab::new(&first_id, "https://muse.ai");
        tab.title = "Muse chat".to_owned();
        let mut active = std::collections::BTreeMap::new();
        active.insert(first_id.clone(), tab.id.clone());
        store.set_saved_tabs(vec![tab.clone()], active).unwrap();
        let reopened = ConfigStore::open_at(config_path.clone(), profiles.clone()).unwrap();
        assert_eq!(reopened.config().saved_tabs.len(), 1);
        assert_eq!(reopened.config().saved_tabs[0].title, "Muse chat");
        assert_eq!(
            reopened.config().active_tab_by_account.get(&first_id),
            Some(&tab.id)
        );

        // Download history and hibernated groups persist.
        store
            .add_download_record(crate::downloads::DownloadRecord::finished(
                "report.pdf",
                std::path::Path::new("/tmp/report.pdf"),
            ))
            .unwrap();
        assert_eq!(store.config().download_history.len(), 1);
        store
            .set_group(&second_id, Some("Work".to_owned()))
            .unwrap();
        store.set_hibernated_group("Work", true).unwrap();
        assert_eq!(store.config().hibernated_groups, vec!["Work".to_owned()]);
        store.set_hibernated_group("Work", false).unwrap();
        assert!(store.config().hibernated_groups.is_empty());
        store
            .set_last_important_status("Download finished: report.pdf")
            .unwrap();
        assert_eq!(
            store.config().last_important_status,
            "Download finished: report.pdf"
        );
        store.clear_download_history().unwrap();
        assert!(store.config().download_history.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
