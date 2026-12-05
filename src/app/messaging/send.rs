use std::path::Path;
use std::rc::Rc;

use serde_json::{json, Value};

use crate::app::chats::request_sender_users;
use crate::app::media::{
    cleanup_photo_paths_for_message_ids, remove_pending_photo_send, request_photo_downloads,
    request_video_downloads,
};
use crate::app::replies::request_missing_reply_messages;
use crate::app::state::{ApplicationState, ReplyPreview};
use crate::i18n::{gettext, gettext_format};
use crate::telegram::attachments::photo_output_path;
use crate::telegram::messages::{
    build_edit_message_text_payload, build_photo_message_payload, build_text_message_payload,
    MessageStatus,
};
use crate::ui::window::{AttachmentKind, ComposerMode, ComposerSubmission};

use super::photo_send::spawn_prepared_photo_send;
use super::prepare::prepare_message;

fn is_heic_or_heif(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "heic" | "heif"))
}

fn attach_reply_to_message_id(request: &mut Value, reply_to_message_id: Option<i64>) {
    if let Some(message_id) = reply_to_message_id.filter(|&id| id > 0) {
        request["reply_to_message_id"] = json!(message_id);
    }
}

fn extract_send_error_message(update: &Value) -> String {
    if let Some(msg) = update
        .get("error_message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return msg.to_owned();
    }

    if let Some(msg) = update
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return msg.to_owned();
    }

    gettext("Failed to send message")
}

pub(crate) fn send_message(state: &Rc<ApplicationState>, submission: &ComposerSubmission) -> bool {
    if submission.attachment.is_some() && matches!(submission.mode, ComposerMode::Edit(_)) {
        eprintln!("Attachments cannot be sent while editing a message");
        return false;
    }
    let account_id = state.active_account_id.borrow().clone();
    let photo_destination = if submission.attachment.as_ref().is_some_and(|attachment| {
        attachment.kind == AttachmentKind::Photo && !is_heic_or_heif(&attachment.path)
    }) {
        match photo_output_path(&account_id) {
            Ok(path) => Some(path),
            Err(error) => {
                state.main_view.show_toast(&gettext_format(
                    "Could not prepare or queue photo: {error}",
                    &[("error", &error)],
                ));
                return false;
            }
        }
    } else {
        None
    };

    let (client, request, pending_reply_extra, photo_extra) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(&account_id) else {
            return false;
        };
        let (Some(client), Some(chat_id)) = (session.client.clone(), session.open_chat_id) else {
            return false;
        };
        let mut request = build_message_request(chat_id, submission);
        let pending_reply_extra = if let ComposerMode::Reply(target_message_id) = submission.mode {
            session.next_reply_send_id = session.next_reply_send_id.wrapping_add(1);
            let extra = format!("adwagram-send-reply:{}", session.next_reply_send_id);
            let preview = session
                .message_store
                .get(chat_id, target_message_id)
                .map(|target| {
                    let text = target
                        .caption
                        .as_deref()
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(&target.text);
                    ReplyPreview {
                        target_chat_id: chat_id,
                        target_message_id,
                        sender_name: (!target.sender_name.is_empty())
                            .then(|| target.sender_name.clone()),
                        text: (!text.trim().is_empty()).then(|| text.to_owned()),
                    }
                })
                .unwrap_or(ReplyPreview {
                    target_chat_id: chat_id,
                    target_message_id,
                    sender_name: None,
                    text: None,
                });
            session.pending_reply_sends.insert(extra.clone(), preview);
            request["@extra"] = json!(extra);
            Some(extra)
        } else {
            None
        };
        let photo_extra = if let Some(path) = photo_destination.as_ref() {
            let extra = if let Some(extra) = pending_reply_extra.as_ref() {
                extra.clone()
            } else {
                session.next_attachment_send_id = session.next_attachment_send_id.wrapping_add(1);
                format!("adwagram-send-photo:{}", session.next_attachment_send_id)
            };
            request["@extra"] = json!(extra);
            session
                .pending_photo_paths_by_extra
                .insert(extra.clone(), path.clone());
            Some(extra)
        } else {
            None
        };
        (client, request, pending_reply_extra, photo_extra)
    };

    if let Some(destination) = photo_destination {
        let Some(attachment) = submission.attachment.as_ref() else {
            remove_pending_photo_send(
                state,
                &account_id,
                pending_reply_extra.as_deref(),
                &destination,
            );
            return false;
        };
        let Some(extra) = photo_extra else {
            remove_pending_photo_send(
                state,
                &account_id,
                pending_reply_extra.as_deref(),
                &destination,
            );
            return false;
        };
        return spawn_prepared_photo_send(
            state,
            client,
            account_id,
            attachment.path.clone(),
            destination,
            extra,
            pending_reply_extra,
            request,
        );
    }

    match client.send(request) {
        Ok(()) => true,
        Err(error) => {
            if let Some(extra) = pending_reply_extra {
                if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                    session.pending_reply_sends.remove(&extra);
                }
            }
            eprintln!("Impossibile inviare il messaggio: {error}");
            false
        }
    }
}

