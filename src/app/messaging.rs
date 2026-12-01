use std::collections::HashSet;
use std::rc::Rc;
use std::thread;

use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::glib;
use serde_json::{json, Value};

use crate::app::chats::{refresh_search_results, request_sender_users};
use crate::app::history::{mark_messages_viewed, process_history_response};
use crate::app::media::{
    cleanup_photo_paths_for_message_ids, remove_pending_photo_send, remove_photo_file,
    process_photo_file, process_photo_send_response, process_video_file, request_photo_downloads, request_video_downloads, set_photo_request_path,
};
use crate::app::replies::{process_reply_message_response, process_reply_send_response, request_missing_reply_messages};
use crate::app::state::{AccountSession, ApplicationState, ReplyPreview, THUMBNAIL_DOWNLOAD_PRIORITY};
use crate::i18n::{gettext, gettext_format};
use crate::telegram::attachments::{photo_output_path, prepare_photo_as_jpeg};
use crate::telegram::messages::{MessageItem, MessageStatus};
use crate::ui::chat_view::MessageAction;
use crate::ui::window::{AttachmentKind, ComposerMode, ComposerSubmission};

pub(crate) fn chat_id_from_update(update: &Value) -> Option<i64> {
    match update.get("@type").and_then(Value::as_str) {
        Some("chat") => update.get("id").and_then(Value::as_i64),
        Some("updateNewChat") => update.pointer("/chat/id").and_then(Value::as_i64),
        Some(
            "updateChatPosition"
            | "updateChatLastMessage"
            | "updateChatTitle"
            | "updateChatNotificationSettings"
            | "updateChatPhoto"
            | "updateChatReadInbox"
            | "updateChatReadOutbox",
        ) => update.get("chat_id").and_then(Value::as_i64),
        _ => None,
    }
}

pub(crate) fn send_message(state: &Rc<ApplicationState>, submission: &ComposerSubmission) -> bool {
    if submission.attachment.is_some() && matches!(submission.mode, ComposerMode::Edit(_)) {
        eprintln!("Attachments cannot be sent while editing a message");
        return false;
    }
    let account_id = state.active_account_id.borrow().clone();
    let photo_destination = if submission
        .attachment
        .as_ref()
        .is_some_and(|attachment| attachment.kind == AttachmentKind::Photo)
    {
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
    let (client, mut request, pending_reply_extra, photo_extra) = {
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
        let source = attachment.path.clone();
        let Some(extra) = photo_extra else {
            remove_pending_photo_send(
                state,
                &account_id,
                pending_reply_extra.as_deref(),
                &destination,
            );
            return false;
        };
        let weak_state = Rc::downgrade(state);
        let completion_extra = extra.clone();
        let completion_account_id = account_id.clone();
        let completion_destination = destination.clone();
        let (completion_sender, completion_receiver) = async_channel::bounded(1);
        glib::MainContext::default().spawn_local(async move {
            let result = completion_receiver.recv().await;
            let error = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => error,
                Err(error) => format!("Photo preparation task stopped unexpectedly: {error}"),
            };
            if let Some(state) = weak_state.upgrade() {
                remove_pending_photo_send(
                    &state,
                    &completion_account_id,
                    Some(&completion_extra),
                    &completion_destination,
                );
                state.main_view.show_toast(&gettext_format(
                    "Could not prepare or queue photo: {error}",
                    &[("error", &error)],
                ));
            } else {
                remove_photo_file(&completion_destination);
            }
        });

        let worker_client = client.as_ref().clone();
        let worker_sender = completion_sender.clone();
        let spawn_result = thread::Builder::new()
            .name("adwagram-photo-prepare".to_owned())
            .spawn(move || {
                let result = prepare_photo_as_jpeg(std::path::Path::new(&source), &destination)
                    .and_then(|()| {
                        set_photo_request_path(&mut request, &destination)?;
                        worker_client.send(request)
                    });
                let _ = worker_sender.send_blocking(result);
            });
        if let Err(error) = spawn_result {
            let _ = completion_sender
                .try_send(Err(format!("Could not start image preparation: {error}")));
        }
        return true;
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
    match submission.mode {
        ComposerMode::Edit(message_id) => json!({
            "@type": "editMessageText",
            "chat_id": chat_id,
            "message_id": message_id,
            "input_message_content": {
                "@type": "inputMessageText",
                "text": {
                    "@type": "formattedText",
                    "text": submission.text.clone()
                }
            }
        }),
        mode => {
            let input_message_content = match submission.attachment.as_ref() {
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
                        AttachmentKind::Photo => json!({
                            "@type": "inputMessagePhoto",
                            "photo": input_file,
                            "caption": caption
                        }),
                        AttachmentKind::Video => json!({
                            "@type": "inputMessageVideo",
                            "video": input_file,
                            "caption": caption,
                            "supports_streaming": true
                        }),
                        AttachmentKind::Document => json!({
                            "@type": "inputMessageDocument",
                            "document": input_file,
                            "caption": caption
                        }),
                    }
                }
                None => json!({
                    "@type": "inputMessageText",
                    "text": {
                        "@type": "formattedText",
                        "text": submission.text.clone()
                    }
                }),
            };
            let mut request = json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
                "input_message_content": input_message_content
            });
            if let ComposerMode::Reply(message_id) = mode {
                request["reply_to"] = json!({
                    "@type": "inputMessageReplyToMessage",
                    "message_id": message_id
                });
            }
            request
        }
    }
}

