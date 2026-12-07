use std::fs;
use std::path::Path;
use std::rc::Rc;

use serde_json::{json, Value};

use crate::app::chats::request_sender_users;
use crate::app::helpers::{existing_local_path, is_active_account, refresh_open_chat_view};
use crate::app::messaging::prepare_message;
use crate::app::replies::request_missing_reply_messages;
use crate::app::state::{ApplicationState, THUMBNAIL_DOWNLOAD_PRIORITY, VIDEO_DOWNLOAD_PRIORITY};
use crate::telegram::messages::MessageItem;

fn send_download_file_request(
    state: &Rc<ApplicationState>,
    account_id: &str,
    file_id: i64,
    priority: i32,
    error_log_prefix: &str,
) {
    let client = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.client.clone());
    let Some(client) = client else {
        return;
    };

    if let Err(error) = client.send(json!({
        "@type": "downloadFile",
        "@extra": format!("adwagram-photo-file:{file_id}"),
        "file_id": file_id,
        "priority": priority,
        "offset": 0,
        "limit": 0,
        "synchronous": false
    })) {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.requested_photo_file_ids.remove(&file_id);
        }
        eprintln!("{error_log_prefix}: {error}");
    }
}

pub(crate) fn process_photo_send_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some(extra) = update.get("@extra").and_then(Value::as_str) else {
        return;
    };
    let (Some(chat_id), Some(message_id)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let (messages, requested_users, is_open_chat) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(path) = session.pending_photo_paths_by_extra.remove(extra) else {
            return;
        };
        let staged_path_str = path.to_str().and_then(|p| existing_local_path(Some(p)));
        session.photo_paths_by_message_id.insert(message_id, path);
        let Some((mut sent_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        if let Some(photo) = sent_message.photo.as_mut() {
            let resolved_path = existing_local_path(photo.local_path.as_deref()).or(staged_path_str);
            if let Some(valid_path) = resolved_path {
                photo.local_path = Some(valid_path.clone());
                photo.is_downloading_completed = true;
                if photo.file_id > 0 {
                    session
                        .downloaded_photo_paths
                        .insert(photo.file_id, valid_path);
                }
            }
        }
        session.message_store.upsert(sent_message);
        (
            session.message_store.ordered(),
            requested_users,
            session.open_chat_id == Some(chat_id),
        )
    };
    request_sender_users(state, account_id, requested_users);
    request_missing_reply_messages(state, account_id, &messages);
    if is_open_chat {
        refresh_open_chat_view(state, account_id, chat_id, &messages);
    }
}

pub(crate) fn remove_pending_photo_send(
    state: &Rc<ApplicationState>,
    account_id: &str,
    extra: Option<&str>,
    destination: &Path,
) {
    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        if let Some(extra) = extra {
            session.pending_photo_paths_by_extra.remove(extra);
            session.pending_reply_sends.remove(extra);
        }
    }
    remove_photo_file(destination);
}

pub(crate) fn remove_photo_file(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "Could not remove temporary photo {}: {error}",
                path.display()
            );
        }
    }
}

pub(crate) fn set_photo_request_path(request: &mut Value, path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or_else(|| "Photo cache path is not valid UTF-8".to_owned())?;
    let photo_path = request
        .pointer_mut("/input_message_content/photo/path")
        .ok_or_else(|| "Photo request did not contain a local file path".to_owned())?;
    *photo_path = json!(path);
    Ok(())
}

pub(crate) fn cleanup_photo_paths_for_message_ids(
    state: &Rc<ApplicationState>,
    account_id: &str,
    message_ids: &[i64],
) {
    let paths = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        message_ids
            .iter()
            .filter_map(|message_id| session.photo_paths_by_message_id.remove(message_id))
            .collect::<Vec<_>>()
    };
    for path in paths {
        remove_photo_file(&path);
    }
}

