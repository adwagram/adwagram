use std::rc::Rc;

use serde_json::Value;

use crate::app::accounts::cancel_logout;
use crate::app::chats::is_current_search_request;
use crate::app::history::{parse_history_request, process_history_error};
use crate::app::media::remove_photo_file;
use crate::app::replies::parse_reply_target_request;
use crate::app::state::ApplicationState;
use crate::i18n::gettext;

use super::telegram_error_message;

pub(super) fn process_tdlib_error(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let code = update.get("code").and_then(Value::as_i64);
    let request = update.get("@extra").and_then(Value::as_str);
    let fallback_message = gettext("Unexpected TDLib error");
    let message = update
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(&fallback_message);
    let is_search_request =
        request.is_some_and(|request| request.starts_with("adwagram-search-"));
    let is_history_request =
        request.is_some_and(|request| request.starts_with("adwagram-history:"));
    let is_reply_request =
        request.is_some_and(|request| request.starts_with("adwagram-reply:"));
    let is_send_reply_request =
        request.is_some_and(|request| request.starts_with("adwagram-send-reply:"));
    let is_logout_request =
        request.is_some_and(|request| request.starts_with("adwagram-logout:"));
    if is_logout_request {
        cancel_logout(state, account_id);
    }

    let mut failed_photo_path = None;
    let mut failed_download_file_id = None;
    if let Some(request) = request {
        let mut sessions = state.sessions.borrow_mut();
        if let Some(session) = sessions.get_mut(account_id) {
            failed_photo_path = session.pending_photo_paths_by_extra.remove(request);
            let search_generation = request
                .strip_prefix("adwagram-search-local:")
                .or_else(|| request.strip_prefix("adwagram-search-server:"))
                .and_then(|generation| generation.parse::<u64>().ok());
            if search_generation == Some(session.search_generation) {
                if request.starts_with("adwagram-search-local:") {
                    session.local_search_sent = false;
                } else {
                    session.server_search_sent = false;
                }
            }
            if let Some(chat_id) = request
                .strip_prefix("adwagram-search-chat:")
                .and_then(|id| id.parse::<i64>().ok())
            {
                session.requested_chat_ids.remove(&chat_id);
            }
            if let Some(file_id) = request
                .strip_prefix("adwagram-photo-file:")
                .and_then(|id| id.parse::<i64>().ok())
            {
                session.requested_photo_file_ids.remove(&file_id);
                failed_download_file_id = Some(file_id);
            }
            if let Some(target) = parse_reply_target_request(request) {
                session.requested_reply_message_ids.remove(&target);
            }
            if is_send_reply_request {
                session.pending_reply_sends.remove(request);
            }
        }
    }

    if let Some(file_id) = failed_download_file_id {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.mark_video_download_stopped(file_id);
        }
    }
    if let Some(path) = failed_photo_path {
        remove_photo_file(&path);
    }

    if code == Some(404) && request == Some("adwagram-load-chats") {
        eprintln!("TDLib loadChats reached the end of the list ({account_id}): {message}");
    } else if is_search_request {
        eprintln!("TDLib chat search failed ({account_id}, code={code:?}): {message}");
    } else if is_history_request {
        eprintln!("TDLib chat history failed ({account_id}, code={code:?}): {message}");
    } else if is_reply_request {
        eprintln!("TDLib reply target lookup failed ({account_id}, code={code:?}): {message}");
    } else {
        eprintln!("Errore TDLib ({account_id}, request={request:?}, code={code:?}): {message}");
    }

    let history_error_handled = if is_history_request {
        request
            .and_then(parse_history_request)
            .is_some_and(|request| process_history_error(state, account_id, request, code))
    } else {
        false
    };
    let suppress_history_error =
        is_history_request && (!history_error_handled || code == Some(404));
    let show_search_error = is_search_request
        && code != Some(404)
        && request.is_some_and(|request| is_current_search_request(state, account_id, request));
    let is_active_account = state.active_account_id.borrow().as_str() == account_id;
    let is_visible_wizard = state.wizard_account_id.borrow().as_deref() == Some(account_id);

    if !(code == Some(404) && request == Some("adwagram-load-chats"))
        && !suppress_history_error
        && !is_reply_request
        && (!is_search_request || show_search_error)
        && (is_active_account || is_visible_wizard)
    {
        let message = telegram_error_message(code, message);
        if !is_search_request && is_visible_wizard {
            if let Some(session) = state.sessions.borrow().get(account_id) {
                session.wizard.show_error(&message);
            }
        } else {
            state.main_view.show_toast(&message);
        }
    }
}