use std::rc::Rc;

use gtk4::gio;
use gtk4::prelude::*;

use crate::app::state::ApplicationState;
use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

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