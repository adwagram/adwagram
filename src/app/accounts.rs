use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use libadwaita::glib;
use libadwaita::prelude::*;
use serde_json::{json, Value};

use crate::app::chats::request_account_chat_list;
use crate::app::state::{AccountSession, ApplicationState};
use crate::app::updates::process_update;
use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageStore;
use crate::telegram::models::ChatStore;
use crate::ui::login_wizard::LoginWizard;
use crate::ui::window::AccountMenuItem;

pub(crate) fn sync_account_menu(state: &Rc<ApplicationState>) {
    let active_id = state.active_account_id.borrow().clone();
    let items: Vec<AccountMenuItem> = {
        let manager = state.manager.borrow();
        let sessions = state.sessions.borrow();
        manager
            .profiles()
            .iter()
            .map(|profile| {
                let is_logging_out = sessions
                    .get(&profile.id)
                    .is_some_and(|session| session.logout_requested);
                let label = if is_logging_out {
                    format!("{} ({})", profile.id, gettext("Disconnecting…"))
                } else {
                    profile.id.clone()
                };
                AccountMenuItem {
                    id: profile.id.clone(),
                    label,
                    is_active: profile.id == active_id,
                }
            })
            .collect()
    };
    state.main_view.set_accounts(&items);
}

pub(crate) fn start_account(state: &Rc<ApplicationState>, account_id: String, show_wizard: bool) {
    if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
        if show_wizard {
            session.wizard_requested = true;
            *state.wizard_account_id.borrow_mut() = Some(account_id);
        }
        return;
    }

    let client_and_updates = (|| {
        let runtime = state
            .runtime
            .as_ref()
            .ok_or_else(|| "il runtime TDLib non è disponibile".to_owned())?;
        let (database_directory, files_directory) = state
            .manager
            .borrow()
            .directories(&account_id)
            .map_err(|error| error.to_string())?;
        runtime
            .create_client(database_directory, files_directory)
            .map_err(|error| error.to_string())
    })();

    let (client, updates, startup_error) = match client_and_updates {
        Ok((client, updates)) => (Some(Rc::new(client)), Some(updates), None),
        Err(error) => (None, None, Some(error)),
    };
    let weak_state = Rc::downgrade(state);
    let wizard_account_id = account_id.clone();
    let on_cancel: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(state) = weak_state.upgrade() {
            cancel_login_wizard(&state, &wizard_account_id);
        }
    });
    let wizard = Rc::new(LoginWizard::new(client.clone(), on_cancel));
    if let Some(error) = startup_error.as_deref() {
        wizard.show_error(&gettext_format(
            "Could not initialize TDLib: {error}",
            &[("error", error)],
        ));
    }

    state.sessions.borrow_mut().insert(
        account_id.clone(),
        AccountSession {
            client,
            wizard,
            ready: false,
            wizard_requested: show_wizard,
            chat_store: ChatStore::default(),
            open_chat_id: None,
            message_store: MessageStore::default(),
            pending_reply_sends: HashMap::new(),
            next_reply_send_id: 0,
            pending_photo_paths_by_extra: HashMap::new(),
            photo_paths_by_message_id: HashMap::new(),
            next_attachment_send_id: 0,
            downloaded_photo_paths: HashMap::new(),
            requested_photo_file_ids: HashSet::new(),
            requested_reply_message_ids: HashSet::new(),
            user_names: HashMap::new(),
            requested_user_ids: HashSet::new(),
            requested_chat_ids: HashSet::new(),
            search_query: String::new(),
            search_generation: 0,
            local_search_ids: Vec::new(),
            server_search_ids: Vec::new(),
            local_search_sent: false,
            server_search_sent: false,
            history_generation: 0,
            history_request_id: None,
            next_history_request_id: 0,
            history_request_is_older: false,
            oldest_message_id: None,
            has_more_history: true,
            initial_history_retry_attempted: false,
            connection_state: None,
            connection_was_waiting: false,
            logout_requested: false,
            logout_completion: None,
        },
    );
    if show_wizard {
        *state.wizard_account_id.borrow_mut() = Some(account_id.clone());
    }

    if let Some(updates) = updates {
        let weak_state = Rc::downgrade(state);
        glib::MainContext::default().spawn_local(async move {
            eprintln!("TDLib GTK update consumer started ({account_id})");
            while let Ok(update) = updates.recv().await {
                let Some(state) = weak_state.upgrade() else {
                    break;
                };
                process_update(&state, &account_id, update);
            }
            eprintln!("TDLib GTK update consumer stopped ({account_id})");
        });
    }
}

