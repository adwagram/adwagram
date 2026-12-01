use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    gio, Align, Box as GtkBox, Button, FileLauncher, Label, ListBox, ListBoxRow, MenuButton,
    Orientation, Picture, PolicyType, ScrolledWindow, Window,
};
use libadwaita::glib;

use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, MessageStatus, VideoAttachment};

type LoadOlderHandler = Rc<dyn Fn()>;
type MessageActionHandler = Rc<dyn Fn(MessageAction, MessageItem)>;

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoDownloadUiState {
    ReadyToOpen,
    Downloading,
    NeedsDownload,
}

pub fn classify_video_download_state(
    is_downloading_completed: bool,
    is_downloading_active: bool,
    local_path: Option<&str>,
    file_id: i64,
    active_downloads: &HashSet<i64>,
) -> VideoDownloadUiState {
    let is_active = file_id > 0
        && !is_downloading_completed
        && (active_downloads.contains(&file_id) || is_downloading_active);
    let has_path = local_path.map(str::trim).is_some_and(|path| !path.is_empty());

    if is_downloading_completed && has_path {
        VideoDownloadUiState::ReadyToOpen
    } else if is_active {
        VideoDownloadUiState::Downloading
    } else {
        VideoDownloadUiState::NeedsDownload
    }
}