pub(crate) fn handle_message_action(
    state: &Rc<ApplicationState>,
    action: MessageAction,
    message: MessageItem,
) {
    let account_id = state.active_account_id.borrow().clone();
    let client = state
        .sessions
        .borrow()
        .get(&account_id)
        .and_then(|session| session.client.clone());
    let Some(client) = client else {
        return;
    };

    match action {
        MessageAction::Reply => state.main_view.begin_reply(&message),
        MessageAction::Edit => {
            if message.is_outgoing && message.is_text {
                state.main_view.begin_edit(&message);
            }
        }
        MessageAction::DeleteFor(revoke) => {
            if let Err(error) = client.send(json!({
                "@type": "deleteMessages",
                "chat_id": message.chat_id,
                "message_ids": [message.id],
                "revoke": revoke
            })) {
                eprintln!("Impossibile eliminare il messaggio: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not delete the message."));
            }
        }
        MessageAction::ForwardTo(destination_chat_id) => {
            if let Err(error) = client.send(json!({
                "@type": "forwardMessages",
                "chat_id": destination_chat_id,
                "from_chat_id": message.chat_id,
                "message_ids": [message.id],
                "options": {
                    "@type": "messageSendOptions",
                    "disable_notification": false,
                    "from_background": false
                },
                "send_copy": false,
                "remove_caption": false
            })) {
                eprintln!("Impossibile inoltrare il messaggio: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not forward the message."));
            } else {
                state.main_view.show_toast(&gettext("Message forwarded."));
            }
        }
        MessageAction::DownloadVideo => {
            let Some(video) = message.video.as_ref() else {
                return;
            };
            if video.file_id <= 0 || video.is_downloading_completed {
                return;
            }
            let should_send = state
                .sessions
                .borrow_mut()
                .get_mut(&account_id)
                .is_some_and(|session| session.requested_photo_file_ids.insert(video.file_id));
            if !should_send {
                return;
            }
            if let Err(error) = client.send(json!({
                "@type": "downloadFile",
                "@extra": format!("adwagram-photo-file:{}", video.file_id),
                "file_id": video.file_id,
                "priority": THUMBNAIL_DOWNLOAD_PRIORITY,
                "offset": 0,
                "limit": 0,
                "synchronous": false
            })) {
                if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                    session.requested_photo_file_ids.remove(&video.file_id);
                }
                if state.active_account_id.borrow().as_str() == account_id {
                    state.main_view.mark_video_download_stopped(video.file_id);
                }
                eprintln!("Could not start video download: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not start video download."));
            }
        }
        MessageAction::CancelVideoDownload => {
            let Some(video) = message.video.as_ref() else {
                return;
            };
            if video.file_id <= 0 || video.is_downloading_completed {
                return;
            }
            if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                session.requested_photo_file_ids.remove(&video.file_id);
            }
            if state.active_account_id.borrow().as_str() == account_id {
                state.main_view.mark_video_download_stopped(video.file_id);
            }
            if let Err(error) = client.send(json!({
                "@type": "cancelDownloadFile",
                "@extra": format!("adwagram-cancel-video:{}", video.file_id),
                "file_id": video.file_id,
                "only_if_pending": false
            })) {
                eprintln!("Could not cancel video download: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not cancel video download."));
            }
        }
        MessageAction::Delete => {}
        MessageAction::Forward => {}
    }
}

