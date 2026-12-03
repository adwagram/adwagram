use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::i18n::gettext;

use super::message::{message_content_preview, message_preview};
use super::user::{apply_user_profile, normalized_username, string_value, UserProfile};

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
    fn from_tdlib_chat(chat: &Value) -> Option<Self> {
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

    fn empty(id: i64) -> Self {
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

#[derive(Default)]
pub struct ChatStore {
    chats: HashMap<i64, ChatItem>,
    users: HashMap<i64, UserProfile>,
    loaded_chat_ids: HashSet<i64>,
}

impl ChatStore {
    pub fn apply_initial_chat_snapshot(&mut self, chat: &Value, fallback_order: i64) -> bool {
        let mut chat = chat.clone();
        let mut positions = chat
            .get("positions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let main_position_index = positions.iter().position(|position| {
            position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
        });

        match main_position_index {
            Some(index)
                if positions[index]
                    .get("order")
                    .and_then(integer_value)
                    .unwrap_or_default()
                    == 0 =>
            {
                positions[index]["order"] = serde_json::json!(fallback_order);
            }
            None => positions.push(serde_json::json!({
                "list": {"@type": "chatListMain"},
                "order": fallback_order,
                "is_pinned": false
            })),
            _ => {}
        }
        chat["positions"] = Value::Array(positions);
        self.apply_update(&chat)
    }

    pub fn apply_update(&mut self, update: &Value) -> bool {
        match update.get("@type").and_then(Value::as_str) {
            Some("updateNewChat") | Some("chat") => {
                let chat_value = if update.get("@type").and_then(Value::as_str) == Some("chat") {
                    update
                } else {
                    let Some(chat) = update.get("chat") else {
                        return false;
                    };
                    chat
                };
                let has_main_position = main_position(chat_value.get("positions")).is_some();
                let Some(chat) = ChatItem::from_tdlib_chat(chat_value) else {
                    return false;
                };
                let mut chat = chat;
                if let Some(user_id) = chat.user_id {
                    if let Some(user) = self.users.get(&user_id) {
                        apply_user_profile(&mut chat, user);
                    }
                }
                if !has_main_position {
                    if let Some(existing) = self.chats.get(&chat.id) {
                        chat.order = existing.order;
                        chat.is_pinned = existing.is_pinned;
                    }
                }
                self.loaded_chat_ids.insert(chat.id);
                self.chats.insert(chat.id, chat);
            }
            Some("updateChatTitle") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.title = nonempty_string(update.get("title"), gettext("Untitled chat"));
            }
            Some("updateChatLastMessage") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.last_message_preview = message_preview(update.get("last_message"));
                chat.last_message_id = update
                    .get("last_message")
                    .and_then(|message| message.get("id"))
                    .and_then(Value::as_i64);
                if let Some(position) = main_position(update.get("positions")) {
                    apply_position(chat, position);
                }
            }
            Some("updateChatPosition") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                let Some(position) = update.get("position") else {
                    return false;
                };
                if position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain") {
                    apply_position(chat, position);
                }
            }
            Some("updateChatReadInbox") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.unread_count = count_value(update.get("unread_count"));
                chat.last_read_inbox_message_id = update
                    .get("last_read_inbox_message_id")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
            }
            Some("updateChatReadOutbox") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.last_read_outbox_message_id = update
                    .get("last_read_outbox_message_id")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
            }
            Some("updateChatNotificationSettings") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.is_muted = update
                    .pointer("/notification_settings/mute_for")
                    .and_then(Value::as_i64)
                    .is_some_and(|mute_for| mute_for > 0);
            }
            Some("updateChatPhoto") => {
                let Some(chat) = self.chat_for_update(update) else {
                    return false;
                };
                chat.avatar_path = update
                    .get("photo")
                    .and_then(|photo| photo.pointer("/small/local/path"))
                    .and_then(Value::as_str)
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned);
            }
            Some("updateUser") => {
                let Some(user) = update.get("user") else {
                    return false;
                };
                return self.apply_user(user);
            }
            _ => return false,
        }

        true
    }

    pub fn ordered_chats(&self) -> Vec<ChatItem> {
        let mut chats: Vec<_> = self
            .chats
            .values()
            .filter(|chat| chat.order != 0)
            .cloned()
            .collect();
        chats.sort_by(|left, right| {
            right
                .order
                .cmp(&left.order)
                .then_with(|| right.id.cmp(&left.id))
        });
        chats
    }

    pub fn get(&self, chat_id: i64) -> Option<&ChatItem> {
        self.chats.get(&chat_id)
    }

    pub fn is_loaded(&self, chat_id: i64) -> bool {
        self.loaded_chat_ids.contains(&chat_id)
    }

    pub fn private_user_id(&self, chat_id: i64) -> Option<i64> {
        self.chats.get(&chat_id)?.user_id
    }

    pub fn has_user_profile(&self, user_id: i64) -> bool {
        self.users.contains_key(&user_id)
    }

    pub fn last_read_outbox_message_id(&self, chat_id: i64) -> Option<i64> {
        self.chats
            .get(&chat_id)
            .map(|chat| chat.last_read_outbox_message_id)
    }

    pub fn clear_last_message_if_deleted(
        &mut self,
        chat_id: i64,
        deleted_message_ids: &[i64],
    ) -> bool {
        let Some(chat) = self.chats.get_mut(&chat_id) else {
            return false;
        };
        if !chat
            .last_message_id
            .is_some_and(|id| deleted_message_ids.contains(&id))
        {
            return false;
        }
        chat.last_message_id = None;
        chat.last_message_preview = gettext("No messages yet");
        true
    }

    pub fn update_last_message_preview(
        &mut self,
        chat_id: i64,
        message_id: i64,
        preview: &str,
    ) -> bool {
        let Some(chat) = self.chats.get_mut(&chat_id) else {
            return false;
        };
        chat.last_message_id = Some(message_id);
        chat.last_message_preview = preview.to_owned();
        true
    }

    pub fn update_last_message_preview_if_id(
        &mut self,
        chat_id: i64,
        message_id: i64,
        preview: &str,
    ) -> bool {
        let Some(chat) = self.chats.get_mut(&chat_id) else {
            return false;
        };
        if chat.last_message_id != Some(message_id) {
            return false;
        }
        chat.last_message_preview = preview.to_owned();
        true
    }

    pub fn update_last_message_content(
        &mut self,
        chat_id: i64,
        message_id: i64,
        content: &Value,
    ) -> bool {
        let Some(chat) = self.chats.get_mut(&chat_id) else {
            return false;
        };
        if chat.last_message_id != Some(message_id) {
            return false;
        }
        chat.last_message_preview = message_content_preview(Some(content));
        true
    }

    pub fn apply_user(&mut self, user: &Value) -> bool {
        let Some(user_id) = user.get("id").and_then(Value::as_i64) else {
            return false;
        };
        let profile = UserProfile {
            first_name: string_value(user.get("first_name")),
            last_name: string_value(user.get("last_name")),
            username: normalized_username(user),
        };
        self.users.insert(user_id, profile.clone());
        for chat in self
            .chats
            .values_mut()
            .filter(|chat| chat.user_id == Some(user_id))
        {
            apply_user_profile(chat, &profile);
        }
        true
    }

    fn chat_for_update(&mut self, update: &Value) -> Option<&mut ChatItem> {
        let id = update.get("chat_id").and_then(Value::as_i64)?;
        Some(self.chats.entry(id).or_insert_with(|| ChatItem::empty(id)))
    }
}

fn chat_avatar_path(chat: &Value) -> Option<String> {
    chat.pointer("/photo/small/local/path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

fn private_user_id(chat: &Value) -> Option<i64> {
    (chat.pointer("/type/@type").and_then(Value::as_str) == Some("chatTypePrivate"))
        .then(|| chat.pointer("/type/user_id").and_then(Value::as_i64))
        .flatten()
}

fn main_position(positions: Option<&Value>) -> Option<&Value> {
    positions?.as_array()?.iter().find(|position| {
        position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
    })
}

fn apply_position(chat: &mut ChatItem, position: &Value) {
    chat.order = position
        .get("order")
        .and_then(integer_value)
        .unwrap_or_default();
    chat.is_pinned = position
        .get("is_pinned")
        .and_then(Value::as_bool)
        .unwrap_or(false);
}

fn integer_value(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn count_value(value: Option<&Value>) -> i32 {
    value
        .and_then(Value::as_i64)
        .unwrap_or_default()
        .clamp(0, i64::from(i32::MAX)) as i32
}

fn nonempty_string(value: Option<&Value>, fallback: String) -> String {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or(fallback)
}