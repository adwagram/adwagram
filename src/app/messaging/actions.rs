use std::rc::Rc;

use serde_json::json;

use crate::app::state::{ApplicationState, THUMBNAIL_DOWNLOAD_PRIORITY};
use crate::i18n::gettext;
use crate::telegram::messages::{build_delete_messages_payload, MessageItem};
use crate::ui::chat_view::MessageAction;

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
            let payload = build_delete_messages_payload(
                message.chat_id,
                &[message.id],
                revoke,
                None,
            );
            if let Err(error) = client.send(payload) {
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