pub(crate) fn process_connection_state(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(connection_state) = update
        .pointer("/state/@type")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    let (previous_state, connection_restored) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let previous_state = session.connection_state.replace(connection_state.clone());
        if connection_state == "connectionStateWaitingForNetwork" {
            session.connection_was_waiting = true;
        }
        let connection_restored =
            connection_state == "connectionStateReady" && session.connection_was_waiting;
        if connection_restored {
            session.connection_was_waiting = false;
        }
        (
            (previous_state != Some(connection_state.clone())).then_some(previous_state),
            connection_restored,
        )
    };
    let Some(previous_state) = previous_state else {
        return;
    };
    eprintln!(
        "TDLib connection state ({account_id}): {} -> {connection_state}",
        previous_state.as_deref().unwrap_or("unknown")
    );
    if state.active_account_id.borrow().as_str() != account_id
        && state.wizard_account_id.borrow().as_deref() != Some(account_id)
    {
        return;
    }
    match connection_state.as_str() {
        "connectionStateWaitingForNetwork" => show_account_notice(
            state,
            account_id,
            &gettext("Waiting for a network connection"),
        ),
        "connectionStateReady" if connection_restored => {
            show_account_notice(
                state,
                account_id,
                &gettext("Connection to Telegram restored"),
            );
        }
        _ => {}
    }
}

pub(crate) fn show_account_notice(state: &Rc<ApplicationState>, account_id: &str, message: &str) {
    if state.wizard_account_id.borrow().as_deref() == Some(account_id) {
        if let Some(session) = state.sessions.borrow().get(account_id) {
            session.wizard.show_error(message);
        }
    } else {
        state.main_view.show_toast(message);
    }
}

pub(crate) fn cancel_logout(state: &Rc<ApplicationState>, account_id: &str) {
    let completion = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.logout_requested = false;
        session.logout_completion.take()
    };
    if let Some(completion) = completion {
        completion();
    }
    sync_account_menu(state);
}

pub(crate) fn account_user(update: &Value) -> Option<&Value> {
    (update.get("@type").and_then(Value::as_str) == Some("user")).then_some(update)
}

pub(crate) fn account_username(user: &Value) -> Option<String> {
    user.pointer("/usernames/active_usernames")
        .and_then(Value::as_array)
        .and_then(|usernames| usernames.first())
        .and_then(Value::as_str)
        .filter(|username| !username.trim().is_empty())
        .or_else(|| {
            user.pointer("/usernames/editable_username")
                .and_then(Value::as_str)
                .filter(|username| !username.trim().is_empty())
        })
        .or_else(|| {
            user.get("username")
                .and_then(Value::as_str)
                .filter(|username| !username.trim().is_empty())
        })
        .map(str::to_owned)
}

pub(crate) fn add_account(state: &Rc<ApplicationState>) {
    let profile = match state.manager.borrow_mut().create_account() {
        Ok(profile) => profile,
        Err(error) => {
            eprintln!("Impossibile creare un account: {error}");
            return;
        }
    };
    start_account(state, profile.id.clone(), true);
    if let Some(session) = state.sessions.borrow().get(&profile.id) {
        state.window.set_content(Some(&session.wizard.widget));
    }
    sync_account_menu(state);
}

pub(crate) fn activate_account(state: &Rc<ApplicationState>, account_id: &str) {
    let is_logging_out = state
        .sessions
        .borrow()
        .get(account_id)
        .is_some_and(|session| session.logout_requested);
    if is_logging_out {
        let current_account_id = state.active_account_id.borrow().clone();
        if let Err(error) = state.manager.borrow_mut().set_active(&current_account_id) {
            eprintln!("Could not restore the active account selection: {error}");
        }
        state
            .main_view
            .show_toast(&gettext("This account is currently disconnecting."));
        sync_account_menu(state);
        return;
    }
    if let Err(error) = state.manager.borrow_mut().set_active(account_id) {
        eprintln!("Could not activate account: {error}");
        return;
    }
    start_account(state, account_id.to_owned(), false);
    let (is_ready, client) = state
        .sessions
        .borrow()
        .get(account_id)
        .map(|session| (session.ready, session.client.clone()))
        .unwrap_or((false, None));
    if !is_ready {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.wizard_requested = true;
            *state.wizard_account_id.borrow_mut() = Some(account_id.to_owned());
        }
    } else if let Some(client) = client {
        request_account_chat_list(&client);
    }
    show_account(state, account_id);
    sync_account_menu(state);
}

