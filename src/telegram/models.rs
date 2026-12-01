use std::collections::HashMap;

use serde_json::Value;

use crate::i18n::gettext;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatItem {
    pub id: i64,
    pub title: String,
    pub last_message_preview: String,
    pub unread_count: i32,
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
            last_message_preview: message_preview(chat.get("last_message")),
            unread_count: count_value(chat.get("unread_count")),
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
            last_message_preview: gettext("No messages yet"),
            unread_count: 0,
            order: 0,
            is_pinned: false,
            is_muted: false,
            is_group: false,
        }
    }
}

#[derive(Default)]
pub struct ChatStore {
    chats: HashMap<i64, ChatItem>,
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
                if !has_main_position {
                    if let Some(existing) = self.chats.get(&chat.id) {
                        chat.order = existing.order;
                        chat.is_pinned = existing.is_pinned;
                    }
                }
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

    fn chat_for_update(&mut self, update: &Value) -> Option<&mut ChatItem> {
        let id = update.get("chat_id").and_then(Value::as_i64)?;
        Some(self.chats.entry(id).or_insert_with(|| ChatItem::empty(id)))
    }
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

fn message_preview(message: Option<&Value>) -> String {
    let Some(content) = message.and_then(|message| message.get("content")) else {
        return gettext("No messages yet");
    };

    for text in [
        content.pointer("/text/text").and_then(Value::as_str),
        content.pointer("/caption/text").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return text;
        }
    }

    match content.get("@type").and_then(Value::as_str) {
        Some("messageAnimation") => gettext("Animation"),
        Some("messageAudio") => gettext("Audio"),
        Some("messageCall") => gettext("Call"),
        Some("messageContact") => gettext("Contact"),
        Some("messageDice") => gettext("Dice"),
        Some("messageDocument") => gettext("File"),
        Some("messageGame") => gettext("Game"),
        Some("messageLocation") => gettext("Location"),
        Some("messagePhoto") | Some("messageExpiredPhoto") => gettext("Photo"),
        Some("messagePoll") => gettext("Poll"),
        Some("messageSticker") => gettext("Sticker"),
        Some("messageVenue") => gettext("Venue"),
        Some("messageVideo") | Some("messageExpiredVideo") => gettext("Video"),
        Some("messageVideoNote") => gettext("Video message"),
        Some("messageVoiceNote") => gettext("Voice message"),
        _ => gettext("Message"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ChatStore;

    #[test]
    fn keeps_only_main_list_chats_and_sorts_by_order_then_id() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 20,
                "title": "Pinned",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10,
                    "is_pinned": true
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 21,
                "title": "Same order",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10,
                    "is_pinned": false
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 30,
                "title": "Archived",
                "positions": [{
                    "list": {"@type": "chatListArchive"},
                    "order": 100,
                    "is_pinned": false
                }]
            }
        }));

        let chats = store.ordered_chats();
        assert_eq!(
            chats.iter().map(|chat| chat.id).collect::<Vec<_>>(),
            vec![21, 20]
        );
        assert!(chats[1].is_pinned);
    }

    #[test]
    fn applies_title_position_and_unread_updates() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 45,
                "title": "Before",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 5,
                    "is_pinned": false
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateChatTitle",
            "chat_id": 45,
            "title": "Renamed"
        }));
        store.apply_update(&json!({
            "@type": "updateChatPosition",
            "chat_id": 45,
            "position": {
                "list": {"@type": "chatListMain"},
                "order": 50,
                "is_pinned": true
            }
        }));
        store.apply_update(&json!({
            "@type": "updateChatReadInbox",
            "chat_id": 45,
            "unread_count": 7
        }));

        let chat = &store.ordered_chats()[0];
        assert_eq!(chat.title, "Renamed");
        assert_eq!(chat.order, 50);
        assert_eq!(chat.unread_count, 7);
        assert!(chat.is_pinned);
    }

    #[test]
    fn parses_chat_order_from_numeric_strings() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 76,
                "title": "String order",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": "42",
                    "is_pinned": false
                }]
            }
        }));

        assert_eq!(store.ordered_chats()[0].order, 42);
    }

    #[test]
    fn hydrates_chat_from_get_chat_response() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "chat",
            "id": 75,
            "title": "Hydrated chat",
            "positions": [{
                "list": {"@type": "chatListMain"},
                "order": 12,
                "is_pinned": false
            }]
        }));

        let chats = store.ordered_chats();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].id, 75);
        assert_eq!(chats[0].title, "Hydrated chat");
    }

    #[test]
    fn uses_get_chats_order_when_initial_position_is_missing() {
        let mut store = ChatStore::default();
        assert!(store.apply_initial_chat_snapshot(
            &json!({
                "@type": "chat",
                "id": 77,
                "title": "Snapshot chat"
            }),
            3
        ));

        let chats = store.ordered_chats();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].order, 3);

        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 77,
                "title": "Updated snapshot chat"
            }
        }));
        assert_eq!(store.ordered_chats()[0].order, 3);
    }

    #[test]
    fn extracts_message_text_and_media_previews() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 60,
                "title": "Messages",
                "last_message": {
                    "content": {
                        "@type": "messageText",
                        "text": {"text": "Hello   AdwaGram"}
                    }
                },
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 1,
                    "is_pinned": false
                }]
            }
        }));
        assert_eq!(
            store.ordered_chats()[0].last_message_preview,
            "Hello AdwaGram"
        );

        store.apply_update(&json!({
            "@type": "updateChatLastMessage",
            "chat_id": 60,
            "last_message": {
                "content": {"@type": "messageSticker"}
            },
            "positions": []
        }));
        assert_eq!(store.ordered_chats()[0].last_message_preview, "Sticker");
    }
}
