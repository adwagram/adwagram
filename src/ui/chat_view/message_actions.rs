use gtk4::prelude::*;
use gtk4::{gio, MenuButton};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

use super::{MessageAction, MessageActionHandler};

pub(super) fn build_message_action_menu(
    message: &MessageItem,
    action_handler: &MessageActionHandler,
) -> MenuButton {
    let menu = gio::Menu::new();
    let action_group = gio::SimpleActionGroup::new();

    append_message_action(
        &menu,
        &action_group,
        &gettext("Reply"),
        "reply",
        MessageAction::Reply,
        message,
        action_handler,
    );
    append_message_action(
        &menu,
        &action_group,
        &gettext("Forward"),
        "forward",
        MessageAction::Forward,
        message,
        action_handler,
    );
    if message.is_outgoing && message.is_text {
        append_message_action(
            &menu,
            &action_group,
            &gettext("Edit"),
            "edit",
            MessageAction::Edit,
            message,
            action_handler,
        );
    }
    append_message_action(
        &menu,
        &action_group,
        &gettext("Delete"),
        "delete",
        MessageAction::Delete,
        message,
        action_handler,
    );

    let menu_button = MenuButton::builder()
        .icon_name("view-more-symbolic")
        .menu_model(&menu)
        .tooltip_text(gettext("Message actions"))
        .build();
    menu_button.insert_action_group("message", Some(&action_group));
    menu_button
}

fn append_message_action(
    menu: &gio::Menu,
    action_group: &gio::SimpleActionGroup,
    title: &str,
    action_name: &str,
    action: MessageAction,
    message: &MessageItem,
    handler: &MessageActionHandler,
) {
    let menu_action = gio::SimpleAction::new(action_name, None);
    let handler = handler.clone();
    let message = message.clone();
    menu_action.connect_activate(move |_, _| {
        handler(action, message.clone());
    });
    action_group.add_action(&menu_action);
    menu.append(Some(title), Some(&format!("message.{action_name}")));
}