use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
};
use libadwaita::glib;

use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus};

#[derive(Clone)]
pub struct ChatView {
    pub widget: ScrolledWindow,
    message_list: ListBox,
}

pub fn install_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(include_str!("chat_view.css"));
    let display = gtk4::gdk::Display::default().expect("GTK display available during startup");
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub fn build_chat_view() -> ChatView {
    let message_list = ListBox::new();
    message_list.set_selection_mode(gtk4::SelectionMode::None);
    message_list.add_css_class("message-list");

    let widget = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .child(&message_list)
        .build();

    ChatView {
        widget,
        message_list,
    }
}

impl ChatView {
    pub fn clear(&self) {
        while let Some(row) = self.message_list.first_child() {
            self.message_list.remove(&row);
        }
    }

    pub fn set_messages(&self, messages: &[MessageItem]) {
        self.clear();
        for message in messages {
            self.message_list.append(&build_message_bubble(message));
        }
        self.scroll_to_bottom();
    }

    fn scroll_to_bottom(&self) {
        let adjustment = self.widget.vadjustment();
        glib::idle_add_local_once(move || {
            let bottom = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
            adjustment.set_value(bottom);
        });
    }
}

pub fn build_message_bubble(message: &MessageItem) -> ListBoxRow {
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
    bubble.add_css_class(if message.is_outgoing {
        "outgoing"
    } else {
        "incoming"
    });
    bubble.set_halign(if message.is_outgoing {
        Align::End
    } else {
        Align::Start
    });

    if !message.is_outgoing && !message.sender_name.is_empty() {
        let sender = Label::new(Some(&message.sender_name));
        sender.set_xalign(0.0);
        sender.add_css_class("heading");
        sender.add_css_class("caption");
        bubble.append(&sender);
    }

    let text = Label::new(Some(&message.text));
    text.set_xalign(0.0);
    text.set_wrap(true);
    text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    text.set_max_width_chars(60);
    text.set_selectable(true);
    bubble.append(&text);

    let metadata = GtkBox::new(Orientation::Horizontal, 6);
    metadata.set_halign(Align::End);
    metadata.add_css_class("message-metadata");
    if message.is_outgoing {
        let status = Label::new(Some(&match message.status {
            MessageStatus::Sending => gettext("Sending"),
            MessageStatus::Sent => gettext("Sent"),
            MessageStatus::Failed => gettext("Failed"),
        }));
        status.add_css_class("caption");
        metadata.append(&status);
    }
    let time = Label::new(Some(&message.formatted_time()));
    time.add_css_class("caption");
    metadata.append(&time);
    bubble.append(&metadata);

    if message.is_outgoing {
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

    row.set_child(Some(&alignment));
    row
}
