use std::path::Path;

use serde_json::Value;

use crate::i18n::gettext;

use super::super::message::message_preview;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatItem {
    pub id: i64,
    pub title: String,
    pub user_id: Option<i64>,
    pub first_name: String,
    pub last_name: String,
    pub username: String,
    pub avatar_path: Option<String>,
    pub last_message_preview: String,
    pub last_message_id: Option<i64>,
    pub unread_count: i32,
    pub last_read_inbox_message_id: i64,
    pub last_read_outbox_message_id: i64,
    pub order: i64,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_group: bool,
}

impl ChatItem {
    pub(super) fn from_tdlib_chat(chat: &Value) -> Option<Self> {
        let id = chat.get("id").and_then(Value::as_i64)?;
        let (order, is_pinned) = main_position(chat.get("positions"))
            .map(|position| {
                (
                    position
                        .get("order")
                        .and_then(integer_value)
                        .unwrap_or_default(),
                    position
                        .get("is_pinned")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                )
            })
            .unwrap_or_default();

        Some(Self {
            id,
            title: nonempty_string(chat.get("title"), gettext("Untitled chat")),
            user_id: private_user_id(chat),
            first_name: String::new(),
            last_name: String::new(),
            username: String::new(),
            avatar_path: chat_avatar_path(chat),
            last_message_preview: message_preview(chat.get("last_message")),
            last_message_id: chat
                .get("last_message")
                .and_then(|message| message.get("id"))
                .and_then(Value::as_i64),
            unread_count: count_value(chat.get("unread_count")),
            last_read_inbox_message_id: chat
                .get("last_read_inbox_message_id")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
            last_read_outbox_message_id: chat
                .get("last_read_outbox_message_id")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
            order,
            is_pinned,
            is_muted: chat
                .pointer("/notification_settings/mute_for")
                .and_then(Value::as_i64)
                .is_some_and(|mute_for| mute_for > 0),
            is_group: matches!(
                chat.pointer("/type/@type").and_then(Value::as_str),
                Some("chatTypeBasicGroup" | "chatTypeSupergroup")
            ) && !chat
                .pointer("/type/is_channel")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub(super) fn empty(id: i64) -> Self {
        Self {
            id,
            title: gettext("Untitled chat"),
            user_id: None,
            first_name: String::new(),
            last_name: String::new(),
            username: String::new(),
            avatar_path: None,
            last_message_preview: gettext("No messages yet"),
            last_message_id: None,
            unread_count: 0,
            last_read_inbox_message_id: 0,
            last_read_outbox_message_id: 0,
            order: 0,
            is_pinned: false,
            is_muted: false,
            is_group: false,
        }
    }

    pub fn matches_search(&self, query: &str) -> bool {
        let query = query.trim().trim_start_matches('@').to_lowercase();
        if query.is_empty() {
            return true;
        }
        [
            self.title.to_lowercase(),
            self.first_name.to_lowercase(),
            self.last_name.to_lowercase(),
            format!("{} {}", self.first_name, self.last_name)
                .trim()
                .to_lowercase(),
            self.username.trim_start_matches('@').to_lowercase(),
        ]
        .iter()
        .any(|value| value.contains(&query))
    }

    pub fn username_matches_search(&self, query: &str) -> bool {
        let query = query.trim().trim_start_matches('@').to_lowercase();
        !query.is_empty()
            && self
                .username
                .trim_start_matches('@')
                .to_lowercase()
                .contains(&query)
    }
}

pub(super) fn chat_avatar_path(chat: &Value) -> Option<String> {
    ["/photo/small/local/path", "/photo/big/local/path"]
        .into_iter()
        .find_map(|pointer| {
            chat.pointer(pointer)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty() && Path::new(path).is_file())
                .map(str::to_owned)
        })
}

pub(super) fn private_user_id(chat: &Value) -> Option<i64> {
    (chat.pointer("/type/@type").and_then(Value::as_str) == Some("chatTypePrivate"))
        .then(|| chat.pointer("/type/user_id").and_then(Value::as_i64))
        .flatten()
}

pub(super) fn main_position(positions: Option<&Value>) -> Option<&Value> {
    positions?.as_array()?.iter().find(|position| {
        position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
    })
}

pub(super) fn apply_position(chat: &mut ChatItem, position: &Value) {
    chat.order = position
        .get("order")
        .and_then(integer_value)
        .unwrap_or_default();
    chat.is_pinned = position
        .get("is_pinned")
        .and_then(Value::as_bool)
        .unwrap_or(false);
}

pub(super) fn integer_value(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

pub(super) fn count_value(value: Option<&Value>) -> i32 {
    value
        .and_then(Value::as_i64)
        .unwrap_or_default()
        .clamp(0, i64::from(i32::MAX)) as i32
}

pub(super) fn nonempty_string(value: Option<&Value>, fallback: String) -> String {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or(fallback)
}