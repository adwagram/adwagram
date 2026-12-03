use std::rc::Rc;

use libadwaita::glib;
use serde_json::{json, Value};

use crate::app::chats::request_sender_users;
use crate::app::media::{request_photo_downloads, request_video_downloads};
use crate::app::messaging::prepare_message;
use crate::app::replies::request_missing_reply_messages;
use crate::app::state::ApplicationState;
use crate::i18n::gettext;

const INITIAL_HISTORY_LIMIT: i64 = 20;
const OLDER_HISTORY_LIMIT: i64 = 35;
const INITIAL_HISTORY_RETRY_DELAY_MS: u64 = 100;

pub(crate) fn request_older_history(state: &Rc<ApplicationState>) {
    let account_id = state.active_account_id.borrow().clone();
    let chat_id = state
        .sessions
        .borrow()
        .get(&account_id)
        .and_then(|session| session.open_chat_id);
    if let Some(chat_id) = chat_id {
        request_chat_history(state, &account_id, chat_id, true);
    }
}

pub(crate) fn request_chat_history(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
    older_page: bool,
) {
    let request = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id)
            || session.history_request_id.is_some()
            || (older_page && !session.has_more_history)
        {
            return;
        }
        let from_message_id = if older_page {
            let Some(message_id) = session.oldest_message_id else {
                return;
            };
            message_id
        } else {
            0
        };
        session.next_history_request_id = session.next_history_request_id.wrapping_add(1);
        let request_id = session.next_history_request_id;
        session.history_request_id = Some(request_id);
        session.history_request_is_older = older_page;
        Some((
            session.client.clone(),
            session.history_generation,
            request_id,
            from_message_id,
            if older_page {
                OLDER_HISTORY_LIMIT
            } else {
                INITIAL_HISTORY_LIMIT
            },
        ))
    };
    let Some((Some(client), generation, request_id, from_message_id, limit)) = request else {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.history_request_id = None;
        }
        return;
    };
    let extra = format!("adwagram-history:{chat_id}:{generation}:{request_id}");
    eprintln!(
        "TDLib history request ({account_id}): request={request_id}, older_page={older_page}, limit={limit}, from_message_id={from_message_id}"
    );
    if let Err(error) = client.send(json!({
        "@type": "getChatHistory",
        "@extra": extra,
        "chat_id": chat_id,
        "from_message_id": from_message_id,
        "offset": 0,
        "limit": limit,
        "only_local": false
    })) {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            if session.history_request_id == Some(request_id) {
                session.history_request_id = None;
            }
        }
        eprintln!("Impossibile caricare la cronologia della chat: {error}");
    }
}

