use std::collections::{HashMap, VecDeque};
use std::env;
use std::error::Error;
use std::ffi::{CStr, CString};
use std::fmt;
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use serde_json::{json, Value};

use crate::i18n::{gettext, gettext_format};

use super::ffi;

#[derive(Clone)]
pub struct Client {
    client_id: i32,
    requests: Sender<RuntimeCommand>,
}

pub struct TdlibRuntime {
    requests: Sender<RuntimeCommand>,
    receive_thread: Option<thread::JoinHandle<()>>,
}

enum RuntimeCommand {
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

struct RuntimeClient {
    parameters: TdlibParameters,
    updates: Sender<Value>,
    pending_requests: VecDeque<Value>,
    parameters_sent: bool,
    legacy_parameters_tried: bool,
    initialized: bool,
}

struct TdlibParameters {
    api_id: i32,
    api_hash: String,
    database_directory: PathBuf,
    files_directory: PathBuf,
    system_language_code: String,
}

#[derive(Debug)]
pub struct ClientError(String);

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for ClientError {}

impl TdlibParameters {
    fn load(database_directory: PathBuf, files_directory: PathBuf) -> Result<Self, ClientError> {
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

    fn request(&self, legacy_nested_parameters: bool) -> Value {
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

impl TdlibRuntime {
    pub fn new() -> Result<Self, ClientError> {
        configure_tdlib_logging();
        let (requests, requests_rx) = async_channel::unbounded();
        let receive_thread = thread::Builder::new()
            .name("tdlib-receive".into())
            .spawn(move || {
                eprintln!("TDLib td_receive thread started");
                let mut clients = HashMap::<i32, RuntimeClient>::new();
                let mut shutdown_deadline = None;

                loop {
                    while let Ok(command) = requests_rx.try_recv() {
                        match command {
                            RuntimeCommand::Register {
                                client_id,
                                parameters,
                                updates,
                            } => {
                                clients.insert(
                                    client_id,
                                    RuntimeClient {
                                        parameters,
                                        updates,
                                        pending_requests: VecDeque::new(),
                                        parameters_sent: false,
                                        legacy_parameters_tried: false,
                                        initialized: false,
                                    },
                                );
                                if let Err(error) = send_to_tdlib(
                                    client_id,
                                    json!({
                                        "@type": "getAuthorizationState",
                                        "@extra": "adwagram-initial-auth-state"
                                    }),
                                ) {
                                    eprintln!(
                                        "Impossibile leggere lo stato iniziale di TDLib: {error}"
                                    );
                                }
                            }
                            RuntimeCommand::Send { client_id, request } => {
                                if let Some(client) = clients.get_mut(&client_id) {
                                    if client.initialized || request_type(&request) == Some("close")
                                    {
                                        if let Err(error) = send_to_tdlib(client_id, request) {
                                            eprintln!(
                                                "Impossibile inviare richiesta TDLib: {error}"
                                            );
                                        }
                                    } else {
                                        client.pending_requests.push_back(request);
                                    }
                                }
                            }
                            RuntimeCommand::Shutdown => {
                                shutdown_deadline = Some(Instant::now() + Duration::from_secs(3));
                                for client_id in clients.keys().copied() {
                                    if let Err(error) =
                                        send_to_tdlib(client_id, json!({"@type": "close"}))
                                    {
                                        eprintln!("Impossibile chiudere client TDLib: {error}");
                                    }
                                }
                            }
                        }
                    }

                    if shutdown_deadline
                        .is_some_and(|deadline| clients.is_empty() || Instant::now() >= deadline)
                    {
                        break;
                    }

                    let response = unsafe { ffi::td_receive(0.1) };
                    if response.is_null() {
                        continue;
                    }
                    let response = unsafe { CStr::from_ptr(response) }
                        .to_string_lossy()
                        .into_owned();
                    let response: Value = match serde_json::from_str(&response) {
                        Ok(response) => response,
                        Err(error) => {
                            eprintln!("Risposta JSON TDLib non valida: {error}");
                            continue;
                        }
                    };
                    let client_id = response
                        .get("@client_id")
                        .and_then(Value::as_i64)
                        .and_then(|id| i32::try_from(id).ok());
                    let Some(client_id) = client_id else {
                        eprintln!("Risposta TDLib senza @client_id");
                        continue;
                    };
                    match catch_unwind(AssertUnwindSafe(|| {
                        handle_response(client_id, response, &mut clients)
                    })) {
                        Ok(true) => {
                            clients.remove(&client_id);
                        }
                        Ok(false) => {}
                        Err(_) => {
                            eprintln!(
                                "Panico durante la gestione di una risposta TDLib per client {client_id}; chiudo il client"
                            );
                            clients.remove(&client_id);
                        }
                    }
                }
                eprintln!("TDLib td_receive thread stopped");
            })
            .map_err(|error| {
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

fn handle_response(
    client_id: i32,
    response: Value,
    clients: &mut HashMap<i32, RuntimeClient>,
) -> bool {
    let Some(client) = clients.get_mut(&client_id) else {
        return false;
    };
    let mut suppress_legacy_parameters_error = false;
    if response.get("@extra").and_then(Value::as_str) == Some("adwagram-set-tdlib-parameters") {
        match response.get("@type").and_then(Value::as_str) {
            Some("ok") => {
                eprintln!("TDLib ha accettato setTdlibParameters per client {client_id}");
            }
            Some("error") => {
                let code = response.get("code").and_then(Value::as_i64);
                let message = response
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("errore senza messaggio");
                eprintln!(
                    "setTdlibParameters rifiutato per client {client_id} (codice {code:?}): {message}"
                );
                if message == "Parameters aren't specified" && !client.legacy_parameters_tried {
                    client.legacy_parameters_tried = true;
                    eprintln!(
                        "TDLib richiede il formato legacy annidato; riprovo setTdlibParameters per client {client_id}"
                    );
                    let request = client.parameters.request(true);
                    if let Err(error) = send_to_tdlib(client_id, request) {
                        eprintln!("Impossibile ritentare setTdlibParameters: {error}");
                    } else {
                        suppress_legacy_parameters_error = true;
                    }
                }
            }
            _ => {}
        }
    }

    let (update, auth_state) = normalize_authorization_state(response);
    if auth_state.as_deref() == Some("authorizationStateWaitTdlibParameters")
        && !client.parameters_sent
    {
        if let Err(error) = send_to_tdlib(client_id, client.parameters.request(false)) {
            eprintln!("Impossibile inviare setTdlibParameters: {error}");
        } else {
            client.parameters_sent = true;
        }
    } else if auth_state.as_deref() == Some("authorizationStateWaitEncryptionKey") {
        if let Err(error) = send_to_tdlib(
            client_id,
            json!({
                "@type": "checkDatabaseEncryptionKey",
                "encryption_key": ""
            }),
        ) {
            eprintln!("Impossibile verificare la chiave del database: {error}");
        }
    }

    if auth_state
        .as_deref()
        .is_some_and(tdlib_parameters_are_ready)
    {
        client.initialized = true;
        while let Some(request) = client.pending_requests.pop_front() {
            if let Err(error) = send_to_tdlib(client_id, request) {
                eprintln!("Impossibile inviare richiesta TDLib: {error}");
            }
        }
    }

    let authorization_closed = auth_state.as_deref() == Some("authorizationStateClosed");
    let update_failed =
        !suppress_legacy_parameters_error && client.updates.send_blocking(update).is_err();
    update_failed || authorization_closed
}

fn request_type(request: &Value) -> Option<&str> {
    request.get("@type").and_then(Value::as_str)
}

fn normalize_authorization_state(response: Value) -> (Value, Option<String>) {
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

fn configure_tdlib_logging() {
    let request = match CString::new(r#"{"@type":"setLogVerbosityLevel","new_verbosity_level":0}"#)
    {
        Ok(request) => request,
        Err(error) => {
            eprintln!("Richiesta di configurazione log TDLib non valida: {error}");
            return;
        }
    };
    let response = unsafe { ffi::td_execute(request.as_ptr()) };
    if response.is_null() {
        eprintln!("TDLib non ha restituito l'esito della configurazione dei log");
        return;
    }
    let response = unsafe { CStr::from_ptr(response) }.to_string_lossy();
    if let Ok(result) = serde_json::from_str::<Value>(&response) {
        if result.get("@type").and_then(Value::as_str) == Some("error") {
            eprintln!("Impossibile ridurre la verbosità dei log TDLib: {result}");
        }
    }
}

fn tdlib_parameters_are_ready(state: &str) -> bool {
    !matches!(
        state,
        "authorizationStateWaitTdlibParameters"
            | "authorizationStateWaitEncryptionKey"
            | "authorizationStateClosed"
    )
}

fn send_to_tdlib(client_id: i32, request: Value) -> Result<(), Box<dyn Error + Send + Sync>> {
    if request_type(&request) == Some("setTdlibParameters") {
        eprintln!("Invio setTdlibParameters a TDLib per client {client_id}");
    }
    let serialized = serde_json::to_string(&request)?;
    let request = CString::new(serialized)?;
    unsafe {
        ffi::td_send(client_id, request.as_ptr());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        handle_response, normalize_authorization_state, tdlib_parameters_are_ready, RuntimeClient,
        TdlibParameters,
    };
    use async_channel::unbounded;
    use serde_json::json;
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;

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
