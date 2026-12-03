use std::rc::Rc;

use serde_json::Value;

use crate::app::history::process_history_response;
use crate::app::media::{process_photo_file, process_photo_send_response, process_video_file};
use crate::app::replies::{process_reply_message_response, process_reply_send_response};
use crate::app::state::ApplicationState;

use super::handlers::{
    process_deleted_messages, process_message_content_update, process_new_message,
    process_user_response,
};
use super::send::{process_message_send_failed, process_message_send_succeeded};

pub(crate) use super::notifications::message_notification_id;
#[cfg(test)]
pub(crate) use super::notifications::notification_excerpt;

pub(crate) fn chat_id_from_update(update: &Value) -> Option<i64> {
    match update.get("@type").and_then(Value::as_str) {
        Some("chat") => update.get("id").and_then(Value::as_i64),
        Some("updateNewChat") => update.pointer("/chat/id").and_then(Value::as_i64),
        Some(
            "updateChatPosition"
            | "updateChatLastMessage"
            | "updateChatTitle"
            | "updateChatNotificationSettings"
            | "updateChatPhoto"
            | "updateChatReadInbox"
            | "updateChatReadOutbox",
        ) => update.get("chat_id").and_then(Value::as_i64),
        _ => None,
    }
}

pub(crate) fn process_message_update(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    match update.get("@type").and_then(Value::as_str) {
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-reply:")) =>
        {
            process_reply_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-photo:")) =>
        {
            process_photo_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-reply:")) =>
        {
            process_reply_message_response(state, account_id, update);
        }
        Some("user") => process_user_response(state, account_id, update),
        Some("updateUser") => {
            if let Some(user) = update.get("user") {
                process_user_response(state, account_id, user);
            }
        }
        Some("messages") => process_history_response(state, account_id, update),
        Some("updateNewMessage") => process_new_message(state, account_id, update),
        Some("updateMessageSendSucceeded") => {
            process_message_send_succeeded(state, account_id, update)
        }
        Some("updateMessageSendFailed") => process_message_send_failed(state, account_id, update),
        Some("updateDeleteMessages") => process_deleted_messages(state, account_id, update),
        Some("updateMessageContent") => process_message_content_update(state, account_id, update),
        Some("updateFile") => {
            if let Some(file) = update.get("file") {
                process_photo_file(state, account_id, file);
                process_video_file(state, account_id, file);
            }
        }
        Some("file")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-photo-file:")) =>
        {
            process_photo_file(state, account_id, update);
            process_video_file(state, account_id, update);
        }
        _ => {}
    }
}

pub(crate) fn process_outbox_read_update(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(chat_id) = update.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let changed_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let last_read_message_id = session
            .chat_store
            .last_read_outbox_message_id(chat_id)
            .unwrap_or_default();
        session
            .message_store
            .mark_read_through(chat_id, last_read_message_id)
    };
    if state.active_account_id.borrow().as_str() == account_id {
        for message in &changed_messages {
            state.main_view.update_message(message);
        }
    }
}