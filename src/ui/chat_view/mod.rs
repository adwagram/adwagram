use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{ListBox, PolicyType, ScrolledWindow};
use libadwaita::glib;

use crate::telegram::messages::MessageItem;
pub use message_actions::MessageActionMenuLayout;

mod document;
mod message_actions;
mod message_list;
mod photo;
mod video;

#[cfg(test)]
mod tests;

use document::update_document_display;
use message_list::{
    build_message_bubble, is_emoji_only, set_forward_label, set_message_text, set_reply_reference, status_text,
    MessageRow,
};
use photo::update_photo_display;
use video::update_video_display;

const BOTTOM_SETTLE_DELAY_MS: u64 = 180;

type LoadOlderHandler = Rc<dyn Fn()>;
pub(super) type MessageActionHandler = Rc<dyn Fn(MessageAction, MessageItem)>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageAction {
    Reply,
    Forward,
    Edit,
    Delete,
    DownloadVideo,
    CancelVideoDownload,
    DownloadDocument,
    DownloadMedia,
    DeleteFor(bool),
    ForwardTo(i64),
}

#[derive(Clone)]
pub struct ChatView {
    pub widget: ScrolledWindow,
    message_list: ListBox,
    message_rows: Rc<RefCell<HashMap<(i64, i64), MessageRow>>>,
    active_video_downloads: Rc<RefCell<HashSet<i64>>>,
    load_older_handler: Rc<RefCell<Option<LoadOlderHandler>>>,
    message_action_handler: Rc<RefCell<Option<MessageActionHandler>>>,
    action_menu_layout: Rc<Cell<MessageActionMenuLayout>>,
    suppress_scroll_handler: Rc<Cell<usize>>,
    awaiting_initial_messages: Rc<Cell<bool>>,
    scroll_generation: Rc<Cell<u64>>,
}

pub fn install_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(include_str!("../chat_view.css"));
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
        active_video_downloads: Rc::new(RefCell::new(HashSet::new())),
        load_older_handler,
        message_action_handler: Rc::new(RefCell::new(None)),
        action_menu_layout: Rc::new(Cell::new(MessageActionMenuLayout::default())),
        suppress_scroll_handler,
        awaiting_initial_messages: Rc::new(Cell::new(false)),
        scroll_generation: Rc::new(Cell::new(0)),
    }
}

impl ChatView {
    pub fn set_load_older_handler<F>(&self, handler: F)
    where
        F: Fn() + 'static,
    {
        *self.load_older_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_message_action_handler<F>(&self, handler: F)
    where
        F: Fn(MessageAction, MessageItem) + 'static,
    {
        *self.message_action_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_action_menu_layout(&self, layout: MessageActionMenuLayout) {
        if self.action_menu_layout.get() == layout {
            return;
        }
        self.action_menu_layout.set(layout);
        self.rebuild_existing_rows();
    }

    pub fn action_menu_layout(&self) -> MessageActionMenuLayout {
        self.action_menu_layout.get()
    }

    fn rebuild_existing_rows(&self) {
        let mut ordered_messages: Vec<(i32, MessageItem)> = self
            .message_rows
            .borrow()
            .values()
            .filter_map(|row| {
                row_index_in_list(&self.message_list, &row.widget)
                    .map(|idx| (idx, row.current_message.borrow().clone()))
            })
            .collect();
        if ordered_messages.is_empty() {
            return;
        }
        ordered_messages.sort_by_key(|(idx, _)| *idx);

        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let was_at_bottom = previous_bottom - previous_value <= 48.0;

        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();

        let action_handler = self.message_action_handler.borrow().clone();
        let menu_layout = self.action_menu_layout.get();
        let mut rows = self.message_rows.borrow_mut();

        for (index, (_, message)) in ordered_messages.into_iter().enumerate() {
            let key = (message.chat_id, message.id);
            let built = build_message_bubble(
                &message,
                action_handler.clone(),
                self.active_video_downloads.clone(),
                menu_layout,
            );
            self.message_list.insert(&built.widget, index as i32);
            rows.insert(key, built);
        }
        drop(rows);

        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            if was_at_bottom {
                scroll_to_bottom(&adjustment);
            } else {
                restore_scroll_position(&adjustment, previous_value, previous_upper);
            }
            suppress.set(suppress.get().saturating_sub(1));
        });
    }

