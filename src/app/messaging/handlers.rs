use std::rc::Rc;

use serde_json::{json, Value};

use crate::app::chats::{refresh_search_results, request_sender_users};
use crate::app::history::mark_messages_viewed;
use crate::app::media::{request_photo_downloads, request_video_downloads};
use crate::app::replies::request_missing_reply_messages;
use crate::app::state::ApplicationState;

use super::prepare::prepare_message;

pub(super) fn process_user_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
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

pub(super) fn process_message_content_update(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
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
        if let Some(photo_info) = message
            .as_ref()
            .and_then(|message| message.photo.as_ref())
            .map(|photo| (photo.file_id, photo.local_path.clone()))
        {
            let (file_id, existing_local_path) = photo_info;
            let has_valid_existing = existing_local_path
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .is_some_and(|p| std::path::Path::new(p).exists());

            if !has_valid_existing {
                if let Some(path) = (file_id > 0)
                    .then(|| session.downloaded_photo_paths.get(&file_id))
                    .flatten()
                    .cloned()
                    .or_else(|| {
                        session
                            .photo_paths_by_message_id
                            .get(&message_id)
                            .and_then(|p| p.exists().then(|| p.to_str().map(str::to_owned)).flatten())
                    })
                {
                    if file_id > 0 {
                        session
                            .downloaded_photo_paths
                            .insert(file_id, path.clone());
                    }
                    message = session
                        .message_store
                        .update_photo_file(file_id, &path)
                        .into_iter()
                        .find(|message| message.chat_id == chat_id && message.id == message_id);
                }
            }
        }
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

pub(super) fn process_new_message(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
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
            request_photo_downloads(state, account_id, &messages);
            request_video_downloads(state, account_id, &messages);
            state.main_view.set_messages(chat_id, &messages);
            mark_messages_viewed(state, account_id, chat_id, vec![message.id]);
        }
    }
    crate::app::notifications::show_new_message_notification(state, account_id, &message);
}

pub(super) fn process_deleted_messages(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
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