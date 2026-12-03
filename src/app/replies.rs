use std::rc::Rc;

use serde_json::{json, Value};

use crate::app::chats::request_sender_users;
use crate::app::media::{request_photo_downloads, request_video_downloads};
use crate::app::messaging::prepare_message;
use crate::app::state::ApplicationState;
use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

fn reply_preview_text(message: &MessageItem) -> String {
    let trimmed = message.text.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    if message.photo.is_some() {
        return gettext("Photo");
    }
    if message.video.is_some() {
        return gettext("Video");
    }
    String::new()
}

pub(crate) fn request_missing_reply_messages(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let (client, targets) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(client) = session.client.clone() else {
            return;
        };
        let targets = messages
            .iter()
            .filter(|message| {
                message
                    .reply_to_text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
            })
            .filter_map(|message| {
                let message_id = message.reply_to_message_id.filter(|&id| id > 0)?;
                let chat_id = message.reply_to_chat_id.unwrap_or(message.chat_id);
                session
                    .requested_reply_message_ids
                    .insert((chat_id, message_id))
                    .then_some((chat_id, message_id))
            })
            .collect::<Vec<_>>();
        (client, targets)
    };

    for (chat_id, message_id) in targets {
        let extra = format!("adwagram-reply:{chat_id}:{message_id}");
        if let Err(error) = client.send(json!({
            "@type": "getMessage",
            "@extra": extra,
            "chat_id": chat_id,
            "message_id": message_id
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session
                    .requested_reply_message_ids
                    .remove(&(chat_id, message_id));
            }
            eprintln!("Could not request a replied-to message ({account_id}): {error}");
        }
    }
}

pub(crate) fn parse_reply_target_request(extra: &str) -> Option<(i64, i64)> {
    let mut parts = extra.strip_prefix("adwagram-reply:")?.split(':');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

pub(crate) fn process_reply_message_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(target) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(parse_reply_target_request)
    else {
        return;
    };
    let Some(raw_message_id) = update.get("id").and_then(Value::as_i64) else {
        return;
    };
    let Some(raw_chat_id) = update.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    if target != (raw_chat_id, raw_message_id) {
        eprintln!("TDLib reply target response did not match its request ({account_id})");
        return;
    }

    let (updated_messages, requested_users) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.requested_reply_message_ids.remove(&target);
        let Some((target_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        let preview_text = reply_preview_text(&target_message);
        let updated_messages = session.message_store.update_reply_references(
            target.0,
            target.1,
            &target_message.sender_name,
            &preview_text,
        );
        (updated_messages, requested_users)
    };
    request_sender_users(state, account_id, requested_users);
    if state.active_account_id.borrow().as_str() == account_id {
        for message in &updated_messages {
            state.main_view.update_message(message);
        }
    }
    eprintln!(
        "TDLib reply target resolved ({account_id}): updated {} message references",
        updated_messages.len()
    );
}

pub(crate) fn process_reply_send_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(extra) = update.get("@extra").and_then(Value::as_str) else {
        return;
    };
    let (Some(chat_id), Some(message_id)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let (messages, requested_users, is_open_chat) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(preview) = session.pending_reply_sends.remove(extra) else {
            return;
        };
        if let Some(path) = session.pending_photo_paths_by_extra.remove(extra) {
            session.photo_paths_by_message_id.insert(message_id, path);
        }
        let Some((mut sent_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        sent_message.reply_to_message_id = Some(preview.target_message_id);
        sent_message.reply_to_chat_id = Some(preview.target_chat_id);
        sent_message.reply_to_sender = preview.sender_name.or(sent_message.reply_to_sender);
        sent_message.reply_to_text = preview
            .text
            .filter(|t| !t.trim().is_empty())
            .or(sent_message.reply_to_text);
        session
            .requested_reply_message_ids
            .remove(&(preview.target_chat_id, preview.target_message_id));
        session.message_store.upsert(sent_message);
        (
            session.message_store.ordered(),
            requested_users,
            session.open_chat_id == Some(chat_id),
        )
    };
    request_sender_users(state, account_id, requested_users);
    request_missing_reply_messages(state, account_id, &messages);
    if is_open_chat && state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
    eprintln!(
        "TDLib sent reply response applied ({account_id}): chat={chat_id}, message={message_id}"
    );
}