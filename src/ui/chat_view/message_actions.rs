use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Image, Label, MenuButton, Orientation, Popover};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

use super::{MessageAction, MessageActionHandler};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MessageActionMenuLayout {
    #[default]
    Vertical,
    HorizontalIcons,
}

pub(super) fn build_message_action_menu(
    message: &MessageItem,
    action_handler: &MessageActionHandler,
    layout: MessageActionMenuLayout,
) -> MenuButton {
    let popover = Popover::new();

    let is_horizontal = layout == MessageActionMenuLayout::HorizontalIcons;
    let orientation = if is_horizontal {
        Orientation::Horizontal
    } else {
        Orientation::Vertical
    };
    let spacing = if is_horizontal { 4 } else { 2 };

    let items_box = GtkBox::new(orientation, spacing);
    items_box.set_margin_top(6);
    items_box.set_margin_bottom(6);
    items_box.set_margin_start(6);
    items_box.set_margin_end(6);

    append_action_button(
        &items_box,
        &popover,
        &gettext("Reply"),
        "mail-reply-sender-symbolic",
        MessageAction::Reply,
        message,
        action_handler,
        false,
        is_horizontal,
    );
    append_action_button(
        &items_box,
        &popover,
        &gettext("Forward"),
        "mail-forward-symbolic",
        MessageAction::Forward,
        message,
        action_handler,
        false,
        is_horizontal,
    );
    if message.photo.is_some() || message.video.is_some() || message.document.is_some() {
        append_action_button(
            &items_box,
            &popover,
            &gettext("Download"),
            "folder-download-symbolic",
            MessageAction::DownloadMedia,
            message,
            action_handler,
            false,
            is_horizontal,
        );
    }
    if message.is_outgoing && message.is_text {
        append_action_button(
            &items_box,
            &popover,
            &gettext("Edit"),
            "document-edit-symbolic",
            MessageAction::Edit,
            message,
            action_handler,
            false,
            is_horizontal,
        );
    }
    append_action_button(
        &items_box,
        &popover,
        &gettext("Delete"),
        "user-trash-symbolic",
        MessageAction::Delete,
        message,
        action_handler,
        true,
        is_horizontal,
    );

    popover.set_child(Some(&items_box));

    MenuButton::builder()
        .icon_name("view-more-symbolic")
        .popover(&popover)
        .tooltip_text(gettext("Message actions"))
        .build()
}

fn append_action_button(
    container: &GtkBox,
    popover: &Popover,
    title: &str,
    icon_name: &str,
    action: MessageAction,
    message: &MessageItem,
    handler: &MessageActionHandler,
    destructive: bool,
    icon_only: bool,
) {
    let button = Button::new();
    button.set_has_frame(false);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(title));
    if destructive {
        button.add_css_class("destructive-action");
    }

    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(16);

    if icon_only {
        button.set_child(Some(&icon));
    } else {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        row.set_halign(Align::Start);

        let label = Label::new(Some(title));
        label.set_xalign(0.0);

        row.append(&icon);
        row.append(&label);
        button.set_child(Some(&row));
    }

    let popover_for_click = popover.clone();
    let handler_for_click = handler.clone();
    let message_for_click = message.clone();
    button.connect_clicked(move |_| {
        popover_for_click.popdown();
        handler_for_click(action, message_for_click.clone());
    });

    container.append(&button);
}

impl MessageActionMenuLayout {
    pub fn as_config_value(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::HorizontalIcons => "horizontal_icons",
        }
    }

    pub fn from_config_value(value: &str) -> Self {
        match value {
            "horizontal_icons" => Self::HorizontalIcons,
            _ => Self::Vertical,
        }
    }
}