pub(crate) fn process_message_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    match update.get("@type").and_then(Value::as_str) {
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-reply:")) =>
        {
            process_reply_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-photo:")) =>
        {
            process_photo_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-reply:")) =>
        {
            process_reply_message_response(state, account_id, update);
        }
        Some("user") => process_user_response(state, account_id, update),
        Some("updateUser") => {
            if let Some(user) = update.get("user") {
                process_user_response(state, account_id, user);
            }
        }
        Some("messages") => process_history_response(state, account_id, update),
        Some("updateNewMessage") => process_new_message(state, account_id, update),
        Some("updateMessageSendSucceeded") => {
            process_message_send_succeeded(state, account_id, update)
        }
        Some("updateMessageSendFailed") => process_message_send_failed(state, account_id, update),
        Some("updateDeleteMessages") => process_deleted_messages(state, account_id, update),
        Some("updateMessageContent") => process_message_content_update(state, account_id, update),
        Some("updateFile") => {
            if let Some(file) = update.get("file") {
                process_photo_file(state, account_id, file);
                process_video_file(state, account_id, file);
            }
        }
        Some("file")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-photo-file:")) =>
        {
            process_photo_file(state, account_id, update);
            process_video_file(state, account_id, update);
        }
        _ => {}
    }
}

pub(crate) fn process_user_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(user_id) = update.get("id").and_then(Value::as_i64) else {
        return;
    };
    let name = [
        update
            .get("first_name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        update
            .get("last_name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let name = if name.is_empty() {
        update
            .pointer("/usernames/active_usernames/0")
            .and_then(Value::as_str)
            .or_else(|| {
                update
                    .pointer("/usernames/editable_username")
                    .and_then(Value::as_str)
            })
            .or_else(|| update.get("username").and_then(Value::as_str))
            .filter(|username| !username.trim().is_empty())
            .map(|username| format!("@{}", username.trim().trim_start_matches('@')))
    } else {
        Some(name)
    };
    let (chat_id, messages, updated_chat_list) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.chat_store.apply_user(update);
        session.requested_user_ids.remove(&user_id);
        if let Some(name) = name.as_ref() {
            session.user_names.insert(user_id, name.clone());
            session.message_store.update_sender_name(user_id, name);
        }
        let changed_service_messages = session
            .message_store
            .refresh_service_messages_for_user(user_id, &session.user_names);
        for message in changed_service_messages {
            session.chat_store.update_last_message_preview_if_id(
                message.chat_id,
                message.id,
                &message.text,
            );
        }
        (
            session.open_chat_id,
            session.message_store.ordered(),
            session.chat_store.ordered_chats(),
        )
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_chats(&updated_chat_list);
        refresh_search_results(state, account_id);
    }
    if let Some(chat_id) = chat_id {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_messages(chat_id, &messages);
            request_photo_downloads(state, account_id, &messages);
            request_video_downloads(state, account_id, &messages);
        }
    }
}