    pub fn mark_video_download_stopped(&self, file_id: i64) {
        if file_id <= 0 {
            return;
        }
        self.active_video_downloads.borrow_mut().remove(&file_id);
        let rows: Vec<MessageRow> = self.message_rows.borrow().values().cloned().collect();
        for row in rows {
            let matches = {
                let mut msg = row.current_message.borrow_mut();
                if let Some(video) = msg.video.as_mut() {
                    if video.file_id == file_id {
                        video.is_downloading_active = false;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if matches {
                let msg = row.current_message.borrow().clone();
                update_video_display(&row, &msg, &self.active_video_downloads);
            }
        }
    }

    pub fn set_loading(&self, loading: bool) {
        if loading {
            let box_ = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            box_.set_halign(gtk4::Align::Center);
            box_.set_valign(gtk4::Align::Center);
            box_.set_vexpand(true);
            let spinner = gtk4::Spinner::new();
            spinner.set_spinning(true);
            spinner.set_size_request(32, 32);
            let label = gtk4::Label::new(Some(&crate::i18n::gettext("Loading messages…")));
            label.add_css_class("dim-label");
            box_.append(&spinner);
            box_.append(&label);
            self.message_list.set_placeholder(Some(&box_));
        } else {
            self.message_list.set_placeholder(None::<&gtk4::Widget>);
        }
    }

    pub fn clear(&self) {
        let gen = self.scroll_generation.get().wrapping_add(1);
        self.scroll_generation.set(gen);
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();
        self.awaiting_initial_messages.set(true);
        self.message_list.set_visible(true);
        self.message_list.set_opacity(1.0);
        let suppress = self.suppress_scroll_handler.clone();
        let scroll_gen = self.scroll_generation.clone();
        glib::idle_add_local_once(move || {
            if scroll_gen.get() == gen {
                suppress.set(suppress.get().saturating_sub(1));
            }
        });
    }

    pub fn set_messages(&self, messages: &[MessageItem]) {
        if messages.is_empty() && self.awaiting_initial_messages.get() {
            return;
        }

        let gen = self.scroll_generation.get().wrapping_add(1);
        self.scroll_generation.set(gen);

        let adjustment = self.widget.vadjustment();
        let current_row_count = self.message_rows.borrow().len();
        let is_initial_reveal = (self.awaiting_initial_messages.get()
            || (current_row_count <= 1 && messages.len() > 1))
            && !messages.is_empty();
        let had_no_rows = current_row_count == 0;
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let should_scroll_bottom =
            is_initial_reveal || had_no_rows || (previous_bottom - previous_value <= 48.0);

        if is_initial_reveal {
            self.awaiting_initial_messages.set(false);
        }
        self.message_list.set_visible(true);
        self.message_list.set_opacity(1.0);

        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));

        let incoming_keys: HashSet<(i64, i64)> = messages
            .iter()
            .map(|message| (message.chat_id, message.id))
            .collect();

        let mut rows = self.message_rows.borrow_mut();
        let stale_keys: Vec<(i64, i64)> = rows
            .keys()
            .copied()
            .filter(|key| !incoming_keys.contains(key))
            .collect();
        for key in stale_keys {
            if let Some(row) = rows.remove(&key) {
                remove_row_if_child(&self.message_list, &row.widget);
            }
        }

        let mut ordered_rows: Vec<MessageRow> = Vec::with_capacity(messages.len());
        let action_handler = self.message_action_handler.borrow().clone();
        let menu_layout = self.action_menu_layout.get();

        for message in messages {
            let key = (message.chat_id, message.id);
            let row = if let Some(existing) = rows.get(&key).cloned() {
                apply_row_update(&existing, message, &self.active_video_downloads);
                existing
            } else {
                let is_service = message.service_action.is_some();
                let emoji_only = is_emoji_only(&message.text);
                if is_service || emoji_only {
                    eprintln!(
                        "GTK conversation appended special row: service={is_service}, emoji_only={emoji_only}"
                    );
                }
                let built = build_message_bubble(
                    message,
                    action_handler.clone(),
                    self.active_video_downloads.clone(),
                    menu_layout,
                );
                rows.insert(key, built.clone());
                built
            };
            ordered_rows.push(row);
        }
        drop(rows);

        for (index, row) in ordered_rows.iter().enumerate() {
            let target_index = index as i32;
            match row_index_in_list(&self.message_list, &row.widget) {
                Some(current_index) if current_index == target_index => {}
                Some(_) => {
                    remove_row_if_child(&self.message_list, &row.widget);
                    self.message_list.insert(&row.widget, target_index);
                }
                None => {
                    self.message_list.insert(&row.widget, target_index);
                }
            }
        }

        self.message_list.queue_resize();
        self.widget.queue_resize();

        let message_list = self.message_list.clone();
        let awaiting_initial = self.awaiting_initial_messages.clone();
        let suppress = self.suppress_scroll_handler.clone();
        let scroll_gen = self.scroll_generation.clone();
        glib::idle_add_local_once(move || {
            if scroll_gen.get() != gen {
                return;
            }
            if should_scroll_bottom {
                scroll_to_bottom(&adjustment);
            } else {
                restore_scroll_position(&adjustment, previous_value, previous_upper);
            }
            awaiting_initial.set(false);
            message_list.set_visible(true);
            message_list.set_opacity(1.0);
            if should_scroll_bottom {
                let adj_settle = adjustment.clone();
                let suppress_settle = suppress.clone();
                let scroll_gen_settle = scroll_gen.clone();
                glib::timeout_add_local_once(
                    Duration::from_millis(BOTTOM_SETTLE_DELAY_MS),
                    move || {
                        if scroll_gen_settle.get() != gen {
                            return;
                        }
                        scroll_to_bottom(&adj_settle);
                        suppress_settle.set(suppress_settle.get().saturating_sub(1));
                    },
                );
            } else {
                suppress.set(suppress.get().saturating_sub(1));
            }
        });
    }

    pub fn prepend_messages(&self, messages: &[MessageItem]) {
        if messages.is_empty() {
            return;
        }
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();

        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));

