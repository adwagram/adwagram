use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::thread;

use async_channel::{Receiver, Sender};
use serde_json::Value;

use crate::i18n::{gettext, gettext_format};

use super::auth_flow::TdlibParameters;
use super::ffi;
use super::receiver::{configure_tdlib_logging, spawn_receive_thread};

#[derive(Clone)]
pub struct Client {
    client_id: i32,
    requests: Sender<RuntimeCommand>,
}

pub struct TdlibRuntime {
    requests: Sender<RuntimeCommand>,
    receive_thread: Option<thread::JoinHandle<()>>,
}

pub(crate) enum RuntimeCommand {
    Register {
        client_id: i32,
        parameters: TdlibParameters,
        updates: Sender<Value>,
    },
    Send {
        client_id: i32,
        request: Value,
    },
    Shutdown,
}

pub(crate) struct RuntimeClient {
    pub(crate) parameters: TdlibParameters,
    pub(crate) updates: Sender<Value>,
    pub(crate) pending_requests: VecDeque<Value>,
    pub(crate) parameters_sent: bool,
    pub(crate) legacy_parameters_tried: bool,
    pub(crate) initialized: bool,
}

#[derive(Debug)]
pub struct ClientError(pub(crate) String);

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for ClientError {}

impl TdlibRuntime {
    pub fn new() -> Result<Self, ClientError> {
        configure_tdlib_logging();
        let (requests, requests_rx) = async_channel::unbounded();
        let receive_thread = spawn_receive_thread(requests_rx).map_err(|error| {
            ClientError(gettext_format(
                "Could not start td_receive: {error}",
                &[("error", &error.to_string())],
            ))
        })?;

        Ok(Self {
            requests,
            receive_thread: Some(receive_thread),
        })
    }

    pub fn create_client(
        &self,
        database_directory: PathBuf,
        files_directory: PathBuf,
    ) -> Result<(Client, Receiver<Value>), ClientError> {
        let parameters = TdlibParameters::load(database_directory, files_directory)?;
        let client_id = unsafe { ffi::td_create_client_id() };
        if client_id <= 0 {
            return Err(ClientError(gettext(
                "TDLib did not return a valid client ID",
            )));
        }

        let (updates_tx, updates_rx) = async_channel::unbounded();
        self.requests
            .try_send(RuntimeCommand::Register {
                client_id,
                parameters,
                updates: updates_tx,
            })
            .map_err(|error| {
                ClientError(gettext_format(
                    "TDLib runtime is unavailable: {error}",
                    &[("error", &error.to_string())],
                ))
            })?;

        Ok((
            Client {
                client_id,
                requests: self.requests.clone(),
            },
            updates_rx,
        ))
    }
}

impl Drop for TdlibRuntime {
    fn drop(&mut self) {
        let _ = self.requests.try_send(RuntimeCommand::Shutdown);
        let Some(receive_thread) = self.receive_thread.take() else {
            return;
        };
        let joiner = thread::Builder::new()
            .name("tdlib-receive-join".into())
            .spawn(move || {
                if receive_thread.join().is_err() {
                    eprintln!("Il thread td_receive è terminato con un panic");
                }
            });
        if let Err(error) = joiner {
            eprintln!("Impossibile attendere la chiusura del thread td_receive: {error}");
        }
    }
}

