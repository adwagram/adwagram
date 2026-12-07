use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Label, ListBoxRow, Orientation, Picture};

use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus};

use super::document::{build_document_widgets, update_document_display};
use super::message_actions::{build_message_action_menu, MessageActionMenuLayout};
use super::photo::{build_photo_widgets, update_photo_display};
use super::video::{build_video_widgets, update_video_display};
use super::MessageActionHandler;

#[derive(Clone)]
pub(super) struct MessageRow {
    pub(super) widget: ListBoxRow,
    pub(super) reply_container: GtkBox,
    pub(super) reply_sender: Label,
    pub(super) forward_label: Label,
    pub(super) reply_text: Label,
    pub(super) text: Label,
    pub(super) photo_container: GtkBox,
    pub(super) photo: Picture,
    pub(super) photo_placeholder: Label,
    pub(super) photo_path: Rc<RefCell<Option<String>>>,
    pub(super) video_container: GtkBox,
    pub(super) video_thumbnail: Picture,
    pub(super) video_thumbnail_path: Rc<RefCell<Option<String>>>,
    pub(super) video_meta: Label,
    pub(super) video_open_button: gtk4::Button,
    pub(super) video_cancel_button: gtk4::Button,
    pub(super) video_path: Rc<RefCell<Option<String>>>,
    pub(super) document_container: GtkBox,
    pub(super) document_preview: Picture,
    pub(super) document_badge: GtkBox,
    pub(super) document_badge_icon: gtk4::Image,
    pub(super) document_badge_label: Label,
    pub(super) document_title: Label,
    pub(super) document_meta: Label,
    pub(super) document_path: Rc<RefCell<Option<String>>>,
    pub(super) current_message: Rc<RefCell<MessageItem>>,
    pub(super) edited: Label,
    pub(super) status: Option<Label>,
}

pub(super) fn is_emoji_only(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let has_emoji_symbol = text
        .chars()
        .any(|character| !character.is_ascii() && !character.is_alphanumeric());
    let has_keycap = text.contains('\u{20e3}');
    has_emoji_symbol
        && text.chars().all(|character| {
            !character.is_alphanumeric() || (has_keycap && character.is_ascii_digit())
        })
}