pub(crate) fn build_message_request(chat_id: i64, submission: &ComposerSubmission) -> Value {
    let reply_to_message_id = match submission.mode {
        ComposerMode::Edit(message_id) => {
            return build_edit_message_text_payload(chat_id, message_id, &submission.text, None);
        }
        ComposerMode::Reply(message_id) => Some(message_id),
        _ => None,
    };

    match submission.attachment.as_ref() {
        Some(attachment) => {
            let input_file = json!({
                "@type": "inputFileLocal",
                "path": attachment.path
            });
            let caption = json!({
                "@type": "formattedText",
                "text": attachment.caption
            });
            match attachment.kind {
                AttachmentKind::Photo if is_heic_or_heif(&attachment.path) => {
                    let mut request = json!({
                        "@type": "sendMessage",
                        "chat_id": chat_id,
                        "input_message_content": {
                            "@type": "inputMessageDocument",
                            "document": input_file,
                            "caption": caption
                        }
                    });
                    attach_reply_to_message_id(&mut request, reply_to_message_id);
                    request
                }
                AttachmentKind::Photo => build_photo_message_payload(
                    chat_id,
                    &attachment.path,
                    &attachment.caption,
                    reply_to_message_id,
                    None,
                ),
                AttachmentKind::Video => {
                    let mut request = json!({
                        "@type": "sendMessage",
                        "chat_id": chat_id,
                        "input_message_content": {
                            "@type": "inputMessageVideo",
                            "video": input_file,
                            "caption": caption,
                            "supports_streaming": true
                        }
                    });
                    attach_reply_to_message_id(&mut request, reply_to_message_id);
                    request
                }
                AttachmentKind::Document => {
                    let mut request = json!({
                        "@type": "sendMessage",
                        "chat_id": chat_id,
                        "input_message_content": {
                            "@type": "inputMessageDocument",
                            "document": input_file,
                            "caption": caption
                        }
                    });
                    attach_reply_to_message_id(&mut request, reply_to_message_id);
                    request
                }
            }
        }
        None => build_text_message_payload(chat_id, &submission.text, reply_to_message_id, None),
    }
}

