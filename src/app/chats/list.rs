use std::rc::Rc;

use gtk4::prelude::*;
use serde_json::{json, Value};

use crate::app::accounts::show_account;
use crate::app::history::request_chat_history;
use crate::app::notifications::withdraw_chat_notification;
use crate::app::state::ApplicationState;
use crate::telegram::client::Client;

pub(crate) fn open_chat_for_account(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
) -> bool {
    state.window.present();
    if state.active_account_id.borrow().as_str() != account_id {
        show_account(state, account_id);
    }
    withdraw_chat_notification(state.app.upcast_ref(), account_id, chat_id);

    let selected = state.main_view.select_chat(chat_id);
    if !selected {
        return false;
    }

    let title = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.chat_store.get(chat_id))
        .map(|chat| chat.title.clone())
        .unwrap_or_default();
    handle_chat_selection(state, Some((chat_id, title)));
    true
}

pub(crate) fn handle_chat_selection(
    state: &Rc<ApplicationState>,
    selection: Option<(i64, String)>,
) {
    let account_id = state.active_account_id.borrow().clone();
    let (client, previous_chat_id) = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(&account_id) else {
            return;
        };
        (session.client.clone(), session.open_chat_id)
    };
    let selected_chat_id = selection.as_ref().map(|(chat_id, _)| *chat_id);
    if let Some(chat_id) = selected_chat_id {
        withdraw_chat_notification(state.app.upcast_ref(), &account_id, chat_id);
    }
    if selected_chat_id == previous_chat_id {
        return;
    }

    if let (Some(client), Some(chat_id)) = (client.as_ref(), previous_chat_id) {
        if let Err(error) = client.send(json!({"@type": "closeChat", "chat_id": chat_id})) {
            eprintln!("Impossibile chiudere la conversazione precedente: {error}");
        }
    }

    let history_generation = if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id)
    {
        session.open_chat_id = selected_chat_id;
        session.message_store.clear();
        session.history_generation = session.history_generation.wrapping_add(1);
        session.history_request_id = None;
        session.history_request_is_older = false;
        session.oldest_message_id = None;
        session.has_more_history = true;
        session.initial_history_retry_attempted = false;
        session.history_generation
    } else {
        return;
    };

    let Some((chat_id, _)) = selection else {
        state.main_view.set_chat_loading(false);
        return;
    };
    state.main_view.set_chat_loading(true);
    let Some(client) = client else {
        return;
    };

    if let Err(error) = client.send(json!({
        "@type": "openChat",
        "@extra": format!("adwagram-open-chat:{chat_id}:{history_generation}"),
        "chat_id": chat_id
    })) {
        eprintln!("Impossibile aprire la conversazione: {error}");
    }
}

pub(crate) fn process_open_chat_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    extra: &str,
) {
    let Some((chat_id, generation)) = extra.strip_prefix("adwagram-open-chat:").and_then(|value| {
        let mut parts = value.split(':');
        let chat_id = parts.next()?.parse::<i64>().ok()?;
        let generation = parts.next()?.parse::<u64>().ok()?;
        Some((chat_id, generation))
    }) else {
        eprintln!("TDLib openChat response had no valid correlation data ({account_id})");
        return;
    };
    let is_current_chat = state
        .sessions
        .borrow()
        .get(account_id)
        .is_some_and(|session| {
            session.open_chat_id == Some(chat_id) && session.history_generation == generation
        });
    if is_current_chat {
        eprintln!("TDLib openChat accepted ({account_id}); requesting initial history");
        request_chat_history(state, account_id, chat_id, false);
    }
}

pub(crate) fn request_account_chat_list(client: &Client) {
    eprintln!("TDLib requesting chatListMain snapshot");
    if let Err(error) = client.send(json!({
        "@type": "getChats",
        "@extra": "adwagram-initial-chat-list",
        "chat_list": {"@type": "chatListMain"},
        "limit": 25
    })) {
        eprintln!("Impossibile leggere la lista iniziale delle chat: {error}");
    }
    if let Err(error) = client.send(json!({
        "@type": "loadChats",
        "@extra": "adwagram-load-chats",
        "chat_list": {"@type": "chatListMain"},
        "limit": 25
    })) {
        eprintln!("Impossibile caricare le chat di Telegram: {error}");
    }
}

fn find_main_chat_order(positions: Option<&Value>) -> Option<&Value> {
    positions?
        .as_array()?
        .iter()
        .find(|position| {
            position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
        })?
        .get("order")
}

pub(crate) fn main_order_value(update: &Value) -> Option<&Value> {
    match update.get("@type").and_then(Value::as_str) {
        Some("updateNewChat") | Some("chat") => {
            find_main_chat_order(update.get("chat").unwrap_or(update).get("positions"))
        }
        Some("updateChatPosition") => {
            let position = update.get("position")?;
            (position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain"))
                .then(|| position.get("order"))
                .flatten()
        }
        Some("updateChatLastMessage") => find_main_chat_order(update.get("positions")),
        _ => None,
    }
}