pub(crate) fn process_message_content_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let (Some(chat_id), Some(message_id), Some(content)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("message_id").and_then(Value::as_i64),
        update.get("new_content"),
    ) else {
        return;
    };
    let (message, is_open_chat, updated_chats, requested_users) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let mut message = session.message_store.update_content_with_user_names(
            chat_id,
            message_id,
            content,
            &session.user_names,
        );
        if let Some(file_id) = message
            .as_ref()
            .and_then(|message| message.photo.as_ref())
            .map(|photo| photo.file_id)
        {
            if let Some(path) = session.downloaded_photo_paths.get(&file_id) {
                message = session
                    .message_store
                    .update_photo_file(file_id, path)
                    .into_iter()
                    .find(|message| message.chat_id == chat_id && message.id == message_id);
            }
        }
        if let Some(thumb_id) = message
            .as_ref()
            .and_then(|message| message.video.as_ref())
            .and_then(|video| video.thumbnail_file_id)
        {
            if let Some(path) = session.downloaded_photo_paths.get(&thumb_id) {
                message = session
                    .message_store
                    .update_video_file(thumb_id, path, true)
                    .into_iter()
                    .find(|message| message.chat_id == chat_id && message.id == message_id);
            }
        }
        let preview_updated = session
            .chat_store
            .update_last_message_content(chat_id, message_id, content);
        let requested_users = message
            .as_ref()
            .into_iter()
            .flat_map(|message| message.service_user_ids.iter().copied())
            .filter(|user_id| {
                !session.user_names.contains_key(user_id)
                    && session.requested_user_ids.insert(*user_id)
            })
            .collect();
        (
            message,
            session.open_chat_id == Some(chat_id),
            preview_updated.then(|| session.chat_store.ordered_chats()),
            requested_users,
        )
    };
    request_sender_users(state, account_id, requested_users);

    if state.active_account_id.borrow().as_str() != account_id {
        return;
    }
    if is_open_chat {
        if let Some(message) = message.as_ref() {
            state.main_view.update_message(message);
            request_photo_downloads(state, account_id, std::slice::from_ref(message));
            request_video_downloads(state, account_id, std::slice::from_ref(message));
        }
    }
    if let Some(chats) = updated_chats {
        state.main_view.set_chats(&chats);
        refresh_search_results(state, account_id);
    }
}

pub(crate) fn process_outbox_read_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(chat_id) = update.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let changed_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let last_read_message_id = session
            .chat_store
            .last_read_outbox_message_id(chat_id)
            .unwrap_or_default();
        session
            .message_store
            .mark_read_through(chat_id, last_read_message_id)
    };
    if state.active_account_id.borrow().as_str() == account_id {
        for message in &changed_messages {
            state.main_view.update_message(message);
        }
    }
}

pub(crate) fn process_new_message(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(message) = update.get("message") else {
        return;
    };
    let Some(chat_id) = message.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let (message, requested_users, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some((message, requested_users)) = prepare_message(session, message) else {
            return;
        };
        let messages = if session.open_chat_id == Some(chat_id) {
            session.message_store.upsert(message.clone());
            Some(session.message_store.ordered())
        } else {
            None
        };
        (message, requested_users, messages)
    };
    request_sender_users(state, account_id, requested_users);
    if let Some(messages) = messages {
        request_missing_reply_messages(state, account_id, &messages);
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_messages(chat_id, &messages);
            request_photo_downloads(state, account_id, &messages);
            request_video_downloads(state, account_id, &messages);
        }
        if state.active_account_id.borrow().as_str() == account_id {
            mark_messages_viewed(state, account_id, chat_id, vec![message.id]);
        }
    }
    show_new_message_notification(state, account_id, &message);
}