pub(crate) fn disconnect_account(
    state: &Rc<ApplicationState>,
    account_id: &str,
    on_complete: Rc<dyn Fn()>,
) -> bool {
    let client = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return false;
        };
        if session.logout_requested {
            return false;
        }
        session.client.clone()
    };
    let Some(client) = client else {
        state
            .main_view
            .show_toast(&gettext("This account cannot be disconnected right now."));
        return false;
    };
    let extra = format!("adwagram-logout:{account_id}");
    if let Err(error) = client.send(json!({
        "@type": "logOut",
        "@extra": extra
    })) {
        eprintln!("Impossibile disconnettere l'account Telegram: {error}");
        state
            .main_view
            .show_toast(&gettext("Could not start account disconnection."));
        return false;
    }

    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        session.logout_requested = true;
        session.logout_completion = Some(on_complete);
    } else {
        return false;
    }
    sync_account_menu(state);
    show_account_notice(state, account_id, &gettext("Disconnecting from Telegram…"));
    true
}

pub(crate) fn complete_logout(state: &Rc<ApplicationState>, account_id: &str) {
    let was_active = state.active_account_id.borrow().as_str() == account_id;
    match state.manager.borrow_mut().remove_account(account_id) {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("TDLib closed an account that was not in the account store");
        }
        Err(error) => {
            eprintln!("Could not remove the logged-out account profile: {error}");
            let completion = state
                .sessions
                .borrow_mut()
                .remove(account_id)
                .and_then(|mut session| session.logout_completion.take());
            if let Some(completion) = completion {
                completion();
            }
            state.main_view.show_toast(&gettext_format(
                "The account was logged out, but its profile could not be removed: {error}",
                &[("error", &error.to_string())],
            ));
            if was_active {
                start_account(state, account_id.to_owned(), true);
                show_account(state, account_id);
            }
            sync_account_menu(state);
            return;
        }
    }

    let completion = state
        .sessions
        .borrow_mut()
        .remove(account_id)
        .and_then(|mut session| session.logout_completion.take());
    if !was_active {
        if let Some(completion) = completion {
            completion();
        }
        sync_account_menu(state);
        return;
    }

    let ready_account_ids: HashSet<_> = state
        .sessions
        .borrow()
        .iter()
        .filter(|(_, session)| session.ready && !session.logout_requested)
        .map(|(id, _)| id.clone())
        .collect();
    let next_account = {
        let mut manager = state.manager.borrow_mut();
        let profiles = manager.profiles().to_vec();
        let next_profile = profiles
            .iter()
            .find(|profile| ready_account_ids.contains(&profile.id))
            .or_else(|| profiles.first())
            .cloned();
        match next_profile {
            Some(profile) => {
                if let Err(error) = manager.set_active(&profile.id) {
                    eprintln!("Could not activate the remaining account: {error}");
                    None
                } else {
                    let is_ready = ready_account_ids.contains(&profile.id);
                    Some((profile.id, is_ready))
                }
            }
            None => match manager.create_account() {
                Ok(profile) => Some((profile.id, false)),
                Err(error) => {
                    eprintln!("Impossibile creare un nuovo account: {error}");
                    None
                }
            },
        }
    };
    if let Some((next_account_id, is_ready)) = next_account {
        start_account(state, next_account_id.clone(), !is_ready);
        show_account(state, &next_account_id);
        if is_ready {
            if let Some(client) = state
                .sessions
                .borrow()
                .get(&next_account_id)
                .and_then(|session| session.client.clone())
            {
                request_account_chat_list(&client);
            }
        }
    }
    if let Some(completion) = completion {
        completion();
    }
    sync_account_menu(state);
}

pub(crate) fn cancel_login_wizard(state: &Rc<ApplicationState>, account_id: &str) {
    if state.wizard_account_id.borrow().as_deref() != Some(account_id) {
        return;
    }
    *state.wizard_account_id.borrow_mut() = None;
    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        session.wizard_requested = false;
    }
    let active_account_id = state.active_account_id.borrow().clone();
    show_account(state, &active_account_id);
    sync_account_menu(state);
}

pub(crate) fn show_account(state: &Rc<ApplicationState>, account_id: &str) {
    let account_changed = state.active_account_id.borrow().as_str() != account_id;
    if account_changed {
        state.main_view.clear_selection();
        *state.active_account_id.borrow_mut() = account_id.to_owned();
        state.main_view.clear_search();
    }
    let session = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };
        (
            session.ready,
            session.wizard_requested,
            session.wizard.widget.clone(),
            session.chat_store.ordered_chats(),
        )
    };
    if session.0 || !session.1 {
        state.main_view.set_chats(&session.3);
        state.window.set_content(Some(&state.main_view.widget));
    } else {
        state.window.set_content(Some(&session.2));
    }
    sync_account_menu(state);
}