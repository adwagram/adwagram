use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::i18n::gettext;

use super::super::message::message_content_preview;
use super::super::user::{
    apply_user_profile, extract_avatar_path, normalized_username, string_value, UserProfile,
};
use super::item::{
    apply_position, count_value, integer_value, main_position, nonempty_string, ChatItem,
};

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
                positions[index]["order"] = json!(fallback_order);
            }
            None => positions.push(json!({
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
                chat.last_message_preview =
                    super::super::message::message_preview(update.get("last_message"));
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

    pub fn apply_downloaded_avatar_path(
        &mut self,
        chat_id: Option<i64>,
        user_id: Option<i64>,
        local_path: &str,
    ) -> bool {
        let mut updated = false;

        if let Some(uid) = user_id {
            if let Some(profile) = self.users.get_mut(&uid) {
                if profile.avatar_path.as_deref() != Some(local_path) {
                    profile.avatar_path = Some(local_path.to_owned());
                    updated = true;
                }
            }
            for chat in self
                .chats
                .values_mut()
                .filter(|chat| chat.user_id == Some(uid))
            {
                if chat.avatar_path.as_deref() != Some(local_path) {
                    chat.avatar_path = Some(local_path.to_owned());
                    updated = true;
                }
            }
        }

        if let Some(cid) = chat_id {
            if let Some(chat) = self.chats.get_mut(&cid) {
                if chat.avatar_path.as_deref() != Some(local_path) {
                    chat.avatar_path = Some(local_path.to_owned());
                    updated = true;
                }
            }
        }

        updated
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
            avatar_path: extract_avatar_path(user),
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