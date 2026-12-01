use std::rc::Rc;

use libadwaita::prelude::*;
use serde_json::{json, Value};

use crate::app::accounts::{
    account_user, account_username, cancel_logout, complete_logout, process_connection_state, show_account_notice,
};
use crate::app::chats::{
    is_current_search_request, main_order_value, process_open_chat_response,
    process_search_chats_response, refresh_search_results, request_account_chat_list,
    request_user_profile,
};
use crate::app::history::{parse_history_request, process_history_error};
use crate::app::media::remove_photo_file;
use crate::app::messaging::{
    chat_id_from_update, process_message_update, process_outbox_read_update,
};
use crate::app::replies::{
    parse_reply_target_request,
};
use crate::app::state::ApplicationState;
use crate::i18n::{gettext, gettext_format};

pub(crate) fn process_update(state: &Rc<ApplicationState>, account_id: &str, update: Value) {
    let update_type = update.get("@type").and_then(Value::as_str);
    process_message_update(state, account_id, &update);
    if update_type == Some("updateConnectionState") {
        process_connection_state(state, account_id, &update);
    }

    if update_type == Some("chats")
        && update.get("@extra").and_then(Value::as_str) == Some("adwagram-initial-chat-list")
    {
        let chat_ids = update.get("chat_ids").and_then(Value::as_array);
        eprintln!(
            "TDLib getChats response ({account_id}): {} chat IDs",
            chat_ids.map_or(0, Vec::len)
        );
        let client = state
            .sessions
            .borrow()
            .get(account_id)
            .and_then(|session| session.client.clone());
        if let (Some(client), Some(chat_ids)) = (client, chat_ids) {
            let chat_count = chat_ids.len();
            for (index, chat_id) in chat_ids
                .iter()
                .enumerate()
                .filter_map(|(index, id)| id.as_i64().map(|id| (index, id)))
            {
                let fallback_order = (chat_count - index) as i64;
                if let Err(error) = client.send(json!({
                    "@type": "getChat",
                    "chat_id": chat_id,
                    "@extra": format!("adwagram-chat-snapshot:{fallback_order}")
                })) {
                    eprintln!("Impossibile caricare una chat iniziale: {error}");
                }
            }
        }
    }

    if update_type == Some("chats")
        && update
            .get("@extra")
            .and_then(Value::as_str)
            .is_some_and(|extra| extra.starts_with("adwagram-search-"))
    {
        process_search_chats_response(state, account_id, &update);
    }

    if update_type == Some("ok") {
        match update.get("@extra").and_then(Value::as_str) {
            Some("adwagram-load-chats") => {
                eprintln!("TDLib loadChats request accepted ({account_id})");
            }
            Some("adwagram-initial-chat-list") => {
                eprintln!("TDLib getChats request completed ({account_id})");
            }
            Some(extra) if extra.starts_with("adwagram-open-chat:") => {
                process_open_chat_response(state, account_id, extra);
            }
            _ => {}
        }
    }

    let is_chat_update = matches!(
        update_type,
        Some("chat")
            | Some("updateNewChat")
            | Some("updateChatPosition")
            | Some("updateChatLastMessage")
            | Some("updateChatTitle")
            | Some("updateChatNotificationSettings")
            | Some("updateChatPhoto")
            | Some("updateChatReadInbox")
            | Some("updateChatReadOutbox")
            | Some("updateUser")
    );
    let initial_snapshot_order = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(|extra| extra.strip_prefix("adwagram-chat-snapshot:"))
        .and_then(|order| order.parse::<i64>().ok());
    let updated_chat_id = chat_id_from_update(&update);
    let (applied_update, visible_count, updated_chats, user_to_request) = {
        let mut sessions = state.sessions.borrow_mut();
        if let Some(session) = sessions.get_mut(account_id) {
            let applied_update = match initial_snapshot_order {
                Some(order) => session
                    .chat_store
                    .apply_initial_chat_snapshot(&update, order),
                None => session.chat_store.apply_update(&update),
            };
            if update_type == Some("chat") {
                if let Some(chat_id) = update.get("id").and_then(Value::as_i64) {
                    session.requested_chat_ids.remove(&chat_id);
                }
            }
            if update_type == Some("updateUser") {
                if let Some(user_id) = update.pointer("/user/id").and_then(Value::as_i64) {
                    session.requested_user_ids.remove(&user_id);
                }
            }
            let user_to_request = updated_chat_id.and_then(|chat_id| {
                let user_id = session.chat_store.private_user_id(chat_id)?;
                (!session.chat_store.has_user_profile(user_id)
                    && session.requested_user_ids.insert(user_id))
                .then_some(user_id)
            });
            let chats = session.chat_store.ordered_chats();
            let visible_count = chats.len();
            (
                applied_update,
                visible_count,
                applied_update.then_some(chats),
                user_to_request,
            )
        } else {
            (false, 0, None, None)
        }
    };
    if let Some(user_id) = user_to_request {
        request_user_profile(state, account_id, user_id);
    }
    if is_chat_update {
        let order = main_order_value(&update)
            .map(Value::to_string)
            .unwrap_or_else(|| "missing".to_owned());
        eprintln!(
            "TDLib chat update ({account_id}): type={update_type:?}, applied={applied_update}, main_order={order}, snapshot_order={initial_snapshot_order:?}, visible={visible_count}"
        );
    }
    if let Some(chats) = updated_chats {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_chats(&chats);
            refresh_search_results(state, account_id);
            eprintln!(
                "GTK sidebar updated ({account_id}): rendered {} chat rows",
                chats.len()
            );
        }
    }
    if update_type == Some("updateChatReadOutbox") {
        process_outbox_read_update(state, account_id, &update);
    }

    if update.get("@extra").and_then(Value::as_str) == Some("adwagram-me") {
        if let Some(account_user) = account_user(&update) {
            let display_name = [
                account_user
                    .get("first_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                account_user
                    .get("last_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
            let username = account_username(account_user);
            let phone_number = account_user
                .get("phone_number")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let Err(error) = state.manager.borrow_mut().update_identity(
                account_id,
                (!display_name.is_empty()).then_some(display_name),
                username,
                phone_number,
            ) {
                eprintln!("Impossibile aggiornare il profilo account: {error}");
            }
        }
    }

    let auth_state = update
        .pointer("/authorization_state/@type")
        .and_then(Value::as_str);
    if let Some(auth_state) = auth_state {
        eprintln!("TDLib authorization state ({account_id}): {auth_state}");
        let (wizard, client, was_ready, logout_requested) = {
            let sessions = state.sessions.borrow();
            let Some(session) = sessions.get(account_id) else {
                return;
            };
            (
                session.wizard.clone(),
                session.client.clone(),
                session.ready,
                session.logout_requested,
            )
        };
        let is_ready = wizard.handle_authorization_state(&update);
        match auth_state {
            "authorizationStateLoggingOut" if logout_requested => {
                show_account_notice(state, account_id, &gettext("Disconnecting from Telegram…"))
            }
            "authorizationStateClosing" if logout_requested => {
                show_account_notice(state, account_id, &gettext("Closing the Telegram session…"))
            }
            "authorizationStateClosed" if logout_requested => {
                complete_logout(state, account_id);
                return;
            }
            _ => {}
        }
        if is_ready && !was_ready {
            if let Some(client) = client {
                if let Err(error) = client.send(json!({
                    "@type": "getMe",
                    "@extra": "adwagram-me"
                })) {
                    eprintln!("Impossibile caricare il profilo Telegram: {error}");
                }
                request_account_chat_list(&client);
            }
            eprintln!("TDLib authorization ready ({account_id}); requesting initial chat list");
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session.ready = true;
                session.wizard_requested = false;
            }
            if state.wizard_account_id.borrow().as_deref() == Some(account_id) {
                if state.active_account_id.borrow().as_str() != account_id {
                    state.main_view.clear_selection();
                }
                if let Err(error) = state.manager.borrow_mut().set_active(account_id) {
                    eprintln!("Impossibile selezionare l'account autenticato: {error}");
                }
                *state.active_account_id.borrow_mut() = account_id.to_owned();
                *state.wizard_account_id.borrow_mut() = None;
            }
            if state.active_account_id.borrow().as_str() == account_id {
                let chats = state
                    .sessions
                    .borrow()
                    .get(account_id)
                    .map(|session| session.chat_store.ordered_chats())
                    .unwrap_or_default();
                state.main_view.set_chats(&chats);
                state.window.set_content(Some(&state.main_view.widget));
                eprintln!(
                    "GTK sidebar shown ({account_id}): {} cached chat rows",
                    chats.len()
                );
            }
        }
    } else if update_type == Some("error") {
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
}

pub(crate) fn telegram_error_message(code: Option<i64>, message: &str) -> String {
    if code == Some(406) && message == "UPDATE_APP_TO_LOGIN" {
        return gettext(
            "Telegram rejected this login attempt with UPDATE_APP_TO_LOGIN (406). It requires a client update before login can continue.",
        );
    }

    match code {
        Some(code) => {
            let code = code.to_string();
            gettext_format(
                "Telegram error {code}: {message}",
                &[("code", &code), ("message", message)],
            )
        }
        None => gettext_format("Telegram error: {message}", &[("message", message)]),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        telegram_error_message,
    };
    use crate::app::{
        accounts::account_username,
        history::{parse_history_request, should_retry_initial_history},
        media::set_photo_request_path,
        messaging::{build_message_request, notification_excerpt},
    };
    use crate::ui::window::{
        AttachmentKind, AttachmentSubmission, ComposerMode, ComposerSubmission,
    };
    use serde_json::json;

    #[test]
    fn notification_excerpt_trims_and_limits_message_content() {
        assert_eq!(notification_excerpt("  hello  "), "hello");
        let long_text = "a".repeat(181);
        assert_eq!(notification_excerpt(&long_text).chars().count(), 181);
        assert!(notification_excerpt(&long_text).ends_with('…'));
    }

    #[test]
    fn builds_normal_reply_and_edit_requests_with_the_expected_tdlib_shapes() {
        let normal = build_message_request(
            7,
            &ComposerSubmission {
                text: "hello".to_owned(),
                mode: ComposerMode::Normal,
                attachment: None,
            },
        );
        assert_eq!(normal["@type"], "sendMessage");
        assert!(normal.get("reply_to").is_none());
        assert_eq!(
            normal.pointer("/input_message_content/text/text"),
            Some(&json!("hello"))
        );

        let reply = build_message_request(
            7,
            &ComposerSubmission {
                text: "answer".to_owned(),
                mode: ComposerMode::Reply(42),
                attachment: None,
            },
        );
        assert_eq!(
            reply.get("reply_to"),
            Some(&json!({
                "@type": "inputMessageReplyToMessage",
                "message_id": 42
            }))
        );

        let mut photo = build_message_request(
            7,
            &ComposerSubmission {
                text: String::new(),
                mode: ComposerMode::Reply(42),
                attachment: Some(AttachmentSubmission {
                    path: "/tmp/photo.png".to_owned(),
                    kind: AttachmentKind::Photo,
                    caption: "caption".to_owned(),
                }),
            },
        );
        assert_eq!(
            photo.pointer("/input_message_content/@type"),
            Some(&json!("inputMessagePhoto"))
        );
        assert_eq!(
            photo.pointer("/input_message_content/photo/@type"),
            Some(&json!("inputFileLocal"))
        );
        set_photo_request_path(
            &mut photo,
            std::path::Path::new("/cache/adwagram/outgoing/photo.jpg"),
        )
        .expect("replace photo path with the normalized JPEG");
        assert_eq!(
            photo.pointer("/input_message_content/photo/path"),
            Some(&json!("/cache/adwagram/outgoing/photo.jpg"))
        );
        assert_eq!(
            photo.pointer("/input_message_content/caption/text"),
            Some(&json!("caption"))
        );
        assert_eq!(photo.pointer("/reply_to/message_id"), Some(&json!(42)));

        let document = build_message_request(
            7,
            &ComposerSubmission {
                text: String::new(),
                mode: ComposerMode::Normal,
                attachment: Some(AttachmentSubmission {
                    path: "/tmp/document.pdf".to_owned(),
                    kind: AttachmentKind::Document,
                    caption: String::new(),
                }),
            },
        );
        assert_eq!(
            document.pointer("/input_message_content/@type"),
            Some(&json!("inputMessageDocument"))
        );
        assert_eq!(
            document.pointer("/input_message_content/document/path"),
            Some(&json!("/tmp/document.pdf"))
        );

        let edit = build_message_request(
            7,
            &ComposerSubmission {
                text: "edited".to_owned(),
                mode: ComposerMode::Edit(42),
                attachment: None,
            },
        );
        assert_eq!(edit["@type"], "editMessageText");
        assert_eq!(edit["message_id"], 42);
        assert_eq!(
            edit.pointer("/input_message_content/text/text"),
            Some(&json!("edited"))
        );
    }

    #[test]
    fn reads_current_and_legacy_telegram_usernames() {
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": ["active_name"],
                    "editable_username": "editable_name"
                }
            }))
            .as_deref(),
            Some("active_name")
        );
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": [],
                    "editable_username": "editable_name"
                }
            }))
            .as_deref(),
            Some("editable_name")
        );
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": [],
                    "editable_username": ""
                },
                "username": "legacy_name"
            }))
            .as_deref(),
            Some("legacy_name")
        );
    }

    #[test]
    fn explains_telegram_rejected_the_login_attempt() {
        assert_eq!(
            telegram_error_message(Some(406), "UPDATE_APP_TO_LOGIN"),
            "Telegram rejected this login attempt with UPDATE_APP_TO_LOGIN (406). It requires a client update before login can continue."
        );
    }

    #[test]
    fn keeps_other_telegram_errors_in_their_existing_format() {
        assert_eq!(
            telegram_error_message(Some(400), "PHONE_NUMBER_INVALID"),
            "Telegram error 400: PHONE_NUMBER_INVALID"
        );
    }

    #[test]
    fn parses_history_page_correlation_ids() {
        assert_eq!(
            parse_history_request("adwagram-history:42:3:8"),
            Some((42, 3, 8))
        );
        assert_eq!(parse_history_request("adwagram-history:42"), None);
        assert_eq!(parse_history_request("adwagram-history:bad:3:8"), None);
    }

    #[test]
    fn retries_a_single_message_initial_history_only_once() {
        assert!(should_retry_initial_history(false, 1, false));
        assert!(!should_retry_initial_history(false, 1, true));
        assert!(!should_retry_initial_history(false, 2, false));
        assert!(!should_retry_initial_history(true, 1, false));
    }
}