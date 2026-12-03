use std::collections::HashSet;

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
    if let Some(photo) = message.photo.as_mut() {
        if let Some(path) = session.downloaded_photo_paths.get(&photo.file_id) {
            photo.local_path = Some(path.clone());
            photo.is_downloading_completed = true;
        }
    }
    if let Some(video) = message.video.as_mut() {
        if video.thumbnail_path.is_none() {
            if let Some(thumb_id) = video.thumbnail_file_id {
                if let Some(path) = session.downloaded_photo_paths.get(&thumb_id) {
                    video.thumbnail_path = Some(path.clone());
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