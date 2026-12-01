use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
};
use libadwaita::glib;

use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus};

type LoadOlderHandler = Rc<dyn Fn()>;

#[derive(Clone)]
struct MessageRow {
    widget: ListBoxRow,
    text: Label,
    edited: Label,
    status: Option<Label>,
}

#[derive(Clone)]
pub struct ChatView {
    pub widget: ScrolledWindow,
    message_list: ListBox,
    message_rows: Rc<RefCell<HashMap<(i64, i64), MessageRow>>>,
    load_older_handler: Rc<RefCell<Option<LoadOlderHandler>>>,
    suppress_scroll_handler: Rc<Cell<usize>>,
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

    let load_older_handler = Rc::new(RefCell::new(None::<LoadOlderHandler>));
    let suppress_scroll_handler = Rc::new(Cell::new(0));
    let handler_for_scroll = load_older_handler.clone();
    let suppress_for_scroll = suppress_scroll_handler.clone();
    widget
        .vadjustment()
        .connect_value_changed(move |adjustment| {
            if suppress_for_scroll.get() == 0 && adjustment.value() <= adjustment.lower() + 32.0 {
                if let Some(handler) = handler_for_scroll.borrow().as_ref() {
                    handler();
                }
            }
        });

    ChatView {
        widget,
        message_list,
        message_rows: Rc::new(RefCell::new(HashMap::new())),
        load_older_handler,
        suppress_scroll_handler,
    }
}

impl ChatView {
    pub fn set_load_older_handler<F>(&self, handler: F)
    where
        F: Fn() + 'static,
    {
        *self.load_older_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn clear(&self) {
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || suppress.set(suppress.get().saturating_sub(1)));
    }

    pub fn set_messages(&self, messages: &[MessageItem]) {
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let was_at_bottom = previous_bottom - previous_value <= 32.0;

        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();
        for message in messages {
            self.append_message(message);
        }
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            if was_at_bottom {
                let bottom = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
                adjustment.set_value(bottom);
            } else {
                restore_scroll_position(&adjustment, previous_value, previous_upper);
            }
            suppress.set(suppress.get().saturating_sub(1));
        });
    }

    pub fn prepend_messages(&self, messages: &[MessageItem]) {
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();
        for message in messages {
            self.append_message(message);
        }
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            restore_scroll_position(&adjustment, previous_value, previous_upper);
            suppress.set(suppress.get().saturating_sub(1));
        });
    }

    fn clear_rows(&self) {
        while let Some(row) = self.message_list.first_child() {
            self.message_list.remove(&row);
        }
        self.message_rows.borrow_mut().clear();
    }

    fn append_message(&self, message: &MessageItem) {
        let row = build_message_bubble(message);
        self.message_list.append(&row.widget);
        self.message_rows
            .borrow_mut()
            .insert((message.chat_id, message.id), row);
    }

    pub fn update_message(&self, message: &MessageItem) -> bool {
        let Some(row) = self
            .message_rows
            .borrow()
            .get(&(message.chat_id, message.id))
            .cloned()
        else {
            return false;
        };
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let was_at_bottom = previous_bottom - previous_value <= 32.0;
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        row.text.set_text(&message.text);
        row.edited.set_visible(message.is_edited);
        if let Some(status) = &row.status {
            status.set_text(&status_text(message.status));
        }
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            if was_at_bottom {
                let bottom = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
                adjustment.set_value(bottom);
            } else {
                restore_scroll_position(&adjustment, previous_value, previous_upper);
            }
            suppress.set(suppress.get().saturating_sub(1));
        });
        true
    }

    pub fn remove_messages(&self, chat_id: i64, message_ids: &[i64]) {
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        let mut rows = self.message_rows.borrow_mut();
        let mut removed_any = false;
        for message_id in message_ids {
            if let Some(row) = rows.remove(&(chat_id, *message_id)) {
                self.message_list.remove(&row.widget);
                removed_any = true;
            }
        }
        drop(rows);
        if !removed_any {
            self.suppress_scroll_handler
                .set(self.suppress_scroll_handler.get().saturating_sub(1));
            return;
        }
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            restore_scroll_position(&adjustment, previous_value, previous_upper);
            suppress.set(suppress.get().saturating_sub(1));
        });
    }
}

fn restore_scroll_position(
    adjustment: &gtk4::Adjustment,
    previous_value: f64,
    previous_upper: f64,
) {
    let lower = adjustment.lower();
    let upper = adjustment.upper();
    let max_value = (upper - adjustment.page_size()).max(lower);
    let added_height = upper - previous_upper;
    adjustment.set_value((previous_value + added_height).clamp(lower, max_value));
}

fn build_message_bubble(message: &MessageItem) -> MessageRow {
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
    MessageRow {
        widget: row,
        text,
        edited,
        status,
    }
}

fn status_text(status: MessageStatus) -> String {
    match status {
        MessageStatus::Sending => gettext("Sending"),
        MessageStatus::Sent => gettext("Sent"),
        MessageStatus::Read => gettext("Read"),
        MessageStatus::Failed => gettext("Failed"),
    }
}
