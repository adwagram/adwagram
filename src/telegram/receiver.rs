use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::ffi::{CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use serde_json::{json, Value};

use super::auth_flow::{normalize_authorization_state, tdlib_parameters_are_ready};
use super::client::{RuntimeClient, RuntimeCommand};
use super::ffi;

pub(crate) fn run_receive_loop(
    requests_rx: Receiver<RuntimeCommand>,
    initial_clients: HashMap<i32, RuntimeClient>,
) {
    eprintln!("TDLib td_receive thread started");
    let mut clients = initial_clients;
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
                        eprintln!("Impossibile leggere lo stato iniziale di TDLib: {error}");
                    }
                }
                RuntimeCommand::Send { client_id, request } => {
                    if let Some(client) = clients.get_mut(&client_id) {
                        if client.initialized || request_type(&request) == Some("close") {
                            if let Err(error) = send_to_tdlib(client_id, request) {
                                eprintln!("Impossibile inviare richiesta TDLib: {error}");
                            }
                        } else {
                            client.pending_requests.push_back(request);
                        }
                    }
                }
                RuntimeCommand::Shutdown => {
                    shutdown_deadline = Some(Instant::now() + Duration::from_secs(3));
                    for client_id in clients.keys().copied() {
                        if let Err(error) = send_to_tdlib(client_id, json!({"@type": "close"})) {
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
}

pub(crate) fn spawn_receive_thread(
    requests_rx: Receiver<RuntimeCommand>,
) -> Result<thread::JoinHandle<()>, std::io::Error> {
    thread::Builder::new()
        .name("tdlib-receive".into())
        .spawn(move || run_receive_loop(requests_rx, HashMap::new()))
}

pub(crate) fn handle_response(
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

pub(crate) fn configure_tdlib_logging() {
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

fn request_type(request: &Value) -> Option<&str> {
    request.get("@type").and_then(Value::as_str)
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
