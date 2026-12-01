use std::collections::HashMap;

use libadwaita::glib;
use serde_json::Value;

use crate::i18n::gettext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageStatus {
    Sending,
    Sent,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MessageItem {
    pub id: i64,
    pub chat_id: i64,
    pub sender_name: String,
    pub sender_user_id: Option<i64>,
    pub is_outgoing: bool,
    pub text: String,
    pub timestamp: i32,
    pub status: MessageStatus,
}

impl MessageItem {
    pub fn from_tdlib(
        message: &Value,
        resolved_sender_name: Option<&str>,
        fallback_sender_name: &str,
    ) -> Option<Self> {
        let id = message.get("id").and_then(Value::as_i64)?;
        let chat_id = message.get("chat_id").and_then(Value::as_i64)?;
        let is_outgoing = message
            .get("is_outgoing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sender_user_id = message
            .pointer("/sender_id/@type")
            .and_then(Value::as_str)
            .filter(|kind| *kind == "messageSenderUser")
            .and_then(|_| message.pointer("/sender_id/user_id"))
            .and_then(Value::as_i64);
        let sender_name = if is_outgoing {
            gettext("You")
        } else {
            resolved_sender_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(fallback_sender_name)
                .to_owned()
        };
        let timestamp = message
            .get("date")
            .and_then(Value::as_i64)
            .and_then(|date| i32::try_from(date).ok())
            .unwrap_or_default();
        let status = match message
            .pointer("/sending_state/@type")
            .and_then(Value::as_str)
        {
            Some("messageSendingStatePending") => MessageStatus::Sending,
            Some("messageSendingStateFailed") => MessageStatus::Failed,
            _ => MessageStatus::Sent,
        };

        Some(Self {
            id,
            chat_id,
            sender_name,
            sender_user_id,
            is_outgoing,
            text: message_text(message.get("content")),
            timestamp,
            status,
        })
    }

    pub fn formatted_time(&self) -> String {
        glib::DateTime::from_unix_local(i64::from(self.timestamp))
            .and_then(|date| date.format("%H:%M"))
            .map(|time| time.to_string())
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct MessageStore {
    messages: HashMap<i64, MessageItem>,
}

impl MessageStore {
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn upsert(&mut self, message: MessageItem) {
        self.messages.insert(message.id, message);
    }

    pub fn replace(&mut self, old_id: i64, message: MessageItem) {
        self.messages.remove(&old_id);
        self.messages.insert(message.id, message);
    }

    pub fn mark_failed(&mut self, message_id: i64) {
        if let Some(message) = self.messages.get_mut(&message_id) {
            message.status = MessageStatus::Failed;
        }
    }

    pub fn remove(&mut self, message_ids: &[i64]) {
        for message_id in message_ids {
            self.messages.remove(message_id);
        }
    }

    pub fn update_sender_name(&mut self, user_id: i64, sender_name: &str) {
        for message in self
            .messages
            .values_mut()
            .filter(|message| message.sender_user_id == Some(user_id))
        {
            message.sender_name = sender_name.to_owned();
        }
    }

    pub fn ordered(&self) -> Vec<MessageItem> {
        let mut messages: Vec<_> = self.messages.values().cloned().collect();
        messages.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        });
        messages
    }
}

fn message_text(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return gettext("Unsupported message");
    };

    for text in [
        content.pointer("/text/text").and_then(Value::as_str),
        content.pointer("/caption/text").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    {
        if !text.trim().is_empty() {
            return text.to_owned();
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
        _ => gettext("Unsupported message"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{MessageItem, MessageStatus, MessageStore};

    #[test]
    fn parses_text_and_pending_state() {
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 12,
                "chat_id": 5,
                "sender_id": {"@type": "messageSenderUser", "user_id": 9},
                "is_outgoing": true,
                "date": 1_700_000_000,
                "content": {
                    "@type": "messageText",
                    "text": {"text": "Hello"}
                },
                "sending_state": {"@type": "messageSendingStatePending"}
            }),
            None,
            "Contact",
        )
        .expect("message should parse");

        assert_eq!(message.text, "Hello");
        assert_eq!(message.sender_name, "You");
        assert_eq!(message.sender_user_id, Some(9));
        assert_eq!(message.status, MessageStatus::Sending);
    }

    #[test]
    fn orders_reconciles_and_removes_messages() {
        let message = |id, timestamp| {
            MessageItem::from_tdlib(
                &json!({
                    "id": id,
                    "chat_id": 5,
                    "is_outgoing": false,
                    "date": timestamp,
                    "content": {
                        "@type": "messageText",
                        "text": {"text": format!("Message {id}")}
                    }
                }),
                None,
                "Contact",
            )
            .expect("message should parse")
        };
        let mut store = MessageStore::default();
        store.upsert(message(2, 20));
        store.upsert(message(1, 10));
        assert_eq!(
            store
                .ordered()
                .iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );

        store.replace(1, message(100, 10));
        assert_eq!(
            store
                .ordered()
                .iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
            vec![100, 2]
        );
        store.remove(&[100]);
        assert_eq!(store.ordered().len(), 1);
    }

    #[test]
    fn uses_translatable_media_fallback() {
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 3,
                "chat_id": 5,
                "date": 0,
                "content": {"@type": "messageSticker"}
            }),
            None,
            "Contact",
        )
        .expect("message should parse");
        assert_eq!(message.text, "Sticker");
    }
}