pub(crate) fn process_history_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some((chat_id, generation, request_id)) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(parse_history_request)
    else {
        eprintln!("TDLib chat history response missing correlation metadata ({account_id})");
        return;
    };
    let Some(raw_messages) = update.get("messages").and_then(Value::as_array) else {
        eprintln!("TDLib returned an invalid chat history payload ({account_id})");
        let request_cleared =
            process_history_error(state, account_id, (chat_id, generation, request_id), None);
        if request_cleared && state.active_account_id.borrow().as_str() == account_id {
            state
                .main_view
                .show_toast(&gettext("Could not load chat history"));
        }
        return;
    };
    let (message_ids, requested_users, messages, prepend, retry_initial) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id)
            || session.history_generation != generation
            || session.history_request_id != Some(request_id)
        {
            eprintln!("TDLib history response ignored ({account_id}): stale request={request_id}");
            return;
        }
        let prepend = session.history_request_is_older;
        let requested_limit = if prepend {
            OLDER_HISTORY_LIMIT as usize
        } else {
            INITIAL_HISTORY_LIMIT as usize
        };
        let retry_initial = should_retry_initial_history(
            prepend,
            raw_messages.len(),
            session.initial_history_retry_attempted,
        );
        if retry_initial {
            session.initial_history_retry_attempted = true;
        }
        session.history_request_id = None;
        let mut message_ids = Vec::new();
        let mut requested_users = Vec::new();
        for raw_message in raw_messages {
            let Some((message, message_requested_users)) = prepare_message(session, raw_message)
            else {
                continue;
            };
            message_ids.push(message.id);
            requested_users.extend(message_requested_users);
            session.message_store.upsert(message);
        }
        let ordered_messages = session.message_store.ordered();
        session.oldest_message_id = ordered_messages.first().map(|message| message.id);
        session.has_more_history = raw_messages.len() >= requested_limit;
        eprintln!(
            "TDLib history response applied ({account_id}): request={request_id}, received={}, loaded={}, older_page={prepend}, has_more={}",
            raw_messages.len(),
            ordered_messages.len(),
            session.has_more_history
        );
        (
            message_ids,
            requested_users,
            ordered_messages,
            prepend,
            retry_initial,
        )
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state
            .main_view
            .set_history_messages(chat_id, &messages, prepend);

        let weak_state = Rc::downgrade(state);
        let account_id_follow_up = account_id.to_owned();
        let messages_follow_up = messages.clone();
        glib::idle_add_local_once(move || {
            let Some(state) = weak_state.upgrade() else {
                return;
            };
            request_sender_users(&state, &account_id_follow_up, requested_users);
            request_missing_reply_messages(&state, &account_id_follow_up, &messages_follow_up);
            request_photo_downloads(&state, &account_id_follow_up, &messages_follow_up);
            request_video_downloads(&state, &account_id_follow_up, &messages_follow_up);
        });
    }
    mark_messages_viewed(state, account_id, chat_id, message_ids);
    if retry_initial {
        eprintln!(
            "TDLib initial history returned one message ({account_id}); retrying once after synchronization"
        );
        let weak_state = Rc::downgrade(state);
        let account_id = account_id.to_owned();
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(INITIAL_HISTORY_RETRY_DELAY_MS),
            move || {
                let Some(state) = weak_state.upgrade() else {
                    return;
                };
                let is_current_chat = state
                    .sessions
                    .borrow()
                    .get(&account_id)
                    .is_some_and(|session| {
                        session.open_chat_id == Some(chat_id)
                            && session.history_generation == generation
                            && session.initial_history_retry_attempted
                    });
                if is_current_chat {
                    request_chat_history(&state, &account_id, chat_id, false);
                }
            },
        );
    }
}

pub(crate) fn should_retry_initial_history(
    is_older_page: bool,
    received_count: usize,
    already_retried: bool,
) -> bool {
    !is_older_page && received_count == 1 && !already_retried
}

pub(crate) fn parse_history_request(extra: &str) -> Option<(i64, u64, u64)> {
    let mut parts = extra.strip_prefix("adwagram-history:")?.split(':');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

pub(crate) fn process_history_error(
    state: &Rc<ApplicationState>,
    account_id: &str,
    request: (i64, u64, u64),
    code: Option<i64>,
) -> bool {
    let (chat_id, generation, request_id) = request;
    let mut sessions = state.sessions.borrow_mut();
    let Some(session) = sessions.get_mut(account_id) else {
        return false;
    };
    if session.open_chat_id != Some(chat_id)
        || session.history_generation != generation
        || session.history_request_id != Some(request_id)
    {
        return false;
    }
    session.history_request_id = None;
    if code == Some(404) {
        session.has_more_history = false;
    }
    true
}

pub(crate) fn mark_messages_viewed(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
    message_ids: Vec<i64>,
) {
    if message_ids.is_empty() {
        return;
    }
    let client = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.client.clone());
    if let Some(client) = client {
        if let Err(error) = client.send(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            "source": null,
            "force_read": true
        })) {
            eprintln!("Impossibile segnare i messaggi come letti: {error}");
        }
    }
}