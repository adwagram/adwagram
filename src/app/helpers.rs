use std::path::Path;
use std::rc::Rc;

use serde_json::Value;

use crate::app::chats::refresh_search_results;
use crate::app::media::{request_photo_downloads, request_video_downloads};
use crate::app::state::ApplicationState;
use crate::telegram::models::ChatItem;

pub(crate) fn existing_local_path(path: Option<&str>) -> Option<String> {
    path.map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).exists())
        .map(str::to_owned)
}

pub(crate) fn existing_local_file(path: Option<&str>) -> Option<String> {
    path.map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).is_file())
        .map(str::to_owned)
}

pub(crate) fn find_existing_local_file_by_pointers(
    value: &Value,
    pointers: &[&str],
) -> Option<String> {
    pointers
        .iter()
        .find_map(|ptr| existing_local_file(value.pointer(ptr).and_then(Value::as_str)))
}

pub(crate) fn extract_photo_file_id_by_pointers(value: &Value, pointers: &[&str]) -> Option<i64> {
    pointers
        .iter()
        .find_map(|ptr| value.pointer(ptr).and_then(Value::as_i64))
}

pub(crate) fn extract_message_sender_user_id(raw_message: &Value) -> Option<i64> {
    raw_message
        .pointer("/sender_id/@type")
        .and_then(Value::as_str)
        .filter(|kind| *kind == "messageSenderUser")
        .and_then(|_| raw_message.pointer("/sender_id/user_id"))
        .and_then(Value::as_i64)
}

pub(crate) fn format_user_display_name(user: &Value) -> Option<String> {
    let full_name = [
        user.get("first_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        user.get("last_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");

    if !full_name.is_empty() {
        return Some(full_name);
    }

    [
        user.pointer("/usernames/active_usernames/0")
            .and_then(Value::as_str),
        user.pointer("/usernames/editable_username")
            .and_then(Value::as_str),
        user.get("username").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|username| !username.is_empty())
    .map(|username| format!("@{}", username.trim_start_matches('@')))
}

pub(crate) fn is_active_account(state: &ApplicationState, account_id: &str) -> bool {
    state.active_account_id.borrow().as_str() == account_id
}

pub(crate) fn refresh_chats_and_search(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chats: &[ChatItem],
) {
    if is_active_account(state, account_id) {
        state.main_view.set_chats(chats);
        refresh_search_results(state, account_id);
    }
}

pub(crate) fn refresh_open_chat_view(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
    messages: &[crate::telegram::messages::MessageItem],
) {
    if is_active_account(state, account_id) {
        state.main_view.set_messages(chat_id, messages);
        request_photo_downloads(state, account_id, messages);
        request_video_downloads(state, account_id, messages);
    }
}