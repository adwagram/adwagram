use std::collections::HashMap;

use libadwaita::glib;
use serde_json::Value;

use crate::i18n::gettext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageStatus {
    Sending,
    Sent,
    Read,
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
    pub is_edited: bool,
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
            is_edited: message
                .get("edit_date")
                .and_then(Value::as_i64)
                .is_some_and(|date| date > 0),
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
    messages: HashMap<(i64, i64), MessageItem>,
}

impl MessageStore {
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn upsert(&mut self, message: MessageItem) {
        self.messages.insert((message.chat_id, message.id), message);
    }

    pub fn replace(&mut self, chat_id: i64, old_id: i64, message: MessageItem) {
        self.messages.remove(&(chat_id, old_id));
        self.messages.insert((message.chat_id, message.id), message);
    }

    pub fn mark_failed(&mut self, chat_id: i64, message_id: i64) {
        if let Some(message) = self.messages.get_mut(&(chat_id, message_id)) {
            message.status = MessageStatus::Failed;
        }
    }

    pub fn remove(&mut self, chat_id: i64, message_ids: &[i64]) {
        for message_id in message_ids {
            self.messages.remove(&(chat_id, *message_id));
        }
    }

    pub fn update_content(
        &mut self,
        chat_id: i64,
        message_id: i64,
        content: &Value,
    ) -> Option<MessageItem> {
        let message = self.messages.get_mut(&(chat_id, message_id))?;
        message.text = message_text(Some(content));
        message.is_edited = true;
        Some(message.clone())
    }

    pub fn mark_read_through(
        &mut self,
        chat_id: i64,
        last_read_message_id: i64,
    ) -> Vec<MessageItem> {
        let mut changed = Vec::new();
        for message in self.messages.values_mut().filter(|message| {
            message.chat_id == chat_id
                && message.is_outgoing
                && message.id <= last_read_message_id
                && message.status == MessageStatus::Sent
        }) {
            message.status = MessageStatus::Read;
            changed.push(message.clone());
        }
        changed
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

        store.replace(5, 1, message(100, 10));
        assert_eq!(
            store
                .ordered()
                .iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
            vec![100, 2]
        );
        store.remove(5, &[100]);
        assert_eq!(store.ordered().len(), 1);
    }

    #[test]
    fn edits_and_marks_messages_by_chat_and_message_id() {
        let outgoing = |chat_id| {
            MessageItem::from_tdlib(
                &json!({
                    "id": 7,
                    "chat_id": chat_id,
                    "is_outgoing": true,
                    "date": 10,
                    "content": {
                        "@type": "messageText",
                        "text": {"text": "Original"}
                    }
                }),
                None,
                "Contact",
            )
            .expect("message should parse")
        };
        let mut store = MessageStore::default();
        store.upsert(outgoing(5));
        store.upsert(outgoing(6));

        let edited = store
            .update_content(
                5,
                7,
                &json!({
                    "@type": "messageText",
                    "text": {"text": "Updated"}
                }),
            )
            .expect("message in chat 5 should be edited");
        assert_eq!(edited.text, "Updated");
        assert!(edited.is_edited);
        assert_eq!(
            store
                .ordered()
                .into_iter()
                .find(|message| message.chat_id == 6 && message.id == 7)
                .expect("other chat message")
                .text,
            "Original"
        );

        let read = store.mark_read_through(5, 7);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].status, MessageStatus::Read);
        assert_eq!(
            store
                .ordered()
                .into_iter()
                .find(|message| message.chat_id == 6 && message.id == 7)
                .expect("other chat message")
                .status,
            MessageStatus::Sent
        );
        store.remove(5, &[7]);
        assert_eq!(
            store
                .ordered()
                .iter()
                .map(|message| message.chat_id)
                .collect::<Vec<_>>(),
            vec![6]
        );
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
