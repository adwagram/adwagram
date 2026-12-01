use std::collections::HashMap;

use libadwaita::glib;
use serde_json::Value;

use crate::i18n::{gettext, gettext_format, ngettext};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceAction {
    AddMembers,
    JoinByLink,
    JoinByRequest,
    DeleteMember,
    ContactRegistered,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhotoMedia {
    pub file_id: i64,
    pub width: i32,
    pub height: i32,
    pub local_path: Option<String>,
    pub is_downloading_completed: bool,
}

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
    pub is_text: bool,
    pub text: String,
    pub caption: Option<String>,
    pub photo: Option<PhotoMedia>,
    pub reply_to_message_id: Option<i64>,
    pub reply_to_chat_id: Option<i64>,
    pub reply_to_sender: Option<String>,
    pub reply_to_text: Option<String>,
    pub service_action: Option<ServiceAction>,
    pub service_user_ids: Vec<i64>,
    pub is_edited: bool,
    pub timestamp: i32,
    pub status: MessageStatus,
}

impl MessageItem {
    #[cfg(test)]
    pub fn from_tdlib(
        message: &Value,
        resolved_sender_name: Option<&str>,
        fallback_sender_name: &str,
    ) -> Option<Self> {
        Self::from_tdlib_with_user_names(
            message,
            resolved_sender_name,
            fallback_sender_name,
            &HashMap::new(),
        )
    }