pub(crate) fn show_new_message_notification(
    state: &Rc<ApplicationState>,
    account_id: &str,
    message: &MessageItem,
) {
    if message.is_outgoing {
        return;
    }

    let (chat, hide_content) = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };
        (
            session.chat_store.get(message.chat_id).cloned(),
            state.hide_notification_content.get(),
        )
    };
    if chat.as_ref().is_some_and(|chat| chat.is_muted)
        || (state.window.is_active()
            && state.active_account_id.borrow().as_str() == account_id
            && state.main_view.is_chat_selected(message.chat_id))
    {
        return;
    }

    let title =
        if chat.as_ref().is_some_and(|chat| chat.is_group) && !message.sender_name.is_empty() {
            message.sender_name.clone()
        } else {
            chat.as_ref()
                .map(|chat| chat.title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| {
                    if message.sender_name.is_empty() {
                        gettext("New message")
                    } else {
                        message.sender_name.clone()
                    }
                })
        };
    let body = if hide_content {
        gettext("New message")
    } else {
        notification_excerpt(&message.text)
    };
    let notification = gio::Notification::new(&title);
    notification.set_body(Some(&body));
    notification.set_default_action_and_target_value(
        "app.open-chat",
        Some(&(account_id.to_owned(), message.chat_id).to_variant()),
    );
    if let Some(path) = chat.as_ref().and_then(|chat| chat.avatar_path.as_deref()) {
        let icon = gio::FileIcon::new(&gio::File::for_path(path));
        notification.set_icon(&icon);
    }
    state.app.send_notification(
        Some(&message_notification_id(account_id, message.chat_id)),
        &notification,
    );
}

pub(crate) fn notification_excerpt(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return gettext("New message");
    }
    let mut excerpt: String = text.chars().take(180).collect();
    if text.chars().count() > 180 {
        excerpt.push('…');
    }
    excerpt
}

pub(crate) fn message_notification_id(account_id: &str, chat_id: i64) -> String {
    format!("adwagram-{account_id}-chat-{chat_id}")
}

pub(crate) fn process_message_send_succeeded(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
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
    let mut ids = vec![old_id];
    if let Some(new_id) = new_id {
        ids.push(new_id);
    }
    cleanup_photo_paths_for_message_ids(state, account_id, &ids);
    let (requested_user, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let Some((message, requested_users)) = prepare_message(session, message) else {
            return;
        };
        session.message_store.replace(chat_id, old_id, message);
        (requested_users, session.message_store.ordered())
    };
    request_sender_users(state, account_id, requested_user);
    request_missing_reply_messages(state, account_id, &messages);
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}

pub(crate) fn process_message_send_failed(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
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
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}

pub(crate) fn process_deleted_messages(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    if update.get("from_cache").and_then(Value::as_bool) != Some(false) {
        return;
    }
    let (Some(chat_id), Some(message_ids)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("message_ids").and_then(Value::as_array),
    ) else {
        return;
    };
    let (deleted_message_ids, is_open_chat, last_message_deleted, updated_chats) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let deleted_message_ids: Vec<_> = message_ids.iter().filter_map(Value::as_i64).collect();
        if deleted_message_ids.is_empty() {
            return;
        }
        let last_message_deleted = session
            .chat_store
            .clear_last_message_if_deleted(chat_id, &deleted_message_ids);
        let is_open_chat = session.open_chat_id == Some(chat_id);
        let messages = if is_open_chat {
            session.message_store.remove(chat_id, &deleted_message_ids);
            session.message_store.ordered()
        } else {
            Vec::new()
        };
        if last_message_deleted {
            if let Some(last_message) = messages.last() {
                session.chat_store.update_last_message_preview(
                    chat_id,
                    last_message.id,
                    &last_message.text,
                );
            }
        }
        (
            deleted_message_ids,
            is_open_chat,
            last_message_deleted,
            last_message_deleted.then(|| session.chat_store.ordered_chats()),
        )
    };
    if state.active_account_id.borrow().as_str() == account_id {
        if is_open_chat {
            state
                .main_view
                .remove_messages(chat_id, &deleted_message_ids);
        }
        if let Some(chats) = updated_chats {
            state.main_view.set_chats(&chats);
            refresh_search_results(state, account_id);
        }
    }
    if last_message_deleted {
        let client = state
            .sessions
            .borrow()
            .get(account_id)
            .and_then(|session| session.client.clone());
        if let Some(client) = client {
            if let Err(error) = client.send(json!({
                "@type": "getChat",
                "@extra": format!("adwagram-delete-refresh:{chat_id}"),
                "chat_id": chat_id
            })) {
                eprintln!("Impossibile aggiornare l'anteprima della chat eliminata: {error}");
            }
        }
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