        let mut rows = self.message_rows.borrow_mut();
        let mut insert_index: i32 = 0;
        let mut inserted_any = false;
        let action_handler = self.message_action_handler.borrow().clone();
        let menu_layout = self.action_menu_layout.get();

        for message in messages {
            let key = (message.chat_id, message.id);
            if rows.contains_key(&key) {
                if let Some(existing) = rows.get(&key) {
                    if let Some(idx) = row_index_in_list(&self.message_list, &existing.widget) {
                        insert_index = idx + 1;
                    }
                }
                continue;
            }

            let is_service = message.service_action.is_some();
            let emoji_only = is_emoji_only(&message.text);
            if is_service || emoji_only {
                eprintln!(
                    "GTK conversation appended special row: service={is_service}, emoji_only={emoji_only}"
                );
            }
            let row = build_message_bubble(
                message,
                action_handler.clone(),
                self.active_video_downloads.clone(),
                menu_layout,
            );
            self.message_list.insert(&row.widget, insert_index);
            rows.insert(key, row);
            insert_index += 1;
            inserted_any = true;
        }
        drop(rows);

        if !inserted_any {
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

    fn clear_rows(&self) {
        while let Some(row) = self.message_list.first_child() {
            self.message_list.remove(&row);
        }
        self.message_rows.borrow_mut().clear();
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
        let was_at_bottom = previous_bottom - previous_value <= 48.0;

        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        apply_row_update(&row, message, &self.active_video_downloads);

        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            if was_at_bottom {
                scroll_to_bottom(&adjustment);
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
                remove_row_if_child(&self.message_list, &row.widget);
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

fn apply_row_update(
    row: &MessageRow,
    message: &MessageItem,
    active_video_downloads: &Rc<RefCell<HashSet<i64>>>,
) {
    *row.current_message.borrow_mut() = message.clone();
    set_message_text(&row.text, message);
    set_forward_label(&row.forward_label, message);
    set_reply_reference(
        &row.reply_container,
        &row.reply_sender,
        &row.reply_text,
        message,
    );
    update_photo_display(row, message);
    update_video_display(row, message, active_video_downloads);
    update_document_display(row, message);
    row.widget.queue_resize();
    row.edited.set_visible(message.is_edited);
    if let Some(status) = &row.status {
        status.set_text(&status_text(message.status));
    }
}

fn remove_row_if_child(list: &ListBox, row: &gtk4::ListBoxRow) {
    if row.parent().as_ref() == Some(list.upcast_ref::<gtk4::Widget>()) {
        list.remove(row);
    }
}

fn row_index_in_list(list: &ListBox, target: &gtk4::ListBoxRow) -> Option<i32> {
    let mut index = 0;
    let mut current = list.first_child();
    while let Some(child) = current {
        if child.as_ptr() == target.upcast_ref::<gtk4::Widget>().as_ptr() {
            return Some(index);
        }
        index += 1;
        current = child.next_sibling();
    }
    None
}

fn scroll_to_bottom(adjustment: &gtk4::Adjustment) {
    let lower = adjustment.lower();
    let upper = adjustment.upper();
    let bottom = (upper - adjustment.page_size()).max(lower);
    adjustment.set_value(bottom);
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