pub(crate) fn process_message_send_succeeded(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(message) = update.get("message") else {
        return;
    };
    let (Some(chat_id), Some(old_id)) = (
        message.get("chat_id").and_then(Value::as_i64),
        update.get("old_message_id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let new_id = message.get("id").and_then(Value::as_i64);
    let (requested_user, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let extra = update
            .get("@extra")
            .and_then(Value::as_str)
            .or_else(|| message.get("@extra").and_then(Value::as_str));
        let pending_preview = extra.and_then(|key| session.pending_reply_sends.remove(key));

        let previous_photo_path = session
            .message_store
            .get(chat_id, old_id)
            .and_then(|existing| existing.photo.as_ref())
            .and_then(|p| p.local_path.as_ref())
            .filter(|p| !p.trim().is_empty() && Path::new(p).exists())
            .cloned();

        let Some((mut message, requested_users)) = prepare_message(session, message) else {
            return;
        };
        if let Some(preview) = pending_preview {
            message.reply_to_message_id = message
                .reply_to_message_id
                .or(Some(preview.target_message_id));
            message.reply_to_chat_id = message.reply_to_chat_id.or(Some(preview.target_chat_id));
            message.reply_to_sender = message.reply_to_sender.or(preview.sender_name);
            message.reply_to_text = message
                .reply_to_text
                .filter(|t| !t.trim().is_empty())
                .or(preview.text);
        }
        //let mut has_downloaded_photo = false;
        if let Some(photo) = message.photo.as_mut() {
            if let Some(downloaded_path) = session.downloaded_photo_paths.get(&photo.file_id) {
                if Path::new(downloaded_path).exists() {
                    photo.local_path = Some(downloaded_path.clone());
                    photo.is_downloading_completed = true;
                    //has_downloaded_photo = true;
                }
            }
            let current_valid = photo
                .local_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .is_some_and(|p| Path::new(p).exists());
            if !current_valid {
                if let Some(staged_path) = new_id
                    .and_then(|id| session.photo_paths_by_message_id.get(&id))
                    .or_else(|| session.photo_paths_by_message_id.get(&old_id))
                {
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
                .filter(|p| !p.trim().is_empty())
                .is_some_and(|p| Path::new(p).exists());
            if !still_valid {
                if let Some(preserved_path) = previous_photo_path {
                    photo.local_path = Some(preserved_path);
                    photo.is_downloading_completed = true;
                } else if photo.file_id > 0 {
                    session.requested_photo_file_ids.remove(&photo.file_id);
                }
            }
            if let Some(valid_path) = photo
                .local_path
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty() && Path::new(p).exists())
            {
                photo.is_downloading_completed = true;
                //has_downloaded_photo = true;
                if photo.file_id > 0 {
                    session
                        .downloaded_photo_paths
                        .insert(photo.file_id, valid_path.to_owned());
                }
                if let Some(new_id) = new_id {
                    session
                        .photo_paths_by_message_id
                        .insert(new_id, std::path::PathBuf::from(valid_path));
                }
            }
        }
        session.message_store.replace(chat_id, old_id, message);
        (
            requested_users,
            session.message_store.ordered(),
            //has_downloaded_photo,
        )
    };
    //if has_downloaded_photo {
    //    if let Some(new_id) = new_id {
    //        if new_id != old_id {
    //            cleanup_photo_paths_for_message_ids(state, account_id, &[old_id]);
    //        }
    //    }
    //}
    request_sender_users(state, account_id, requested_user);
    request_missing_reply_messages(state, account_id, &messages);
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}

pub(crate) fn process_message_send_failed(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(message) = update.get("message") else {
        return;
    };
    let (Some(chat_id), Some(old_id)) = (
        message.get("chat_id").and_then(Value::as_i64),
        update.get("old_message_id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let mut ids = vec![old_id];
    if let Some(message_id) = message.get("id").and_then(Value::as_i64) {
        ids.push(message_id);
    }
    cleanup_photo_paths_for_message_ids(state, account_id, &ids);
    let messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        if let Some((mut message, _)) = prepare_message(session, message) {
            message.status = MessageStatus::Failed;
            if message.id == old_id {
                session.message_store.upsert(message);
            } else {
                session.message_store.replace(chat_id, old_id, message);
            }
        } else {
            session.message_store.mark_failed(chat_id, old_id);
        }
        session.message_store.ordered()
    };
    let error_detail = extract_send_error_message(update);
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.show_toast(&gettext_format(
            "Could not send message: {error}",
            &[("error", &error_detail)],
        ));
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}