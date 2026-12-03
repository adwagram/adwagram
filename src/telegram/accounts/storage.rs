use std::fs;
use std::path::PathBuf;

use libadwaita::glib;

use crate::i18n::{gettext, gettext_format};

use super::types::{AccountManager, AccountManagerError, AccountProfile, AccountStore};

impl AccountManager {
    pub fn open() -> Result<Self, AccountManagerError> {
        Self::open_at(
            glib::user_data_dir().join("adwagram"),
            glib::user_cache_dir().join("adwagram"),
        )
    }

    pub(super) fn open_at(
        data_directory: PathBuf,
        cache_directory: PathBuf,
    ) -> Result<Self, AccountManagerError> {
        fs::create_dir_all(&data_directory).map_err(|error| {
            let path = data_directory.display().to_string();
            AccountManagerError(gettext_format(
                "Could not create {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })?;
        fs::create_dir_all(&cache_directory).map_err(|error| {
            let path = cache_directory.display().to_string();
            AccountManagerError(gettext_format(
                "Could not create {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })?;

        let store_path = data_directory.join("accounts.json");
        let mut store: AccountStore = match fs::read(&store_path) {
            Ok(contents) => serde_json::from_slice(&contents).map_err(|error| {
                let path = store_path.display().to_string();
                AccountManagerError(gettext_format(
                    "Invalid account file {path}: {error}",
                    &[("path", &path), ("error", &error.to_string())],
                ))
            })?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => AccountStore::default(),
            Err(error) => {
                let path = store_path.display().to_string();
                return Err(AccountManagerError(gettext_format(
                    "Could not read {path}: {error}",
                    &[("path", &path), ("error", &error.to_string())],
                )));
            }
        };

        if store
            .accounts
            .iter()
            .any(|account| !valid_account_id(&account.id))
        {
            return Err(AccountManagerError(gettext(
                "accounts.json contains an invalid account ID",
            )));
        }
        let minimum_next_account_number = store
            .accounts
            .iter()
            .filter_map(|account| account.id.strip_prefix("account_")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0)
            .max(max_account_directory_number(&data_directory)?)
            .saturating_add(1);
        if store.next_account_number < minimum_next_account_number {
            store.next_account_number = minimum_next_account_number;
        }

        let mut manager = Self {
            data_directory,
            cache_directory,
            store,
        };
        if !manager
            .store
            .accounts
            .iter()
            .any(|account| Some(account.id.as_str()) == manager.store.active_account_id.as_deref())
        {
            manager.store.active_account_id = manager
                .store
                .accounts
                .first()
                .map(|account| account.id.clone());
            manager.save()?;
        }
        Ok(manager)
    }

    pub fn profiles(&self) -> &[AccountProfile] {
        &self.store.accounts
    }

    pub fn active_id(&self) -> Option<&str> {
        self.store.active_account_id.as_deref()
    }

    pub fn create_account(&mut self) -> Result<AccountProfile, AccountManagerError> {
        let previous_store = self.store.clone();
        let next_number = self.store.next_account_number.max(
            self.store
                .accounts
                .iter()
                .filter_map(|account| account.id.strip_prefix("account_")?.parse::<u64>().ok())
                .max()
                .unwrap_or(0)
                .max(max_account_directory_number(&self.data_directory)?)
                .saturating_add(1),
        );
        self.store.next_account_number = next_number
            .checked_add(1)
            .ok_or_else(|| AccountManagerError(gettext("No account IDs are available")))?;
        let profile = AccountProfile {
            id: format!("account_{next_number}"),
            display_name: gettext_format(
                "Account {number}",
                &[("number", &next_number.to_string())],
            ),
            username: None,
            phone_number: None,
            avatar_path: None,
        };
        self.store.accounts.push(profile.clone());
        if self.store.active_account_id.is_none() {
            self.store.active_account_id = Some(profile.id.clone());
        }
        self.save_or_restore(previous_store)?;
        Ok(profile)
    }

    pub fn set_active(&mut self, account_id: &str) -> Result<(), AccountManagerError> {
        if !self
            .store
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            return Err(AccountManagerError(gettext_format(
                "Account not found: {account_id}",
                &[("account_id", account_id)],
            )));
        }
        let previous_store = self.store.clone();
        self.store.active_account_id = Some(account_id.to_owned());
        self.save_or_restore(previous_store)
    }

    pub fn update_identity(
        &mut self,
        account_id: &str,
        display_name: Option<String>,
        username: Option<String>,
        phone_number: Option<String>,
    ) -> Result<(), AccountManagerError> {
        let previous_store = self.store.clone();
        let account = self
            .store
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
            .ok_or_else(|| {
                AccountManagerError(gettext_format(
                    "Account not found: {account_id}",
                    &[("account_id", account_id)],
                ))
            })?;
        if let Some(display_name) = display_name.filter(|name| !name.trim().is_empty()) {
            account.display_name = display_name;
        }
        account.username = username.filter(|username| !username.trim().is_empty());
        account.phone_number = phone_number;
        self.save_or_restore(previous_store)
    }

    pub fn remove_account(&mut self, account_id: &str) -> Result<bool, AccountManagerError> {
        let Some(index) = self
            .store
            .accounts
            .iter()
            .position(|account| account.id == account_id)
        else {
            return Ok(false);
        };
        let previous_store = self.store.clone();
        self.store.accounts.remove(index);
        if self.store.active_account_id.as_deref() == Some(account_id) {
            self.store.active_account_id = self
                .store
                .accounts
                .first()
                .map(|account| account.id.clone());
        }
        self.save_or_restore(previous_store)?;
        Ok(true)
    }

    pub fn directories(&self, account_id: &str) -> Result<(PathBuf, PathBuf), AccountManagerError> {
        if !self
            .store
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            return Err(AccountManagerError(gettext_format(
                "Account not found: {account_id}",
                &[("account_id", account_id)],
            )));
        }
        Ok((
            self.data_directory.join(account_id),
            self.cache_directory.join(account_id),
        ))
    }

    fn save(&self) -> Result<(), AccountManagerError> {
        let path = self.data_directory.join("accounts.json");
        let temporary_path = self.data_directory.join("accounts.json.tmp");
        let contents = serde_json::to_vec_pretty(&self.store).map_err(|error| {
            AccountManagerError(gettext_format(
                "Could not serialize accounts: {error}",
                &[("error", &error.to_string())],
            ))
        })?;
        fs::write(&temporary_path, contents).map_err(|error| {
            let path = temporary_path.display().to_string();
            AccountManagerError(gettext_format(
                "Could not write {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })?;
        fs::rename(&temporary_path, &path).map_err(|error| {
            let path = path.display().to_string();
            AccountManagerError(gettext_format(
                "Could not update {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })
    }

    fn save_or_restore(&mut self, previous_store: AccountStore) -> Result<(), AccountManagerError> {
        match self.save() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.store = previous_store;
                Err(error)
            }
        }
    }

    pub fn update_avatar_path(
        &mut self,
        account_id: &str,
        avatar_path: Option<String>,
    ) -> Result<(), AccountManagerError> {
        let previous_store = self.store.clone();
        let account = self
            .store
            .accounts
            .iter_mut()
            .find(|account| account.id == account_id)
            .ok_or_else(|| {
                AccountManagerError(gettext_format(
                    "Account not found: {account_id}",
                    &[("account_id", account_id)],
                ))
            })?;
        account.avatar_path = avatar_path.filter(|path| !path.trim().is_empty());
        self.save_or_restore(previous_store)
    }
}

fn max_account_directory_number(directory: &PathBuf) -> Result<u64, AccountManagerError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            let path = directory.display().to_string();
            return Err(AccountManagerError(gettext_format(
                "Could not read {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            )));
        }
    };

    let mut maximum = 0;
    for entry in entries {
        let entry = entry.map_err(|error| {
            AccountManagerError(gettext_format(
                "Could not read account directory: {error}",
                &[("error", &error.to_string())],
            ))
        })?;
        if let Some(number) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix("account_"))
            .and_then(|number| number.parse::<u64>().ok())
        {
            maximum = maximum.max(number);
        }
    }
    Ok(maximum)
}

fn valid_account_id(account_id: &str) -> bool {
    account_id.strip_prefix("account_").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}