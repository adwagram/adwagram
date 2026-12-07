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