    pub fn from_tdlib_with_user_names(
        message: &Value,
        resolved_sender_name: Option<&str>,
        fallback_sender_name: &str,
        user_names: &HashMap<i64, String>,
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
        let content = message.get("content");
        let photo = content.and_then(parse_photo);
        let caption = content.and_then(photo_caption);
        let is_text = content
            .and_then(|content| content.get("@type"))
            .and_then(Value::as_str)
            == Some("messageText");
        let (reply_to_message_id, reply_to_chat_id, reply_to_sender, reply_to_text) =
            parse_reply_reference(message, user_names);
        let service = content.and_then(parse_service_action);
        let service_action = service.as_ref().map(|(action, _)| *action);
        let mut service_user_ids = service.map(|(_, user_ids)| user_ids).unwrap_or_default();
        if matches!(
            service_action,
            Some(
                ServiceAction::JoinByLink
                    | ServiceAction::JoinByRequest
                    | ServiceAction::ContactRegistered
            )
        ) {
            if let Some(user_id) = sender_user_id {
                service_user_ids.push(user_id);
            }
        }
        let mut message_user_names = user_names.clone();
        if let (Some(user_id), Some(name)) = (sender_user_id, resolved_sender_name) {
            if !name.trim().is_empty() {
                message_user_names
                    .entry(user_id)
                    .or_insert_with(|| name.to_owned());
            }
        }
        let text = if photo.is_some() {
            caption.clone().unwrap_or_else(|| message_text(content))
        } else if let Some(action) = service_action {
            service_message_text(
                action,
                &service_user_ids,
                sender_user_id,
                &message_user_names,
            )
        } else {
            message_text(content)
        };

        Some(Self {
            id,
            chat_id,
            sender_name,
            sender_user_id,
            is_outgoing,
            is_text,
            text,
            caption,
            photo,
            reply_to_message_id,
            reply_to_chat_id,
            reply_to_sender,
            reply_to_text,
            service_action,
            service_user_ids,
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

    fn refresh_service_text(&mut self, user_names: &HashMap<i64, String>) -> bool {
        let Some(action) = self.service_action else {
            return false;
        };
        let text = service_message_text(
            action,
            &self.service_user_ids,
            self.sender_user_id,
            user_names,
        );
        if self.text == text {
            return false;
        }
        self.text = text;
        true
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
        let key = (message.chat_id, message.id);
        let mut message = message;
        if let Some(previous) = self.messages.get(&key) {
            preserve_reply_reference(&mut message, previous);
        }
        self.messages.insert(key, message);
    }

    pub fn replace(&mut self, chat_id: i64, old_id: i64, message: MessageItem) {
        let mut message = message;
        if let Some(previous) = self.messages.remove(&(chat_id, old_id)) {
            preserve_reply_reference(&mut message, &previous);
        }
        self.upsert(message);
    }

    pub fn get(&self, chat_id: i64, message_id: i64) -> Option<&MessageItem> {
        self.messages.get(&(chat_id, message_id))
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

    #[cfg(test)]
    pub fn update_content(
        &mut self,
        chat_id: i64,
        message_id: i64,
        content: &Value,
    ) -> Option<MessageItem> {
        self.update_content_with_user_names(chat_id, message_id, content, &HashMap::new())
    }

    pub fn update_content_with_user_names(
        &mut self,
        chat_id: i64,
        message_id: i64,
        content: &Value,
        user_names: &HashMap<i64, String>,
    ) -> Option<MessageItem> {
        let message = self.messages.get_mut(&(chat_id, message_id))?;
        message.caption = photo_caption(content);
        message.photo = parse_photo(content);
        message.is_text = content.get("@type").and_then(Value::as_str) == Some("messageText");
        let service = parse_service_action(content);
        message.service_action = service.as_ref().map(|(action, _)| *action);
        message.service_user_ids = service.map(|(_, user_ids)| user_ids).unwrap_or_default();
        if matches!(
            message.service_action,
            Some(
                ServiceAction::JoinByLink
                    | ServiceAction::JoinByRequest
                    | ServiceAction::ContactRegistered
            )
        ) {
            if let Some(user_id) = message.sender_user_id {
                message.service_user_ids.push(user_id);
            }
        }
        message.text = if message.photo.is_some() {
            message
                .caption
                .clone()
                .unwrap_or_else(|| message_text(Some(content)))
        } else if let Some(action) = message.service_action {
            service_message_text(
                action,
                &message.service_user_ids,
                message.sender_user_id,
                user_names,
            )
        } else {
            message_text(Some(content))
        };
        message.is_edited = true;
        Some(message.clone())
    }

    pub fn refresh_service_messages_for_user(
        &mut self,
        user_id: i64,
        user_names: &HashMap<i64, String>,
    ) -> Vec<MessageItem> {
        self.messages
            .values_mut()
            .filter(|message| message.service_user_ids.contains(&user_id))
            .filter_map(|message| {
                message
                    .refresh_service_text(user_names)
                    .then(|| message.clone())
            })
            .collect()
    }

    pub fn update_photo_file(&mut self, file_id: i64, path: &str) -> Vec<MessageItem> {
        let mut updated = Vec::new();
        for message in self.messages.values_mut() {
            if let Some(photo) = message
                .photo
                .as_mut()
                .filter(|photo| photo.file_id == file_id)
            {
                photo.local_path = Some(path.to_owned());
                photo.is_downloading_completed = true;
                updated.push(message.clone());
            }
        }
        updated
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

    pub fn update_reply_references(
        &mut self,
        target_chat_id: i64,
        target_message_id: i64,
        sender_name: &str,
        text: &str,
    ) -> Vec<MessageItem> {
        let mut updated = Vec::new();
        for message in self.messages.values_mut().filter(|message| {
            message.reply_to_chat_id == Some(target_chat_id)
                && message.reply_to_message_id == Some(target_message_id)
        }) {
            let mut changed = false;
            if message.reply_to_text.as_deref() != Some(text) {
                message.reply_to_text = Some(text.to_owned());
                changed = true;
            }
            if !sender_name.is_empty() && message.reply_to_sender.as_deref() != Some(sender_name) {
                message.reply_to_sender = Some(sender_name.to_owned());
                changed = true;
            }
            if changed {
                updated.push(message.clone());
            }
        }
        updated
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

fn preserve_reply_reference(message: &mut MessageItem, previous: &MessageItem) {
    let same_target = message.reply_to_message_id == previous.reply_to_message_id
        && message.reply_to_chat_id == previous.reply_to_chat_id;
    if message.reply_to_message_id.is_none() {
        message.reply_to_message_id = previous.reply_to_message_id;
        message.reply_to_chat_id = previous.reply_to_chat_id;
        message.reply_to_text = previous.reply_to_text.clone();
        message.reply_to_sender = previous.reply_to_sender.clone();
    } else if same_target {
        if message.reply_to_text.is_none() {
            message.reply_to_text = previous.reply_to_text.clone();
        }
        if message.reply_to_sender.is_none() {
            message.reply_to_sender = previous.reply_to_sender.clone();
        }
    }
}

fn message_text(content: Option<&Value>) -> String {
    let Some(content) = content else {
        eprintln!("Unhandled TDLib message content type: <missing>");
        return gettext("Unsupported message");
    };

    for text in [
        content.pointer("/text/text").and_then(Value::as_str),
        content.pointer("/caption/text").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    {
        if !text.chars().all(char::is_whitespace) {
            return text.to_owned();
        }
    }

    match content.get("@type").and_then(Value::as_str) {
        Some("messageAnimatedEmoji") => content
            .pointer("/animated_emoji/sticker/emoji")
            .or_else(|| content.pointer("/sticker/emoji"))
            .and_then(Value::as_str)
            .filter(|emoji| !emoji.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| gettext("Emoji")),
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
        _ => {
            let kind = content
                .get("@type")
                .and_then(Value::as_str)
                .unwrap_or("<missing>");
            eprintln!("Unhandled TDLib message content type: {kind}");
            gettext("Unsupported message")
        }
    }
}

fn parse_reply_reference(
    message: &Value,
    user_names: &HashMap<i64, String>,
) -> (Option<i64>, Option<i64>, Option<String>, Option<String>) {
    let reply = message.get("reply_to");
    let Some(reply_to_message_id) = reply
        .and_then(|reply| reply.get("message_id"))
        .and_then(Value::as_i64)
        .or_else(|| message.get("reply_to_message_id").and_then(Value::as_i64))
        .filter(|message_id| *message_id > 0)
    else {
        return (None, None, None, None);
    };
    let reply_to_chat_id = reply
        .and_then(|reply| reply.get("chat_id"))
        .and_then(Value::as_i64)
        .or_else(|| message.get("chat_id").and_then(Value::as_i64));
    let embedded_message = reply
        .and_then(|reply| reply.get("reply_to_message"))
        .or_else(|| message.get("reply_to_message"));
    let reply_to_sender_id = reply
        .and_then(|reply| {
            reply
                .pointer("/origin/@type")
                .filter(|kind| kind.as_str() == Some("messageOriginUser"))
                .and_then(|_| reply.pointer("/origin/sender_user_id"))
        })
        .or_else(|| {
            embedded_message.and_then(|reply| {
                reply
                    .pointer("/sender_id/@type")
                    .filter(|kind| kind.as_str() == Some("messageSenderUser"))
                    .and_then(|_| reply.pointer("/sender_id/user_id"))
            })
        })
        .and_then(Value::as_i64);
    let reply_to_sender = reply_to_sender_id.and_then(|id| user_names.get(&id).cloned());
    let reply_content = reply
        .and_then(|reply| reply.get("content"))
        .or_else(|| embedded_message.and_then(|reply| reply.get("content")));
    let reply_to_text = reply_content
        .map(|content| message_text(Some(content)))
        .filter(|text| !text.trim().is_empty() && text != &gettext("Unsupported message"))
        .or_else(|| {
            reply
                .and_then(|reply| reply.pointer("/quote/text/text"))
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned)
        });
    (
        Some(reply_to_message_id),
        reply_to_chat_id,
        reply_to_sender,
        reply_to_text,
    )
}

fn parse_service_action(content: &Value) -> Option<(ServiceAction, Vec<i64>)> {
    let (action, user_ids) = match content.get("@type").and_then(Value::as_str)? {
        "messageChatAddMembers" => (
            ServiceAction::AddMembers,
            content
                .get("member_user_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .collect(),
        ),
        "messageChatJoinByLink" => (ServiceAction::JoinByLink, Vec::new()),
        "messageChatJoinByRequest" => (ServiceAction::JoinByRequest, Vec::new()),
        "messageContactRegistered" => (ServiceAction::ContactRegistered, Vec::new()),
        "messageChatDeleteMember" => (
            ServiceAction::DeleteMember,
            content
                .get("user_id")
                .and_then(Value::as_i64)
                .into_iter()
                .collect(),
        ),
        _ => return None,
    };
    Some((action, user_ids))
}

fn service_message_text(
    action: ServiceAction,
    user_ids: &[i64],
    sender_user_id: Option<i64>,
    user_names: &HashMap<i64, String>,
) -> String {
    let user_name = |user_id: i64| {
        user_names
            .get(&user_id)
            .filter(|name| !name.trim().is_empty())
            .cloned()
    };

    match action {
        ServiceAction::AddMembers => {
            if user_ids.is_empty() {
                return gettext("A member was added to the chat");
            }
            if user_ids.len() == 1 && sender_user_id == user_ids.first().copied() {
                let name = user_name(user_ids[0]).unwrap_or_else(|| gettext("A member"));
                return gettext_format("{name} joined the chat", &[("name", &name)]);
            }
            let count = u32::try_from(user_ids.len()).unwrap_or(u32::MAX);
            let resolved_names = user_ids
                .iter()
                .filter_map(|user_id| user_name(*user_id))
                .collect::<Vec<_>>();
            if resolved_names.is_empty() {
                let template = ngettext(
                    "A member was added to the chat",
                    "{count} members were added to the chat",
                    count,
                );
                return template.replace("{count}", &count.to_string());
            }
            let names = user_ids
                .iter()
                .map(|user_id| user_name(*user_id).unwrap_or_else(|| gettext("a member")))
                .collect::<Vec<_>>()
                .join(", ");
            let template = ngettext(
                "{names} was added to the chat",
                "{names} were added to the chat",
                count,
            );
            template.replace("{names}", &names)
        }
        ServiceAction::JoinByLink => sender_user_id
            .map(|user_id| {
                gettext_format(
                    "{name} joined the chat via an invite link",
                    &[(
                        "name",
                        &user_name(user_id).unwrap_or_else(|| gettext("A member")),
                    )],
                )
            })
            .unwrap_or_else(|| gettext("A member joined the chat via an invite link")),
        ServiceAction::JoinByRequest => sender_user_id
            .map(|user_id| {
                gettext_format(
                    "{name} joined the chat after a join request",
                    &[(
                        "name",
                        &user_name(user_id).unwrap_or_else(|| gettext("A member")),
                    )],
                )
            })
            .unwrap_or_else(|| gettext("A member joined the chat after a join request")),
        ServiceAction::ContactRegistered => sender_user_id
            .map(|user_id| {
                gettext_format(
                    "{name} joined Telegram",
                    &[(
                        "name",
                        &user_name(user_id).unwrap_or_else(|| gettext("A contact")),
                    )],
                )
            })
            .unwrap_or_else(|| gettext("A contact joined Telegram")),
        ServiceAction::DeleteMember => {
            let Some(user_id) = user_ids.first().copied() else {
                return gettext("A member left the chat");
            };
            let name = user_name(user_id).unwrap_or_else(|| gettext("A member"));
            if sender_user_id == Some(user_id) {
                gettext_format("{name} left the chat", &[("name", &name)])
            } else {
                gettext_format("{name} was removed from the chat", &[("name", &name)])
            }
        }
    }
}

fn photo_caption(content: &Value) -> Option<String> {
    (content.get("@type").and_then(Value::as_str) == Some("messagePhoto"))
        .then(|| content.pointer("/caption/text").and_then(Value::as_str))
        .flatten()
        .map(str::trim)
        .filter(|caption| !caption.is_empty())
        .map(str::to_owned)
}

fn parse_photo(content: &Value) -> Option<PhotoMedia> {
    if content.get("@type").and_then(Value::as_str) != Some("messagePhoto") {
        return None;
    }
    let sizes = content.pointer("/photo/sizes")?.as_array()?;
    let candidates: Vec<_> = sizes
        .iter()
        .filter_map(|size| {
            let file = size.get("photo")?;
            let local = file.get("local");
            let completed = local
                .and_then(|local| local.get("is_downloading_completed"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let path = local
                .and_then(|local| local.get("path"))
                .and_then(Value::as_str)
                .filter(|path| !path.trim().is_empty())
                .map(str::to_owned);
            Some(PhotoMedia {
                file_id: file.get("id").and_then(Value::as_i64)?,
                width: size
                    .get("width")
                    .and_then(Value::as_i64)
                    .and_then(|width| i32::try_from(width).ok())
                    .unwrap_or_default(),
                height: size
                    .get("height")
                    .and_then(Value::as_i64)
                    .and_then(|height| i32::try_from(height).ok())
                    .unwrap_or_default(),
                local_path: (completed).then_some(path).flatten(),
                is_downloading_completed: completed,
            })
        })
        .collect();
    candidates
        .iter()
        .filter(|photo| photo.width.max(photo.height) >= 640)
        .min_by_key(|photo| photo.width.max(photo.height))
        .or_else(|| {
            candidates
                .iter()
                .max_by_key(|photo| photo.width.max(photo.height))
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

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
    fn parses_reply_target_and_quote_for_the_conversation_bubble() {
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 50,
                "chat_id": 7,
                "date": 1_700_000_000,
                "reply_to": {
                    "@type": "messageReplyToMessage",
                    "message_id": 12,
                    "quote": {
                        "text": {
                            "@type": "formattedText",
                            "text": "quoted text"
                        }
                    },
                    "content": {
                        "@type": "messageText",
                        "text": {"text": "original message contents"}
                    }
                },
                "content": {
                    "@type": "messageText",
                    "text": {"text": "reply"}
                }
            }),
            Some("Andrea"),
            "Unknown sender",
        )
        .expect("message should parse");

        assert_eq!(message.reply_to_message_id, Some(12));
        assert_eq!(
            message.reply_to_text.as_deref(),
            Some("original message contents")
        );
        assert_eq!(message.reply_to_chat_id, Some(7));
        assert!(message.is_text);
    }

    #[test]
    fn fills_reply_preview_after_fetching_the_target_message() {
        let reply = MessageItem::from_tdlib(
            &json!({
                "id": 50,
                "chat_id": 7,
                "reply_to": {
                    "@type": "messageReplyToMessage",
                    "message_id": 12,
                    "chat_id": 7
                },
                "content": {
                    "@type": "messageText",
                    "text": {"text": "the answer"}
                }
            }),
            None,
            "Contact",
        )
        .expect("reply should parse");
        let mut store = MessageStore::default();
        store.upsert(reply);

        let updated = store.update_reply_references(7, 12, "Andrea", "the cited message");

        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].reply_to_sender.as_deref(), Some("Andrea"));
        assert_eq!(
            updated[0].reply_to_text.as_deref(),
            Some("the cited message")
        );
    }

    #[test]
    fn preserves_own_reply_reference_when_tdlib_confirms_a_send_without_it() {
        let pending = MessageItem::from_tdlib(
            &json!({
                "id": -50,
                "chat_id": 7,
                "reply_to": {
                    "@type": "messageReplyToMessage",
                    "message_id": 12,
                    "chat_id": 7
                },
                "content": {
                    "@type": "messageText",
                    "text": {"text": "my answer"}
                }
            }),
            Some("You"),
            "Contact",
        )
        .expect("pending reply should parse");
        let confirmed = MessageItem::from_tdlib(
            &json!({
                "id": 51,
                "chat_id": 7,
                "is_outgoing": true,
                "content": {
                    "@type": "messageText",
                    "text": {"text": "my answer"}
                }
            }),
            None,
            "Contact",
        )
        .expect("confirmed message should parse");
        let mut store = MessageStore::default();
        store.upsert(pending);

        store.replace(7, -50, confirmed);

        let message = store.get(7, 51).expect("confirmed reply should remain");
        assert_eq!(message.reply_to_message_id, Some(12));
        assert_eq!(message.reply_to_chat_id, Some(7));
    }

    #[test]
    fn ignores_missing_or_zero_reply_message_ids() {
        for reply_fields in [
            json!({"reply_to": {"@type": "messageReplyToMessage"}}),
            json!({"reply_to_message_id": 0}),
        ] {
            let mut raw = json!({
                "id": 51,
                "chat_id": 7,
                "content": {
                    "@type": "messageText",
                    "text": {"text": "ordinary message"}
                }
            });
            raw.as_object_mut().expect("message is an object").extend(
                reply_fields
                    .as_object()
                    .expect("reply fields are an object")
                    .clone(),
            );
            let message = MessageItem::from_tdlib(&raw, None, "Unknown sender")
                .expect("message should parse");

            assert_eq!(message.reply_to_message_id, None);
            assert_eq!(message.reply_to_text, None);
        }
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

    #[test]
    fn preserves_emoji_only_text_including_zwj_sequences() {
        let emoji = "👨‍👩‍👧‍👦❤️‍🔥🫶";
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 41,
                "chat_id": 5,
                "date": 0,
                "content": {
                    "@type": "messageText",
                    "text": {"text": emoji}
                }
            }),
            None,
            "Contact",
        )
        .expect("emoji message should parse");

        assert_eq!(message.text, emoji);
        assert!(!message.text.trim().is_empty());
    }

    #[test]
    fn renders_tdlib_animated_emoji_as_its_emoji_character() {
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 45,
                "chat_id": 5,
                "date": 0,
                "content": {
                    "@type": "messageAnimatedEmoji",
                    "animated_emoji": {
                        "sticker": {"emoji": "🚀"}
                    }
                }
            }),
            None,
            "Contact",
        )
        .expect("animated emoji message should parse");

        assert_eq!(message.text, "🚀");
    }

    #[test]
    fn parses_and_resolves_added_member_service_messages() {
        let raw_message = json!({
            "id": 42,
            "chat_id": 5,
            "date": 0,
            "sender_id": {"@type": "messageSenderUser", "user_id": 99},
            "content": {
                "@type": "messageChatAddMembers",
                "member_user_ids": [7, 8]
            }
        });
        let mut message = MessageItem::from_tdlib(&raw_message, None, "Contact")
            .expect("service message should parse");
        assert_eq!(message.text, "2 members were added to the chat");
        assert_eq!(message.service_user_ids, vec![7, 8]);

        let mut user_names = HashMap::from([(7, "Ada".to_owned()), (8, "Linus".to_owned())]);
        message =
            MessageItem::from_tdlib_with_user_names(&raw_message, None, "Contact", &user_names)
                .expect("service message should parse with cached names");
        assert_eq!(message.text, "Ada, Linus were added to the chat");

        let mut store = MessageStore::default();
        store.upsert(message);
        user_names.insert(8, "Linus Torvalds".to_owned());
        let updated = store.refresh_service_messages_for_user(8, &user_names);
        assert_eq!(updated.len(), 1);
        assert_eq!(
            updated[0].text,
            "Ada, Linus Torvalds were added to the chat"
        );
    }

    #[test]
    fn formats_join_and_leave_service_messages() {
        let joined = MessageItem::from_tdlib(
            &json!({
                "id": 43,
                "chat_id": 5,
                "date": 0,
                "sender_id": {"@type": "messageSenderUser", "user_id": 7},
                "content": {"@type": "messageChatJoinByLink"}
            }),
            Some("Ada"),
            "Contact",
        )
        .expect("join event should parse");
        assert_eq!(joined.text, "Ada joined the chat via an invite link");
        assert_eq!(joined.service_user_ids, vec![7]);

        let left = MessageItem::from_tdlib(
            &json!({
                "id": 44,
                "chat_id": 5,
                "date": 0,
                "sender_id": {"@type": "messageSenderUser", "user_id": 7},
                "content": {"@type": "messageChatDeleteMember", "user_id": 7}
            }),
            Some("Ada"),
            "Contact",
        )
        .expect("leave event should parse");
        assert_eq!(left.text, "Ada left the chat");

        let registered = MessageItem::from_tdlib(
            &json!({
                "id": 46,
                "chat_id": 5,
                "date": 0,
                "sender_id": {"@type": "messageSenderUser", "user_id": 7},
                "content": {"@type": "messageContactRegistered"}
            }),
            Some("Ada"),
            "Contact",
        )
        .expect("contact registration event should parse");
        assert_eq!(registered.text, "Ada joined Telegram");
        assert_eq!(registered.service_user_ids, vec![7]);
    }

    #[test]
    fn parses_photo_caption_and_selects_a_display_sized_file() {
        let message = MessageItem::from_tdlib(
            &json!({
                "id": 18,
                "chat_id": 5,
                "date": 0,
                "content": {
                    "@type": "messagePhoto",
                    "photo": {
                        "sizes": [
                            {
                                "width": 100,
                                "height": 100,
                                "photo": {
                                    "id": 1,
                                    "local": {"path": "", "is_downloading_completed": false}
                                }
                            },
                            {
                                "width": 800,
                                "height": 600,
                                "photo": {
                                    "id": 8,
                                    "local": {"path": "", "is_downloading_completed": false}
                                }
                            },
                            {
                                "width": 1600,
                                "height": 1200,
                                "photo": {
                                    "id": 16,
                                    "local": {"path": "", "is_downloading_completed": false}
                                }
                            }
                        ]
                    },
                    "caption": {"text": "  A caption  "}
                }
            }),
            None,
            "Contact",
        )
        .expect("photo message should parse");

        assert_eq!(message.text, "A caption");
        assert_eq!(message.caption.as_deref(), Some("A caption"));
        let photo = message.photo.expect("photo content should be extracted");
        assert_eq!(photo.file_id, 8);
        assert_eq!((photo.width, photo.height), (800, 600));
        assert!(!photo.is_downloading_completed);
        assert_eq!(photo.local_path, None);
    }

    #[test]
    fn associates_download_completion_with_messages_by_file_id() {
        let mut message = MessageItem::from_tdlib(
            &json!({
                "id": 18,
                "chat_id": 5,
                "date": 0,
                "content": {
                    "@type": "messagePhoto",
                    "photo": {
                        "sizes": [{
                            "width": 800,
                            "height": 600,
                            "photo": {
                                "id": 8,
                                "local": {"path": "", "is_downloading_completed": false}
                            }
                        }]
                    },
                    "caption": {"text": ""}
                }
            }),
            None,
            "Contact",
        )
        .expect("photo message should parse");
        let mut store = MessageStore::default();
        store.upsert(message.clone());

        let updated = store.update_photo_file(8, "/tmp/photo.jpg");
        assert_eq!(updated.len(), 1);
        message.photo.as_mut().unwrap().local_path = Some("/tmp/photo.jpg".to_owned());
        message.photo.as_mut().unwrap().is_downloading_completed = true;
        assert_eq!(updated[0].photo, message.photo);
        assert!(store.update_photo_file(9, "/tmp/other.jpg").is_empty());
    }
}
