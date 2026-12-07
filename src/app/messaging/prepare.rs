use std::collections::HashSet;
use serde_json::Value;

use crate::app::helpers::{existing_local_path, extract_message_sender_user_id};
use crate::app::state::AccountSession;
use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus};

fn message_preview_text(message: &MessageItem) -> String {
    message
        .caption
        .as_deref()
        .and_then(|caption| existing_trimmed(Some(caption)))
        .or_else(|| existing_trimmed(Some(message.text.as_str())))
        .unwrap_or_default()
}

fn existing_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn apply_photo_local_path(
    session: &mut AccountSession,
    message_id: i64,
    photo: &mut crate::telegram::messages::PhotoAttachment,
    existing_outgoing_path: Option<String>,
) {
    if let Some(path) = session
        .downloaded_photo_paths
        .get(&photo.file_id)
        .and_then(|p| existing_local_path(Some(p.as_str())))
    {
        photo.local_path = Some(path);
        photo.is_downloading_completed = true;
    }

    if existing_local_path(photo.local_path.as_deref()).is_none() {
        if let Some(staged_path) = session
            .photo_paths_by_message_id
            .get(&message_id)
            .and_then(|p| p.exists().then(|| p.to_str()).flatten())
            .and_then(|p| existing_local_path(Some(p)))
        {
            photo.local_path = Some(staged_path);
            photo.is_downloading_completed = true;
        }
    }

    if let Some(valid_path) = existing_local_path(photo.local_path.as_deref()) {
        photo.local_path = Some(valid_path.clone());
        photo.is_downloading_completed = true;
        if photo.file_id > 0 {
            session.downloaded_photo_paths.insert(photo.file_id, valid_path);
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
    let sender_user_id = extract_message_sender_user_id(raw_message);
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

    if existing_trimmed(message.reply_to_text.as_deref()).is_none() {
        if let Some(reply_id) = message.reply_to_message_id.filter(|&id| id > 0) {
            let reply_chat = message.reply_to_chat_id.unwrap_or(chat_id);
            if let Some(target) = session.message_store.get(reply_chat, reply_id) {
                if existing_trimmed(message.reply_to_sender.as_deref()).is_none() {
                    message.reply_to_sender = existing_trimmed(Some(target.sender_name.as_str()));
                }
                let preview = message_preview_text(target);
                if !preview.is_empty() {
                    message.reply_to_text = Some(preview);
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
            .and_then(|p| existing_local_path(p.local_path.as_deref()))
            .or_else(|| {
                session
                    .photo_paths_by_message_id
                    .values()
                    .find(|p| p.exists())
                    .and_then(|p| p.to_str())
                    .and_then(|p| existing_local_path(Some(p)))
            })
    } else {
        None
    };

    if let Some(photo) = message.photo.as_mut() {
        apply_photo_local_path(session, message.id, photo, existing_outgoing_path);
    }

    if let Some(video) = message.video.as_mut() {
        if video.thumbnail_path.is_none() {
            if let Some(thumb_id) = video.thumbnail_file_id {
                if let Some(path) = session
                    .downloaded_photo_paths
                    .get(&thumb_id)
                    .and_then(|p| existing_local_path(Some(p.as_str())))
                {
                    video.thumbnail_path = Some(path);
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