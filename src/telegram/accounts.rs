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

#[derive(Default, Deserialize, Serialize)]
struct AccountStore {
    #[serde(default)]
    accounts: Vec<AccountProfile>,
    #[serde(default)]
    active_account_id: Option<String>,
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
        let store = match fs::read(&store_path) {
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
        let next_number = self
            .store
            .accounts
            .iter()
            .filter_map(|account| account.id.strip_prefix("account_")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0)
            + 1;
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
        self.save()?;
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
        self.store.active_account_id = Some(account_id.to_owned());
        self.save()
    }

    pub fn update_identity(
        &mut self,
        account_id: &str,
        display_name: Option<String>,
        username: Option<String>,
        phone_number: Option<String>,
    ) -> Result<(), AccountManagerError> {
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
        self.save()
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
        self.store.accounts.remove(index);
        if self.store.active_account_id.as_deref() == Some(account_id) {
            self.store.active_account_id = self
                .store
                .accounts
                .first()
                .map(|account| account.id.clone());
        }
        self.save()?;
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

        assert_eq!(manager.active_id(), Some(second.id.as_str()));
        assert_eq!(
            manager.directories(&first.id).expect("first paths"),
            (
                data_directory.join(&first.id),
                cache_directory.join(&first.id)
            )
        );
        assert_ne!(
            manager.directories(&first.id).expect("first paths"),
            manager.directories(&second.id).expect("second paths")
        );

        let reopened =
            AccountManager::open_at(data_directory, cache_directory).expect("account store reload");
        assert_eq!(reopened.profiles().len(), 2);
        assert_eq!(reopened.active_id(), Some(second.id.as_str()));
        assert_eq!(reopened.profiles()[0].display_name, "Ada Lovelace");
        assert_eq!(reopened.profiles()[0].username.as_deref(), Some("ada"));
        assert_eq!(
            reopened.profiles()[0].phone_number.as_deref(),
            Some("+390000000000")
        );

        fs::remove_dir_all(&root).expect("temporary account data should be removed");
    }
}