pub(super) fn build_message_bubble(
    message: &MessageItem,
    action_handler: Option<MessageActionHandler>,
    active_video_downloads: Rc<RefCell<HashSet<i64>>>,
    action_menu_layout: MessageActionMenuLayout,
) -> MessageRow {
    let row = ListBoxRow::new();
    row.set_selectable(false);
    row.set_activatable(false);

    let alignment = GtkBox::new(Orientation::Horizontal, 0);
    alignment.set_hexpand(true);
    alignment.set_margin_top(3);
    alignment.set_margin_bottom(3);
    alignment.set_margin_start(12);
    alignment.set_margin_end(12);

    let bubble = GtkBox::new(Orientation::Vertical, 4);
    bubble.add_css_class("message-bubble");
    let is_service = message.service_action.is_some();
    if is_service {
        bubble.add_css_class("service-event");
    } else if message.is_outgoing {
        bubble.add_css_class("outgoing");
    } else {
        bubble.add_css_class("incoming");
    }
    bubble.set_halign(if is_service {
        Align::Center
    } else if message.is_outgoing {
        Align::End
    } else {
        Align::Start
    });

    if !is_service && !message.is_outgoing && !message.sender_name.is_empty() {
        let sender = Label::new(Some(&message.sender_name));
        sender.set_xalign(0.0);
        sender.add_css_class("heading");
        sender.add_css_class("caption");
        bubble.append(&sender);
    }

    let forward_label = Label::new(None);
    forward_label.set_xalign(0.0);
    forward_label.add_css_class("caption");
    forward_label.add_css_class("dim-label");
    forward_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    set_forward_label(&forward_label, message);
    bubble.append(&forward_label);

    let reply_container = GtkBox::new(Orientation::Vertical, 2);
    reply_container.add_css_class("reply-reference");
    let reply_sender = Label::new(None);
    reply_sender.set_xalign(0.0);
    reply_sender.add_css_class("caption");
    reply_sender.add_css_class("heading");
    let reply_text = Label::new(None);
    reply_text.set_xalign(0.0);
    reply_text.set_wrap(true);
    reply_text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    reply_text.set_max_width_chars(55);
    reply_container.append(&reply_sender);
    reply_container.append(&reply_text);
    set_reply_reference(&reply_container, &reply_sender, &reply_text, message);
    bubble.append(&reply_container);

    let text = Label::new(None);
    text.set_xalign(0.0);
    text.set_wrap(true);
    text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    text.set_max_width_chars(60);
    text.set_selectable(true);
    text.add_css_class("message-text");
    set_message_text(&text, message);

    let current_message: Rc<RefCell<MessageItem>> = Rc::new(RefCell::new(message.clone()));
    let photo_widgets = build_photo_widgets();
    let video_widgets = build_video_widgets(
        &row,
        &current_message,
        action_handler.clone(),
        &active_video_downloads,
    );
    let document_widgets = build_document_widgets(&current_message, action_handler.clone());
    bubble.append(&photo_widgets.container);
    bubble.append(&video_widgets.container);
    bubble.append(&document_widgets.container);
    bubble.append(&text);

    let row = MessageRow {
        widget: row,
        reply_container,
        reply_sender,
        forward_label,
        reply_text,
        text,
        photo_container: photo_widgets.container,
        photo: photo_widgets.picture,
        photo_placeholder: photo_widgets.placeholder,
        photo_path: photo_widgets.path,
        video_container: video_widgets.container,
        video_thumbnail: video_widgets.thumbnail,
        video_thumbnail_path: video_widgets.thumbnail_path,
        video_meta: video_widgets.meta,
        video_open_button: video_widgets.open_button,
        video_cancel_button: video_widgets.cancel_button,
        video_path: video_widgets.path,
        document_container: document_widgets.container,
        document_preview: document_widgets.preview,
        document_badge: document_widgets.badge,
        document_badge_icon: document_widgets.badge_icon,
        document_badge_label: document_widgets.badge_label,
        document_title: document_widgets.title,
        document_meta: document_widgets.meta,
        document_path: document_widgets.path,
        current_message,
        edited: Label::new(None),
        status: None,
    };
    update_photo_display(&row, message);
    update_video_display(&row, message, &active_video_downloads);
    update_document_display(&row, message);

    let metadata = GtkBox::new(Orientation::Horizontal, 6);
    metadata.set_halign(Align::End);
    metadata.add_css_class("message-metadata");
    let edited = Label::new(Some(&gettext("Edited")));
    edited.add_css_class("caption");
    edited.set_visible(message.is_edited);
    metadata.append(&edited);

    let status = message.is_outgoing.then(|| {
        let status = Label::new(Some(&status_text(message.status)));
        status.add_css_class("caption");
        metadata.append(&status);
        status
    });
    let time = Label::new(Some(&message.formatted_time()));
    time.add_css_class("caption");
    metadata.append(&time);

    if let Some(action_handler) = action_handler {
        let menu_button = build_message_action_menu(message, &action_handler, action_menu_layout);
        metadata.append(&menu_button);
    }
    bubble.append(&metadata);

    if is_service {
        alignment.append(&bubble);
    } else if message.is_outgoing {
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        alignment.append(&spacer);
        alignment.append(&bubble);
    } else {
        alignment.append(&bubble);
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        alignment.append(&spacer);
    }

    row.widget.set_child(Some(&alignment));
    let mut row = row;
    row.edited = edited;
    row.status = status;
    row
}

pub(super) fn set_forward_label(label: &Label, message: &MessageItem) {
    match message
        .forwarded_from
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(sender) => {
            label.set_text(&crate::i18n::gettext_format(
                "Forwarded from {sender}",
                &[("sender", sender)],
            ));
            label.set_visible(true);
        }
        None => {
            label.set_text("");
            label.set_visible(false);
        }
    }
}

pub(super) fn set_reply_reference(
    container: &GtkBox,
    sender: &Label,
    text: &Label,
    message: &MessageItem,
) {
    if !message
        .reply_to_message_id
        .is_some_and(|message_id| message_id > 0)
    {
        container.set_visible(false);
        sender.set_text("");
        text.set_text("");
        text.set_visible(false);
        return;
    }

    let default_sender = gettext("Reply to message");
    let sender_label = message
        .reply_to_sender
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_sender.as_str());
    sender.set_text(sender_label);
    sender.set_visible(true);

    let reply_text = message
        .reply_to_text
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match reply_text {
        Some(value) => {
            text.set_text(value);
            text.set_visible(true);
        }
        None => {
            text.set_text("");
            text.set_visible(false);
        }
    }
    container.set_visible(true);
}

pub(super) fn set_message_text(label: &Label, message: &MessageItem) {
    if message.photo.is_some() || message.video.is_some() || message.document.is_some() {
        label.remove_css_class("emoji-only");
        let caption = message.caption.as_deref().filter(|c| !c.trim().is_empty());
        label.set_text(caption.unwrap_or_default());
        label.set_visible(caption.is_some());
    } else {
        if is_emoji_only(&message.text) {
            label.add_css_class("emoji-only");
        } else {
            label.remove_css_class("emoji-only");
        }
        label.set_text(&message.text);
        label.set_visible(true);
    }
}

pub(super) fn status_text(status: MessageStatus) -> String {
    match status {
        MessageStatus::Sending => gettext("Sending"),
        MessageStatus::Sent => gettext("Sent"),
        MessageStatus::Read => gettext("Read"),
        MessageStatus::Failed => gettext("Failed"),
    }
}
