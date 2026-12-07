use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gio;
use gtk4::gio::prelude::*;

use crate::app::actions::APP_ID;
use crate::ui::chat_view::MessageActionMenuLayout;

const KEY_SEND_ON_ENTER: &str = "send-on-enter";
const KEY_HIDE_NOTIFICATION_CONTENT: &str = "hide-notification-content";
const KEY_MESSAGE_ACTION_LAYOUT: &str = "message-action-layout";

pub type SharedSettings = Rc<RefCell<AppSettings>>;

pub struct AppSettings {
    settings: gio::Settings,
}

impl AppSettings {
    pub fn new() -> Self {
        Self {
            settings: gio::Settings::new(APP_ID),
        }
    }

    pub fn send_on_enter(&self) -> bool {
        self.settings.boolean(KEY_SEND_ON_ENTER)
    }

    pub fn set_send_on_enter(&self, value: bool) {
        if let Err(err) = self.settings.set_boolean(KEY_SEND_ON_ENTER, value) {
            eprintln!("Could not write {KEY_SEND_ON_ENTER} to dconf: {err}");
        }
    }

    pub fn hide_notification_content(&self) -> bool {
        self.settings.boolean(KEY_HIDE_NOTIFICATION_CONTENT)
    }

    pub fn set_hide_notification_content(&self, value: bool) {
        if let Err(err) = self
            .settings
            .set_boolean(KEY_HIDE_NOTIFICATION_CONTENT, value)
        {
            eprintln!("Could not write {KEY_HIDE_NOTIFICATION_CONTENT} to dconf: {err}");
        }
    }

    pub fn message_action_layout(&self) -> MessageActionMenuLayout {
        let raw = self.settings.string(KEY_MESSAGE_ACTION_LAYOUT);
        MessageActionMenuLayout::from_config_value(raw.as_str())
    }

    pub fn set_message_action_layout(&self, layout: MessageActionMenuLayout) {
        if let Err(err) = self
            .settings
            .set_string(KEY_MESSAGE_ACTION_LAYOUT, layout.as_config_value())
        {
            eprintln!("Could not write {KEY_MESSAGE_ACTION_LAYOUT} to dconf: {err}");
        }
    }
}