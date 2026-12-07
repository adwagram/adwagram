use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::helpers::ensure_dir;

use super::types::{AccountManager, AccountManagerError, AccountProfile, AccountStore};

fn xdg_dir(env_key: &str, fallback_subpath: &str) -> PathBuf {
    if let Some(path) = env::var_os(env_key).filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    home.join(fallback_subpath)
}

impl AccountManager {
    pub fn open() -> Result<Self, AccountManagerError> {
        Self::open_at(
            xdg_dir("XDG_DATA_HOME", ".local/share").join("adwagram"),
            xdg_dir("XDG_CACHE_HOME", ".cache").join("adwagram"),
        )
    }

    pub(super) fn open_at(
        data_directory: PathBuf,
        cache_directory: PathBuf,
    ) -> Result<Self, AccountManagerError> {
        ensure_dir(&data_directory).map_err(AccountManagerError)?;
        ensure_dir(&cache_directory).map_err(AccountManagerError)?;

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

        let minimum_next = next_account_number(&store.accounts, &data_directory)?;
        if store.next_account_number < minimum_next {
            store.next_account_number = minimum_next;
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
        let minimum_next = next_account_number(&self.store.accounts, &self.data_directory)?;
        self.mutate_store(|store| {
            let next_number = store.next_account_number.max(minimum_next);
            store.next_account_number = next_number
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
            store.accounts.push(profile.clone());
            if store.active_account_id.is_none() {
                store.active_account_id = Some(profile.id.clone());
            }
            Ok(profile)
        })
    }

    pub fn set_active(&mut self, account_id: &str) -> Result<(), AccountManagerError> {
        self.ensure_account_exists(account_id)?;
        self.mutate_store(|store| {
            store.active_account_id = Some(account_id.to_owned());
            Ok(())
        })
    }

    pub fn update_identity(
        &mut self,
        account_id: &str,
        display_name: Option<String>,
        username: Option<String>,
        phone_number: Option<String>,
    ) -> Result<(), AccountManagerError> {
        self.mutate_store(|store| {
            let account = account_mut(store, account_id)?;
            if let Some(display_name) = display_name.filter(|name| !name.trim().is_empty()) {
                account.display_name = display_name;
            }
            account.username = username.filter(|username| !username.trim().is_empty());
            account.phone_number = phone_number;
            Ok(())
        })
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
        self.mutate_store(|store| {
            store.accounts.remove(index);
            if store.active_account_id.as_deref() == Some(account_id) {
                store.active_account_id = store.accounts.first().map(|account| account.id.clone());
            }
            Ok(true)
        })
    }

    pub fn directories(&self, account_id: &str) -> Result<(PathBuf, PathBuf), AccountManagerError> {
        self.ensure_account_exists(account_id)?;
        Ok((
            self.data_directory.join(account_id),
            self.cache_directory.join(account_id),
        ))
    }

    pub fn update_avatar_path(
        &mut self,
        account_id: &str,
        avatar_path: Option<String>,
    ) -> Result<(), AccountManagerError> {
        self.mutate_store(|store| {
            let account = account_mut(store, account_id)?;
            account.avatar_path = avatar_path.filter(|path| !path.trim().is_empty());
            Ok(())
        })
    }

    fn ensure_account_exists(&self, account_id: &str) -> Result<(), AccountManagerError> {
        if self
            .store
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            Ok(())
        } else {
            Err(account_not_found(account_id))
        }
    }

    fn mutate_store<T, F>(&mut self, mutate: F) -> Result<T, AccountManagerError>
    where
        F: FnOnce(&mut AccountStore) -> Result<T, AccountManagerError>,
    {
        let previous_store = self.store.clone();
        let result = mutate(&mut self.store)?;
        if let Err(error) = self.save() {
            self.store = previous_store;
            return Err(error);
        }
        Ok(result)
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
}

fn account_not_found(account_id: &str) -> AccountManagerError {
    AccountManagerError(gettext_format(
        "Account not found: {account_id}",
        &[("account_id", account_id)],
    ))
}

fn account_mut<'a>(
    store: &'a mut AccountStore,
    account_id: &str,
) -> Result<&'a mut AccountProfile, AccountManagerError> {
    store
        .accounts
        .iter_mut()
        .find(|account| account.id == account_id)
        .ok_or_else(|| account_not_found(account_id))
}

fn next_account_number(
    accounts: &[AccountProfile],
    data_directory: &Path,
) -> Result<u64, AccountManagerError> {
    let max_in_store = accounts
        .iter()
        .filter_map(|account| account.id.strip_prefix("account_")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let max_on_disk = max_account_directory_number(data_directory)?;
    Ok(max_in_store.max(max_on_disk).saturating_add(1))
}

fn max_account_directory_number(directory: &Path) -> Result<u64, AccountManagerError> {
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