pub(crate) fn request_photo_downloads(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let file_ids = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        messages
            .iter()
            .filter_map(|message| message.photo.as_ref())
            .filter(|photo| !photo.is_downloading_completed)
            .map(|photo| photo.file_id)
            .filter(|&file_id| file_id > 0)
            .filter(|file_id| session.requested_photo_file_ids.insert(*file_id))
            .collect::<Vec<_>>()
    };

    for file_id in file_ids {
        send_download_file_request(
            state,
            account_id,
            file_id,
            16,
            "Impossibile scaricare una foto da Telegram",
        );
    }
}

pub(crate) fn process_photo_file(state: &Rc<ApplicationState>, account_id: &str, file: &Value) {
    let Some(file_id) = file.get("id").and_then(Value::as_i64) else {
        return;
    };
    let Some(path) = existing_local_path(file.pointer("/local/path").and_then(Value::as_str))
    else {
        return;
    };
    if !file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return;
    }

    let (updated_messages, old_staged_paths) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session
            .downloaded_photo_paths
            .insert(file_id, path.clone());
        session.requested_photo_file_ids.remove(&file_id);
        let updated = session.message_store.update_photo_file(file_id, &path);
        let staged = updated
            .iter()
            .filter_map(|msg| session.photo_paths_by_message_id.remove(&msg.id))
            .filter(|staged_path| staged_path.as_path() != Path::new(&path))
            .collect::<Vec<_>>();
        (updated, staged)
    };
    if is_active_account(state, account_id) {
        for message in &updated_messages {
            state.main_view.update_message(message);
        }
    }
    for staged_path in old_staged_paths {
        remove_photo_file(&staged_path);
    }
}

pub(crate) fn request_video_downloads(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let requests = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let mut downloads: Vec<(i64, i32)> = Vec::new();
        for message in messages {
            let Some(video) = message.video.as_ref() else {
                continue;
            };
            if let Some(thumb_id) = video.thumbnail_file_id.filter(|&id| id > 0) {
                if video.thumbnail_path.is_none()
                    && session.requested_photo_file_ids.insert(thumb_id)
                {
                    downloads.push((thumb_id, THUMBNAIL_DOWNLOAD_PRIORITY));
                }
            }
            if video.file_id > 0
                && !video.is_downloading_completed
                && session.requested_photo_file_ids.insert(video.file_id)
            {
                downloads.push((video.file_id, VIDEO_DOWNLOAD_PRIORITY));
            }
        }
        downloads
    };

    for (file_id, priority) in requests {
        send_download_file_request(
            state,
            account_id,
            file_id,
            priority,
            "Could not request video file download",
        );
    }
}

pub(crate) fn process_video_file(state: &Rc<ApplicationState>, account_id: &str, file: &Value) {
    let Some(file_id) = file.get("id").and_then(Value::as_i64).filter(|&id| id > 0) else {
        return;
    };
    let path = existing_local_path(file.pointer("/local/path").and_then(Value::as_str));
    let completed = file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let downloading_active = file
        .pointer("/local/is_downloading_active")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if !completed && !downloading_active && is_active_account(state, account_id) {
        state.main_view.mark_video_download_stopped(file_id);
    }

    let updated_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if completed || !downloading_active {
            session.requested_photo_file_ids.remove(&file_id);
        }
        if completed {
            if let Some(path) = path.as_deref() {
                let is_thumb = session.message_store.ordered().iter().any(|msg| {
                    msg.video
                        .as_ref()
                        .and_then(|v| v.thumbnail_file_id)
                        == Some(file_id)
                });
                if is_thumb {
                    session
                        .downloaded_photo_paths
                        .insert(file_id, path.to_owned());
                }
            }
        }
        session.message_store.update_video_download_state(
            file_id,
            path.as_deref(),
            downloading_active,
            completed,
        )
    };

    if is_active_account(state, account_id) {
        for message in &updated_messages {
            state.main_view.update_message(message);
        }
    }
}