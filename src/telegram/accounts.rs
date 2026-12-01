use std::error::Error;
use std::fmt;
use std::fs;
use std::path::PathBuf;

use libadwaita::glib;
use serde::{Deserialize, Serialize};

use crate::i18n::{gettext, gettext_format};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AccountProfile {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub username: Option<String>,
    pub phone_number: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct AccountStore {
    #[serde(default)]
    accounts: Vec<AccountProfile>,
    #[serde(default)]
    active_account_id: Option<String>,
    #[serde(default = "first_account_number")]
    next_account_number: u64,
}

impl Default for AccountStore {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            active_account_id: None,
            next_account_number: first_account_number(),
        }
    }
}

pub struct AccountManager {
    data_directory: PathBuf,
    cache_directory: PathBuf,
    store: AccountStore,
}

#[derive(Debug)]
pub struct AccountManagerError(String);

impl fmt::Display for AccountManagerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for AccountManagerError {}

impl AccountManager {
    pub fn open() -> Result<Self, AccountManagerError> {
        Self::open_at(
            glib::user_data_dir().join("adwagram"),
            glib::user_cache_dir().join("adwagram"),
        )
    }

    fn open_at(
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
}

fn first_account_number() -> u64 {
    1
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

#[cfg(test)]
mod tests {
    use super::AccountManager;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn persists_profiles_active_selection_and_isolated_directories() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "adwagram-accounts-test-{}-{unique}",
            std::process::id()
        ));
        let data_directory = root.join("data");
        let cache_directory = root.join("cache");

        let mut manager = AccountManager::open_at(data_directory.clone(), cache_directory.clone())
            .expect("account store should open");
        let first = manager
            .create_account()
            .expect("first account should be created");
        let second = manager
            .create_account()
            .expect("second account should be created");
        manager
            .update_identity(
                &first.id,
                Some("Ada Lovelace".to_owned()),
                Some("ada".to_owned()),
                Some("+390000000000".to_owned()),
            )
            .expect("account identity should be saved");
        manager
            .set_active(&second.id)
            .expect("second account should become active");
        manager
            .remove_account(&second.id)
            .expect("second account should be removed");
        let replacement = manager
            .create_account()
            .expect("replacement account should be created");

        assert_eq!(replacement.id, "account_3");
        assert_eq!(manager.active_id(), Some(first.id.as_str()));
        assert_eq!(
            manager.directories(&first.id).expect("first paths"),
            (
                data_directory.join(&first.id),
                cache_directory.join(&first.id)
            )
        );
        assert_ne!(
            manager.directories(&first.id).expect("first paths"),
            manager
                .directories(&replacement.id)
                .expect("replacement paths")
        );

        let mut reopened =
            AccountManager::open_at(data_directory, cache_directory).expect("account store reload");
        assert_eq!(reopened.profiles().len(), 2);
        assert_eq!(reopened.active_id(), Some(first.id.as_str()));
        assert_eq!(reopened.profiles()[0].display_name, "Ada Lovelace");
        assert_eq!(reopened.profiles()[0].username.as_deref(), Some("ada"));
        assert_eq!(
            reopened.profiles()[0].phone_number.as_deref(),
            Some("+390000000000")
        );
        assert_eq!(
            reopened
                .create_account()
                .expect("next account number should persist")
                .id,
            "account_4"
        );

        fs::remove_dir_all(&root).expect("temporary account data should be removed");
    }

    #[test]
    fn does_not_reuse_ids_with_leftover_tdlib_directories() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "adwagram-account-directory-test-{}-{unique}",
            std::process::id()
        ));
        let data_directory = root.join("data");
        let cache_directory = root.join("cache");
        fs::create_dir_all(data_directory.join("account_8"))
            .expect("leftover TDLib directory should be created");

        let mut manager = AccountManager::open_at(data_directory.clone(), cache_directory.clone())
            .expect("account store should open");
        let account = manager
            .create_account()
            .expect("new account should be created");

        assert_eq!(account.id, "account_9");
        assert_eq!(
            manager.directories(&account.id).expect("account paths"),
            (
                data_directory.join(&account.id),
                cache_directory.join(&account.id)
            )
        );
        fs::remove_dir_all(&root).expect("temporary account data should be removed");
    }
}
