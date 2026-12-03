use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{ListBox, PolicyType, ScrolledWindow};
use libadwaita::glib;

use crate::telegram::messages::MessageItem;

mod photo;
mod video;
mod message_actions;
mod message_list;

use photo::update_photo_display;
use video::update_video_display;
use message_list::{
    build_message_bubble, is_emoji_only, set_message_text, set_reply_reference, status_text,
    MessageRow,
};

const INITIAL_REVEAL_DELAY_MS: u64 = 45;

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
    suppress_scroll_handler: Rc<Cell<usize>>,
    awaiting_initial_messages: Rc<Cell<bool>>,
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
        suppress_scroll_handler,
        awaiting_initial_messages: Rc::new(Cell::new(false)),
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

    pub fn clear(&self) {
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        self.clear_rows();
        self.awaiting_initial_messages.set(true);
        self.message_list.set_visible(false);
        self.message_list.set_opacity(1.0);
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || suppress.set(suppress.get().saturating_sub(1)));
    }

    pub fn set_messages(&self, messages: &[MessageItem]) {
        if messages.is_empty() && self.awaiting_initial_messages.get() {
            return;
        }

        let adjustment = self.widget.vadjustment();
        let is_initial_reveal = self.awaiting_initial_messages.get() && !messages.is_empty();
        let had_no_rows = self.message_rows.borrow().is_empty();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let should_scroll_bottom =
            is_initial_reveal || had_no_rows || (previous_bottom - previous_value <= 32.0);

        if is_initial_reveal {
            self.message_list.set_visible(false);
        }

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
                self.message_list.remove(&row.widget);
            }
        }

        let mut ordered_rows: Vec<MessageRow> = Vec::with_capacity(messages.len());
        let action_handler = self.message_action_handler.borrow().clone();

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
                );
                rows.insert(key, built.clone());
                built
            };
            ordered_rows.push(row);
        }
        drop(rows);

        for (index, row) in ordered_rows.iter().enumerate() {
            let needs_place = self
                .message_list
                .row_at_index(index as i32)
                .is_none_or(|current| current.as_ptr() != row.widget.as_ptr());
            if needs_place {
                self.message_list.remove(&row.widget);
                self.message_list.insert(&row.widget, index as i32);
            }
        }

        let message_list = self.message_list.clone();
        let awaiting_initial = self.awaiting_initial_messages.clone();
        let suppress = self.suppress_scroll_handler.clone();
        glib::idle_add_local_once(move || {
            if should_scroll_bottom {
                scroll_to_bottom(&adjustment);
            } else {
                restore_scroll_position(&adjustment, previous_value, previous_upper);
            }

            if is_initial_reveal {
                let message_list_show = message_list.clone();
                let awaiting_show = awaiting_initial.clone();
                let suppress_show = suppress.clone();
                let adj_recheck = adjustment.clone();
                glib::timeout_add_local_once(
                    Duration::from_millis(INITIAL_REVEAL_DELAY_MS),
                    move || {
                        scroll_to_bottom(&adj_recheck);
                        message_list_show.set_visible(true);
                        message_list_show.set_opacity(1.0);
                        awaiting_show.set(false);

                        let adj_final = adj_recheck.clone();
                        let suppress_final = suppress_show.clone();
                        glib::idle_add_local_once(move || {
                            scroll_to_bottom(&adj_final);
                            suppress_final.set(suppress_final.get().saturating_sub(1));
                        });
                    },
                );
            } else {
                message_list.set_visible(true);
                message_list.set_opacity(1.0);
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
        let was_at_bottom = previous_bottom - previous_value <= 32.0;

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

fn apply_row_update(
    row: &MessageRow,
    message: &MessageItem,
    active_video_downloads: &Rc<RefCell<HashSet<i64>>>,
) {
    *row.current_message.borrow_mut() = message.clone();
    set_message_text(&row.text, message);
    set_reply_reference(
        &row.reply_container,
        &row.reply_sender,
        &row.reply_text,
        message,
    );
    update_photo_display(row, message);
    update_video_display(row, message, active_video_downloads);
    row.edited.set_visible(message.is_edited);
    if let Some(status) = &row.status {
        status.set_text(&status_text(message.status));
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