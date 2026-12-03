use std::collections::HashSet;
use std::rc::Rc;

use serde_json::{json, Value};

use crate::app::chats::request_account_chat_list;
use crate::app::state::ApplicationState;
use crate::i18n::{gettext, gettext_format};

use super::profile::{show_account_notice, sync_account_menu};
use super::session::{show_account, start_account};

pub(crate) fn process_connection_state(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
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