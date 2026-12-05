use std::collections::HashSet;
use std::path::Path;

use serde_json::Value;

use crate::app::state::AccountSession;
use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus};

pub(crate) fn prepare_message(
    session: &mut AccountSession,
    raw_message: &Value,
) -> Option<(MessageItem, Vec<i64>)> {
    let content_type = raw_message
        .pointer("/content/@type")
        .and_then(Value::as_str)
        .unwrap_or("<missing>");
    let source_text = raw_message
        .pointer("/content/text/text")
        .and_then(Value::as_str);
    let trace_special = content_type.starts_with("messageChat")
        || content_type == "messageAnimatedEmoji"
        || (content_type == "messageText" && source_text.is_some_and(|text| !text.is_ascii()));
    let Some(chat_id) = raw_message.get("chat_id").and_then(Value::as_i64) else {
        if trace_special {
            eprintln!(
                "TDLib special message skipped: content_type={content_type}, missing chat_id"
            );
        }
        return None;
    };
    let sender_user_id = raw_message
        .pointer("/sender_id/@type")
        .and_then(Value::as_str)
        .filter(|kind| *kind == "messageSenderUser")
        .and_then(|_| raw_message.pointer("/sender_id/user_id"))
        .and_then(Value::as_i64);
    let resolved_name = sender_user_id.and_then(|id| session.user_names.get(&id).cloned());
    let fallback_name = session
        .chat_store
        .get(chat_id)
        .map(|chat| {
            if chat.is_group {
                gettext("Unknown sender")
            } else {
                chat.title.clone()
            }
        })
        .unwrap_or_else(|| gettext("Unknown sender"));
    let Some(mut message) = MessageItem::from_tdlib_with_user_names(
        raw_message,
        resolved_name.as_deref(),
        &fallback_name,
        &session.user_names,
    ) else {
        if trace_special {
            eprintln!("TDLib special message skipped: content_type={content_type}");
        }
        return None;
    };
    if trace_special {
        eprintln!(
            "TDLib special message parsed: content_type={content_type}, service={}, text_chars={}",
            message.service_action.is_some(),
            message.text.chars().count()
        );
    }

    if message
        .reply_to_text
        .as_deref()
        .is_none_or(|text| text.trim().is_empty())
    {
        if let Some(reply_id) = message.reply_to_message_id.filter(|&id| id > 0) {
            let reply_chat = message.reply_to_chat_id.unwrap_or(chat_id);
            if let Some(target) = session.message_store.get(reply_chat, reply_id) {
                if message
                    .reply_to_sender
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
                    && !target.sender_name.trim().is_empty()
                {
                    message.reply_to_sender = Some(target.sender_name.trim().to_owned());
                }
                let preview = target
                    .caption
                    .as_deref()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or(&target.text)
                    .trim();
                if !preview.is_empty() {
                    message.reply_to_text = Some(preview.to_owned());
                }
            }
        }
    }

    let last_read_outbox_message_id = session
        .chat_store
        .last_read_outbox_message_id(chat_id)
        .unwrap_or_default();
    if message.is_outgoing
        && message.id <= last_read_outbox_message_id
        && message.status == MessageStatus::Sent
    {
        message.status = MessageStatus::Read;
    }

    let existing_outgoing_path = if message.is_outgoing {
        session
            .message_store
            .get(chat_id, message.id)
            .and_then(|existing| existing.photo.as_ref())
            .and_then(|p| p.local_path.as_ref())
            .filter(|p| !p.trim().is_empty() && Path::new(p).exists())
            .cloned()
            .or_else(|| {
                session
                    .photo_paths_by_message_id
                    .values()
                    .find(|p| p.exists())
                    .and_then(|p| p.to_str().map(str::to_owned))
            })
    } else {
        None
    };

    if let Some(photo) = message.photo.as_mut() {
        if let Some(path) = session.downloaded_photo_paths.get(&photo.file_id) {
            if Path::new(path).exists() {
                photo.local_path = Some(path.clone());
                photo.is_downloading_completed = true;
            }
        }

        let current_valid = photo
            .local_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .is_some_and(|p| Path::new(p).exists());

        if !current_valid {
            if let Some(staged_path) = session.photo_paths_by_message_id.get(&message.id) {
                if staged_path.exists() {
                    if let Some(path_str) = staged_path.to_str().map(str::to_owned) {
                        photo.local_path = Some(path_str);
                        photo.is_downloading_completed = true;
                    }
                }
            }
        }

        let still_valid = photo
            .local_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .is_some_and(|p| Path::new(p).exists());

        if still_valid {
            if let Some(valid_path) = photo.local_path.as_deref().map(str::trim) {
                photo.is_downloading_completed = true;
                if photo.file_id > 0 {
                    session
                        .downloaded_photo_paths
                        .insert(photo.file_id, valid_path.to_owned());
                }
            }
        } else if let Some(preserved_path) = existing_outgoing_path {
            photo.local_path = Some(preserved_path.clone());
            photo.is_downloading_completed = true;
            if photo.file_id > 0 {
                session
                    .downloaded_photo_paths
                    .insert(photo.file_id, preserved_path);
            }
        } else {
            photo.local_path = None;
            photo.is_downloading_completed = false;
        }
    }

    if let Some(video) = message.video.as_mut() {
        if video.thumbnail_path.is_none() {
            if let Some(thumb_id) = video.thumbnail_file_id {
                if let Some(path) = session.downloaded_photo_paths.get(&thumb_id) {
                    if Path::new(path).exists() {
                        video.thumbnail_path = Some(path.clone());
                    }
                }
            }
        }
    }

    let requested_users = message
        .sender_user_id
        .into_iter()
        .chain(message.service_user_ids.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .filter(|user_id| {
            !session.user_names.contains_key(user_id) && session.requested_user_ids.insert(*user_id)
        })
        .collect();
    Some((message, requested_users))
}