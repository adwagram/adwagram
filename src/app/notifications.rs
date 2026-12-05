use std::path::Path;
use std::rc::Rc;

use gtk4::gio::{self, prelude::*};

use crate::app::state::ApplicationState;
use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageItem;

#[derive(Clone, Debug)]
pub(crate) struct IncomingNotificationData {
    pub account_id: String,
    pub chat_id: i64,
    pub chat_title: String,
    pub sender_name: Option<String>,
    pub is_group: bool,
    pub avatar_path: Option<String>,
    pub body: String,
}

pub(crate) fn notification_id(account_id: &str, chat_id: i64) -> String {
    format!("adwagram-chat:{account_id}:{chat_id}")
}
/* 
pub(crate) fn notification_excerpt(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let excerpt: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        format!("{excerpt}…")
    } else {
        excerpt
    }
}
*/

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

pub(crate) fn format_notification_body(message: &MessageItem, hide_content: bool) -> String {
    if hide_content {
        return gettext("New message");
    }

    if message.photo.is_some() {
        let caption = message.caption.as_deref().or(Some(message.text.as_str()));
        return format_with_caption(&gettext("Photo"), caption);
    }
    if message.video.is_some() {
        return format_with_caption(&gettext("Video"), message.caption.as_deref());
    }

    let excerpt = notification_excerpt(&message.text);
    if excerpt.is_empty() {
        gettext("New message")
    } else {
        excerpt
    }
}

fn format_with_caption(label: &str, caption: Option<&str>) -> String {
    let excerpt = caption.map(notification_excerpt).unwrap_or_default();
    if excerpt.is_empty() {
        label.to_owned()
    } else {
        gettext_format(
            "{label}: {caption}",
            &[("label", label), ("caption", &excerpt)],
        )
    }
}

pub(crate) fn show_new_message_notification(
    state: &Rc<ApplicationState>,
    account_id: &str,
    message: &MessageItem,
) {
    if message.is_outgoing {
        return;
    }

    let window_active = state.main_view.is_window_active();
    let is_active_account = state.active_account_id.borrow().as_str() == account_id;
    let hide_content = state.hide_notification_content.get();

    let data = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };

        let is_open_and_visible =
            window_active && is_active_account && session.open_chat_id == Some(message.chat_id);
        if is_open_and_visible {
            return;
        }

        let chat = session.chat_store.get(message.chat_id);
        if chat.as_ref().is_some_and(|c| c.is_muted) {
            return;
        }

        let chat_title = chat
            .as_ref()
            .map(|c| c.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| message.sender_name.clone());
        let is_group = chat.as_ref().is_some_and(|c| c.is_group);
        let avatar_path = chat.as_ref().and_then(|c| c.avatar_path.clone());

        let sender_name = (!message.sender_name.trim().is_empty())
            .then(|| message.sender_name.clone())
            .or_else(|| {
                message
                    .sender_user_id
                    .and_then(|uid| session.user_names.get(&uid).cloned())
            });

        IncomingNotificationData {
            account_id: account_id.to_owned(),
            chat_id: message.chat_id,
            chat_title,
            sender_name,
            is_group,
            avatar_path,
            body: format_notification_body(message, hide_content),
        }
    };

    send_desktop_notification(state.app.upcast_ref(), &data);
}

pub(crate) fn send_desktop_notification(app: &gio::Application, data: &IncomingNotificationData) {
    let title = if data.chat_title.trim().is_empty() {
        gettext("AdwaGram")
    } else {
        data.chat_title.clone()
    };

    let body = match (data.is_group, data.sender_name.as_deref()) {
        (true, Some(sender)) if !sender.trim().is_empty() && sender.trim() != title.trim() => {
            gettext_format(
                "{sender}: {message}",
                &[("sender", sender.trim()), ("message", &data.body)],
            )
        }
        _ => data.body.clone(),
    };

    let notification = gio::Notification::new(&title);
    notification.set_body(Some(&body));
    notification.set_priority(gio::NotificationPriority::Normal);

    if let Some(avatar_path) = data.avatar_path.as_deref().filter(|p| !p.trim().is_empty()) {
        let path = Path::new(avatar_path);
        if path.is_file() {
            let file = gio::File::for_path(path);
            let icon = gio::FileIcon::new(&file);
            notification.set_icon(&icon);
        }
    }

    notification.set_default_action_and_target_value(
        "app.open-chat",
        Some(&(data.account_id.clone(), data.chat_id).to_variant()),
    );

    let id = notification_id(&data.account_id, data.chat_id);
    app.send_notification(Some(&id), &notification);
}

pub(crate) fn withdraw_chat_notification(app: &gio::Application, account_id: &str, chat_id: i64) {
    let id = notification_id(account_id, chat_id);
    app.withdraw_notification(&id);
}