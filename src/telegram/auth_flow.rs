use std::env;
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::i18n::{gettext, gettext_format};

use super::client::ClientError;

pub(crate) struct TdlibParameters {
    pub(crate) api_id: i32,
    pub(crate) api_hash: String,
    pub(crate) database_directory: PathBuf,
    pub(crate) files_directory: PathBuf,
    pub(crate) system_language_code: String,
}

impl TdlibParameters {
    pub(crate) fn load(
        database_directory: PathBuf,
        files_directory: PathBuf,
    ) -> Result<Self, ClientError> {
        let api_id = env::var("TG_API_ID")
            .map_err(|_| ClientError(gettext("TG_API_ID is not set")))?
            .parse::<i32>()
            .map_err(|_| ClientError(gettext("TG_API_ID must be an integer")))?;
        if api_id <= 0 {
            return Err(ClientError(gettext("TG_API_ID must be positive")));
        }

        let api_hash =
            env::var("TG_API_HASH").map_err(|_| ClientError(gettext("TG_API_HASH is not set")))?;
        if api_hash.is_empty() {
            return Err(ClientError(gettext("TG_API_HASH cannot be empty")));
        }

        fs::create_dir_all(&database_directory).map_err(|error| {
            let path = database_directory.display().to_string();
            ClientError(gettext_format(
                "Could not create {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })?;
        fs::create_dir_all(&files_directory).map_err(|error| {
            let path = files_directory.display().to_string();
            ClientError(gettext_format(
                "Could not create {path}: {error}",
                &[("path", &path), ("error", &error.to_string())],
            ))
        })?;

        let system_language_code = env::var("LANG")
            .unwrap_or_else(|_| "en".into())
            .split(['_', '.', '@'])
            .next()
            .filter(|language| !language.is_empty() && *language != "C" && *language != "POSIX")
            .unwrap_or("en")
            .to_owned();

        Ok(Self {
            api_id,
            api_hash,
            database_directory,
            files_directory,
            system_language_code,
        })
    }

    pub(crate) fn request(&self, legacy_nested_parameters: bool) -> Value {
        let parameters = json!({
            "use_test_dc": false,
            "database_directory": self.database_directory.to_string_lossy(),
            "files_directory": self.files_directory.to_string_lossy(),
            "database_encryption_key": "",
            "use_file_database": true,
            "use_chat_info_database": true,
            "use_message_database": true,
            "use_secret_chats": false,
            "api_id": self.api_id,
            "api_hash": self.api_hash,
            "system_language_code": self.system_language_code,
            "device_model": "Desktop",
            "system_version": env::consts::OS,
            "application_version": "0.1.0"
        });

        if legacy_nested_parameters {
            json!({
                "@type": "setTdlibParameters",
                "@extra": "adwagram-set-tdlib-parameters",
                "parameters": parameters
            })
        } else {
            let mut request = parameters;
            request["@type"] = json!("setTdlibParameters");
            request["@extra"] = json!("adwagram-set-tdlib-parameters");
            request
        }
    }
}

pub(crate) fn normalize_authorization_state(response: Value) -> (Value, Option<String>) {
    if response
        .get("@type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.starts_with("authorizationState"))
    {
        let state = response;
        let state_type = state
            .get("@type")
            .and_then(Value::as_str)
            .map(str::to_owned);
        (
            json!({
                "@type": "updateAuthorizationState",
                "authorization_state": state
            }),
            state_type,
        )
    } else {
        let state_type = response
            .pointer("/authorization_state/@type")
            .and_then(Value::as_str)
            .map(str::to_owned);
        (response, state_type)
    }
}

pub(crate) fn tdlib_parameters_are_ready(state: &str) -> bool {
    !matches!(
        state,
        "authorizationStateWaitTdlibParameters"
            | "authorizationStateWaitEncryptionKey"
            | "authorizationStateClosed"
    )
}