#[derive(Clone)]
struct MessageRow {
    widget: ListBoxRow,
    reply_container: GtkBox,
    reply_sender: Label,
    reply_text: Label,
    text: Label,
    photo_container: GtkBox,
    photo: Picture,
    photo_placeholder: Label,
    photo_path: Rc<RefCell<Option<String>>>,
    video_container: GtkBox,
    video_thumbnail: Picture,
    video_thumbnail_path: Rc<RefCell<Option<String>>>,
    video_meta: Label,
    video_open_button: Button,
    video_cancel_button: Button,
    video_path: Rc<RefCell<Option<String>>>,
    current_message: Rc<RefCell<MessageItem>>,
    edited: Label,
    status: Option<Label>,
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
        active_video_downloads: Rc::new(RefCell::new(HashSet::new())),
        load_older_handler,
        message_action_handler: Rc::new(RefCell::new(None)),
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
        let is_service = message.service_action.is_some();
        let emoji_only = is_emoji_only(&message.text);
        if is_service || emoji_only {
            eprintln!(
                "GTK conversation appended special row: service={is_service}, emoji_only={emoji_only}"
            );
        }
        let row = build_message_bubble(
            message,
            self.message_action_handler.borrow().clone(),
            self.active_video_downloads.clone(),
        );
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
        *row.current_message.borrow_mut() = message.clone();
        let adjustment = self.widget.vadjustment();
        let previous_value = adjustment.value();
        let previous_upper = adjustment.upper();
        let previous_bottom = (previous_upper - adjustment.page_size()).max(adjustment.lower());
        let was_at_bottom = previous_bottom - previous_value <= 32.0;
        self.suppress_scroll_handler
            .set(self.suppress_scroll_handler.get().saturating_add(1));
        set_message_text(&row.text, message);
        set_reply_reference(
            &row.reply_container,
            &row.reply_sender,
            &row.reply_text,
            message,
        );
        update_photo_display(&row, message);
        update_video_display(&row, message, &self.active_video_downloads);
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

fn build_message_bubble(
    message: &MessageItem,
    action_handler: Option<MessageActionHandler>,
    active_video_downloads: Rc<RefCell<HashSet<i64>>>,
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

    let photo_container = GtkBox::new(Orientation::Vertical, 4);
    photo_container.set_halign(Align::Start);
    let photo = Picture::new();
    photo.set_can_shrink(true);
    photo.set_content_fit(gtk4::ContentFit::Contain);
    photo.add_css_class("message-photo");
    let photo_placeholder = Label::new(Some(&gettext("Loading photo...")));
    photo_placeholder.add_css_class("dim-label");
    photo_placeholder.add_css_class("caption");
    photo_container.append(&photo);
    photo_container.append(&photo_placeholder);
    bubble.append(&photo_container);

    let video_container = GtkBox::new(Orientation::Vertical, 4);
    video_container.set_halign(Align::Start);
    video_container.add_css_class("message-video");

    let video_thumbnail = Picture::new();
    video_thumbnail.set_can_shrink(true);
    video_thumbnail.set_content_fit(gtk4::ContentFit::Contain);
    video_thumbnail.set_visible(false);

    let video_meta = Label::new(None);
    video_meta.set_xalign(0.0);
    video_meta.add_css_class("dim-label");
    video_meta.add_css_class("caption");

    let video_controls = GtkBox::new(Orientation::Horizontal, 6);
    video_controls.set_halign(Align::Start);

    let video_open_button = Button::with_label(&gettext("Download video"));
    video_open_button.set_halign(Align::Start);
    video_open_button.set_sensitive(false);

    let video_cancel_button = Button::with_label(&gettext("Cancel download"));
    video_cancel_button.set_halign(Align::Start);
    video_cancel_button.set_visible(false);

    let current_message: Rc<RefCell<MessageItem>> = Rc::new(RefCell::new(message.clone()));
    let action_handler_cell: Rc<RefCell<Option<MessageActionHandler>>> =
        Rc::new(RefCell::new(action_handler.clone()));
    let video_path: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let video_path_for_click = video_path.clone();
    let row_for_launcher = row.clone();
    let current_message_for_click = current_message.clone();
    let action_handler_for_click = action_handler_cell.clone();
    let active_downloads_for_click = active_video_downloads.clone();
    let button_for_click = video_open_button.clone();
    let cancel_button_for_click = video_cancel_button.clone();
    video_open_button.connect_clicked(move |_| {
        let path = video_path_for_click.borrow().clone();
        if let Some(path) = path {
            let file = gio::File::for_path(Path::new(&path));
            let launcher = FileLauncher::new(Some(&file));
            let parent_window = row_for_launcher
                .root()
                .and_then(|root| root.downcast::<Window>().ok());
            launcher.launch(parent_window.as_ref(), gio::Cancellable::NONE, |res| {
                if let Err(err) = res {
                    eprintln!("Could not open video file: {err}");
                }
            });
            return;
        }

        let msg = current_message_for_click.borrow().clone();
        let Some(video) = msg.video.as_ref() else {
            return;
        };
        if video.file_id <= 0 {
            return;
        }
        active_downloads_for_click.borrow_mut().insert(video.file_id);
        button_for_click.set_label(&gettext("Downloading…"));
        button_for_click.set_sensitive(false);
        cancel_button_for_click.set_visible(true);
        cancel_button_for_click.set_sensitive(true);
        if let Some(handler) = action_handler_for_click.borrow().as_ref() {
            handler(MessageAction::DownloadVideo, msg);
        }
    });

    let current_message_for_cancel = current_message.clone();
    let action_handler_for_cancel = action_handler_cell.clone();
    let active_downloads_for_cancel = active_video_downloads.clone();
    let open_button_for_cancel = video_open_button.clone();
    let cancel_button_for_cancel = video_cancel_button.clone();
    video_cancel_button.connect_clicked(move |_| {
        let msg = current_message_for_cancel.borrow().clone();
        let Some(video) = msg.video.as_ref() else {
            return;
        };
        if video.file_id > 0 {
            active_downloads_for_cancel.borrow_mut().remove(&video.file_id);
            open_button_for_cancel.set_label(&gettext("Download video"));
            open_button_for_cancel.set_sensitive(true);
        }
        cancel_button_for_cancel.set_visible(false);
        cancel_button_for_cancel.set_sensitive(false);
        if let Some(handler) = action_handler_for_cancel.borrow().as_ref() {
            handler(MessageAction::CancelVideoDownload, msg);
        }
    });

    video_controls.append(&video_open_button);
    video_controls.append(&video_cancel_button);

    video_container.append(&video_thumbnail);
    video_container.append(&video_meta);
    video_container.append(&video_controls);
    bubble.append(&video_container);

    bubble.append(&text);
    let photo_path = Rc::new(RefCell::new(None));
    let video_thumbnail_path = Rc::new(RefCell::new(None));
    let row = MessageRow {
        widget: row,
        reply_container,
        reply_sender,
        reply_text,
        text,
        photo_container,
        photo,
        photo_placeholder,
        photo_path,
        video_container,
        video_thumbnail,
        video_thumbnail_path,
        video_meta,
        video_open_button,
        video_cancel_button,
        video_path,
        current_message,
        edited: Label::new(None),
        status: None,
    };
    update_photo_display(&row, message);
    update_video_display(&row, message, &active_video_downloads);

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
        let menu = gio::Menu::new();
        let action_group = gio::SimpleActionGroup::new();
        append_message_action(
            &menu,
            &action_group,
            &gettext("Reply"),
            "reply",
            MessageAction::Reply,
            message,
            &action_handler,
        );
        append_message_action(
            &menu,
            &action_group,
            &gettext("Forward"),
            "forward",
            MessageAction::Forward,
            message,
            &action_handler,
        );
        if message.is_outgoing && message.is_text {
            append_message_action(
                &menu,
                &action_group,
                &gettext("Edit"),
                "edit",
                MessageAction::Edit,
                message,
                &action_handler,
            );
        }
        append_message_action(
            &menu,
            &action_group,
            &gettext("Delete"),
            "delete",
            MessageAction::Delete,
            message,
            &action_handler,
        );
        let menu_button = MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&menu)
            .tooltip_text(gettext("Message actions"))
            .build();
        menu_button.insert_action_group("message", Some(&action_group));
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

fn set_reply_reference(container: &GtkBox, sender: &Label, text: &Label, message: &MessageItem) {
    if !message
        .reply_to_message_id
        .is_some_and(|message_id| message_id > 0)
    {
        container.set_visible(false);
        return;
    }
    sender.set_text(
        message
            .reply_to_sender
            .as_deref()
            .unwrap_or(&gettext("Reply to message")),
    );
    let reply_text = message
        .reply_to_text
        .as_deref()
        .filter(|text| !text.is_empty());
    text.set_text(reply_text.unwrap_or_default());
    text.set_visible(reply_text.is_some());
    container.set_visible(true);
}

fn is_emoji_only(text: &str) -> bool {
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

fn set_message_text(label: &Label, message: &MessageItem) {
    if message.photo.is_some() || message.video.is_some() {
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

fn update_photo_display(row: &MessageRow, message: &MessageItem) {
    let Some(photo) = message.photo.as_ref() else {
        row.photo_container.set_visible(false);
        row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
        *row.photo_path.borrow_mut() = None;
        return;
    };
    row.photo_container.set_visible(true);

    let width = photo.width.max(1) as f64;
    let height = photo.height.max(1) as f64;
    let scale = 1.0_f64.min(340.0 / width).min(360.0 / height);
    row.photo.set_size_request(
        (width * scale).round() as i32,
        (height * scale).round() as i32,
    );

    let Some(path) = photo.local_path.as_deref().filter(|p| !p.is_empty()) else {
        row.photo.set_visible(false);
        row.photo_placeholder.set_text(&gettext("Loading photo..."));
        row.photo_placeholder.set_visible(true);
        *row.photo_path.borrow_mut() = None;
        return;
    };
    if row.photo_path.borrow().as_deref() == Some(path) {
        return;
    }

    match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => {
            row.photo.set_paintable(Some(&texture));
            row.photo.set_visible(true);
            row.photo_placeholder.set_visible(false);
            *row.photo_path.borrow_mut() = Some(path.to_owned());
        }
        Err(_) => {
            row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
            row.photo.set_visible(false);
            row.photo_placeholder
                .set_text(&gettext("Could not load photo"));
            row.photo_placeholder.set_visible(true);
            *row.photo_path.borrow_mut() = None;
            eprintln!("Could not decode a downloaded Telegram photo");
        }
    }
}

fn format_video_duration(seconds: i32) -> String {
    let total = seconds.max(0);
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

fn update_video_display(
    row: &MessageRow,
    message: &MessageItem,
    active_video_downloads: &Rc<RefCell<HashSet<i64>>>,
) {
    let Some(video): Option<&VideoAttachment> = message.video.as_ref() else {
        row.video_container.set_visible(false);
        row.video_thumbnail
            .set_paintable(None::<&gtk4::gdk::Paintable>);
        row.video_thumbnail.set_visible(false);
        row.video_open_button.set_sensitive(false);
        row.video_cancel_button.set_visible(false);
        row.video_cancel_button.set_sensitive(false);
        *row.video_thumbnail_path.borrow_mut() = None;
        *row.video_path.borrow_mut() = None;
        return;
    };

    row.video_container.set_visible(true);

    if video.is_downloading_completed {
        active_video_downloads.borrow_mut().remove(&video.file_id);
    } else if video.is_downloading_active && video.file_id > 0 {
        active_video_downloads.borrow_mut().insert(video.file_id);
    }

    let state = {
        let active = active_video_downloads.borrow();
        classify_video_download_state(
            video.is_downloading_completed,
            video.is_downloading_active,
            video.local_path.as_deref(),
            video.file_id,
            &active,
        )
    };

    let state_label = match state {
        VideoDownloadUiState::ReadyToOpen => gettext("Downloaded"),
        VideoDownloadUiState::Downloading => gettext("Downloading…"),
        VideoDownloadUiState::NeedsDownload => gettext("Not downloaded"),
    };
    let duration_str = format_video_duration(video.duration);
    let meta_text = if video.width > 0 && video.height > 0 {
        format!(
            "{} · {} · {}×{} · {}",
            gettext("Video"),
            duration_str,
            video.width,
            video.height,
            state_label
        )
    } else {
        format!("{} · {} · {}", gettext("Video"), duration_str, state_label)
    };
    row.video_meta.set_text(&meta_text);

    if let Some(thumb_path) = video.thumbnail_path.as_deref().filter(|p| !p.is_empty()) {
        if row.video_thumbnail_path.borrow().as_deref() != Some(thumb_path) {
            match gtk4::gdk::Texture::from_filename(thumb_path) {
                Ok(texture) => {
                    let w = video.width.max(1) as f64;
                    let h = video.height.max(1) as f64;
                    let scale = 1.0_f64.min(340.0 / w).min(240.0 / h);
                    row.video_thumbnail.set_size_request(
                        (w * scale).round() as i32,
                        (h * scale).round() as i32,
                    );
                    row.video_thumbnail.set_paintable(Some(&texture));
                    row.video_thumbnail.set_visible(true);
                    *row.video_thumbnail_path.borrow_mut() = Some(thumb_path.to_owned());
                }
                Err(_) => {
                    row.video_thumbnail
                        .set_paintable(None::<&gtk4::gdk::Paintable>);
                    row.video_thumbnail.set_visible(false);
                    *row.video_thumbnail_path.borrow_mut() = None;
                }
            }
        }
    } else {
        row.video_thumbnail
            .set_paintable(None::<&gtk4::gdk::Paintable>);
        row.video_thumbnail.set_visible(false);
        *row.video_thumbnail_path.borrow_mut() = None;
    }

    match state {
        VideoDownloadUiState::ReadyToOpen => {
            let path = video.local_path.as_deref().unwrap_or_default().to_owned();
            *row.video_path.borrow_mut() = Some(path);
            row.video_open_button.set_label(&gettext("Open video"));
            row.video_open_button.set_sensitive(true);
            row.video_cancel_button.set_visible(false);
            row.video_cancel_button.set_sensitive(false);
        }
        VideoDownloadUiState::Downloading => {
            *row.video_path.borrow_mut() = None;
            row.video_open_button.set_label(&gettext("Downloading…"));
            row.video_open_button.set_sensitive(false);
            row.video_cancel_button.set_visible(true);
            row.video_cancel_button.set_sensitive(true);
        }
        VideoDownloadUiState::NeedsDownload => {
            *row.video_path.borrow_mut() = None;
            row.video_open_button.set_label(&gettext("Download video"));
            row.video_open_button.set_sensitive(video.file_id > 0);
            row.video_cancel_button.set_visible(false);
            row.video_cancel_button.set_sensitive(false);
        }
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

#[cfg(test)]
mod tests {
    use super::{
        classify_video_download_state, format_video_duration, is_emoji_only, VideoDownloadUiState,
    };
    use std::collections::HashSet;

    #[test]
    fn recognizes_emoji_only_strings_but_not_emoji_surrounded_by_words() {
        assert!(is_emoji_only("👨‍👩‍👧‍👦❤️‍🔥🫶"));
        assert!(is_emoji_only("1️⃣"));
        assert!(!is_emoji_only("hello 😀"));
    }

    #[test]
    fn formats_video_duration_cleanly() {
        assert_eq!(format_video_duration(0), "00:00");
        assert_eq!(format_video_duration(84), "01:24");
        assert_eq!(format_video_duration(3665), "1:01:05");
    }

    #[test]
    fn classifies_video_download_states_accurately() {
        let mut active = HashSet::new();
        active.insert(101);

        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::Downloading
        );
        assert_eq!(
            classify_video_download_state(false, true, None, 202, &active),
            VideoDownloadUiState::Downloading
        );
        assert_eq!(
            classify_video_download_state(false, false, None, 202, &active),
            VideoDownloadUiState::NeedsDownload
        );
        assert_eq!(
            classify_video_download_state(true, false, Some("/tmp/clip.mp4"), 101, &active),
            VideoDownloadUiState::ReadyToOpen
        );
    }

    #[test]
    fn removing_stopped_file_id_reverts_state_to_needs_download() {
        let mut active = HashSet::new();
        active.insert(101);
        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::Downloading
        );

        active.remove(&101);
        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::NeedsDownload
        );
    }
}