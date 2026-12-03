use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AccountProfile {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub username: Option<String>,
    pub phone_number: Option<String>,
    #[serde(default)]
    pub avatar_path: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct AccountStore {
    #[serde(default)]
    pub(super) accounts: Vec<AccountProfile>,
    #[serde(default)]
    pub(super) active_account_id: Option<String>,
    #[serde(default = "first_account_number")]
    pub(super) next_account_number: u64,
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
    pub(super) data_directory: PathBuf,
    pub(super) cache_directory: PathBuf,
    pub(super) store: AccountStore,
}

#[derive(Debug)]
pub struct AccountManagerError(pub(super) String);

impl fmt::Display for AccountManagerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for AccountManagerError {}

pub(super) fn first_account_number() -> u64 {
    1
}