impl Client {
    pub fn send(&self, request: Value) -> Result<(), String> {
        self.requests
            .try_send(RuntimeCommand::Send {
                client_id: self.client_id,
                request,
            })
            .map_err(|error| {
                gettext_format(
                    "TDLib channel is unavailable: {error}",
                    &[("error", &error.to_string())],
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use async_channel::unbounded;
    use serde_json::json;
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;

    use crate::telegram::auth_flow::{
        normalize_authorization_state, tdlib_parameters_are_ready, TdlibParameters,
    };
    use crate::telegram::client::RuntimeClient;
    use crate::telegram::receiver::handle_response;

    #[test]
    fn holds_login_requests_until_tdlib_is_initialized() {
        assert!(!tdlib_parameters_are_ready(
            "authorizationStateWaitTdlibParameters"
        ));
        assert!(!tdlib_parameters_are_ready(
            "authorizationStateWaitEncryptionKey"
        ));
        assert!(tdlib_parameters_are_ready(
            "authorizationStateWaitPhoneNumber"
        ));
        assert!(tdlib_parameters_are_ready(
            "authorizationStateWaitOtherDeviceConfirmation"
        ));
        assert!(!tdlib_parameters_are_ready("authorizationStateClosed"));
    }

    #[test]
    fn normalizes_get_authorization_state_response_for_the_ui() {
        let (update, state) = normalize_authorization_state(json!({
            "@type": "authorizationStateWaitTdlibParameters"
        }));

        assert_eq!(
            state.as_deref(),
            Some("authorizationStateWaitTdlibParameters")
        );
        assert_eq!(
            update,
            json!({
                "@type": "updateAuthorizationState",
                "authorization_state": {
                    "@type": "authorizationStateWaitTdlibParameters"
                }
            })
        );
    }

    #[test]
    fn tdlib_parameters_include_explicit_test_and_database_keys() {
        let parameters = TdlibParameters {
            api_id: 1,
            api_hash: "test-hash".into(),
            database_directory: PathBuf::from("/tmp/adwagram-db"),
            files_directory: PathBuf::from("/tmp/adwagram-files"),
            system_language_code: "en".into(),
        }
        .request(false);

        assert_eq!(parameters["use_test_dc"].as_bool(), Some(false));
        assert_eq!(parameters["database_encryption_key"].as_str(), Some(""));
        assert_eq!(
            parameters["@extra"].as_str(),
            Some("adwagram-set-tdlib-parameters")
        );
        assert_eq!(parameters["api_id"].as_i64(), Some(1));
        assert_eq!(parameters["api_hash"].as_str(), Some("test-hash"));
        assert_eq!(parameters["system_language_code"].as_str(), Some("en"));
        assert_eq!(parameters["device_model"].as_str(), Some("Desktop"));
        assert_eq!(parameters["application_version"].as_str(), Some("0.1.0"));
        assert!(parameters.get("parameters").is_none());

        let legacy_parameters = TdlibParameters {
            api_id: 1,
            api_hash: "test-hash".into(),
            database_directory: PathBuf::from("/tmp/adwagram-db"),
            files_directory: PathBuf::from("/tmp/adwagram-files"),
            system_language_code: "en".into(),
        }
        .request(true);
        assert_eq!(legacy_parameters["parameters"]["api_id"].as_i64(), Some(1));
        assert_eq!(
            legacy_parameters["@extra"].as_str(),
            Some("adwagram-set-tdlib-parameters")
        );
    }

    #[test]
    fn forwards_correlated_tdlib_errors_to_the_update_channel() {
        let (updates, receiver) = unbounded();
        let mut clients = HashMap::from([(
            7,
            RuntimeClient {
                parameters: TdlibParameters {
                    api_id: 1,
                    api_hash: "test-hash".into(),
                    database_directory: PathBuf::from("/tmp/adwagram-db"),
                    files_directory: PathBuf::from("/tmp/adwagram-files"),
                    system_language_code: "en".into(),
                },
                updates,
                pending_requests: VecDeque::new(),
                parameters_sent: true,
                legacy_parameters_tried: false,
                initialized: true,
            },
        )]);
        let error = json!({
            "@type": "error",
            "@extra": "adwagram-history:42:3:8",
            "code": 400,
            "message": "Invalid history request"
        });

        assert!(!handle_response(7, error.clone(), &mut clients));
        assert_eq!(
            receiver
                .try_recv()
                .expect("error update should be forwarded"),
            error
        );
    }
}