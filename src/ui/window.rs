use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    gio, Box as GtkBox, Button, CheckButton, Entry, Label, ListBox, ListBoxRow, MenuButton,
    Orientation, Picture, PolicyType, ScrolledWindow, SearchEntry, SelectionMode,
};
use libadwaita::{
    HeaderBar, NavigationPage, NavigationSplitView, StatusPage, Toast, ToastOverlay, ToolbarView,
    WindowTitle,
};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageItem;
use crate::telegram::models::ChatItem;

use super::chat_row::{build_chat_row, install_css, ChatRow};
use super::chat_view::{build_chat_view, ChatView, MessageAction};

type ChatSelectedHandler = Rc<dyn Fn(Option<(i64, String)>)>;
type SendMessageHandler = Rc<dyn Fn(ComposerSubmission) -> bool>;
type MessageActionHandler = Rc<dyn Fn(MessageAction, MessageItem)>;
type SearchHandler = Rc<dyn Fn(String, usize, bool)>;
type SidebarRefresh = Rc<dyn Fn() -> usize>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ComposerMode {
    #[default]
    Normal,
    Reply(i64),
    Edit(i64),
}

#[derive(Clone, Debug)]
pub struct ComposerSubmission {
    pub text: String,
    pub mode: ComposerMode,
    pub attachment: Option<AttachmentSubmission>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachmentKind {
    Photo,
    Video,
    Document,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttachmentSubmission {
    pub path: String,
    pub kind: AttachmentKind,
    pub caption: String,
}

pub struct MainView {
    pub widget: ToastOverlay,
    chat_list: ListBox,
    chat_rows: Rc<RefCell<HashMap<i64, ChatRow>>>,
    chats: Rc<RefCell<Vec<ChatItem>>>,
    search_results: Rc<RefCell<Vec<ChatItem>>>,
    search_query: Rc<RefCell<String>>,
    search_entry: SearchEntry,
    refresh_sidebar: SidebarRefresh,
    selected_chat_id: Rc<Cell<Option<i64>>>,
    updating_selection: Rc<Cell<bool>>,
    chat_title: WindowTitle,
    split_view: NavigationSplitView,
    content_toolbar: ToolbarView,
    empty_status: StatusPage,
    chat_view: ChatView,
    message_entry: Entry,
    send_button: Button,
    attachment_button: Button,
    composer_mode: Rc<RefCell<ComposerMode>>,
    saved_draft: Rc<RefCell<Option<String>>>,
    composer_context: GtkBox,
    composer_context_label: Label,
    attachment_preview: GtkBox,
    attachment_picture: Picture,
    attachment_filename: Label,
    caption_entry: Entry,
    pending_attachment: Rc<RefCell<Option<AttachmentSubmission>>>,
    chat_selected_handler: Rc<RefCell<Option<ChatSelectedHandler>>>,
    send_message_handler: Rc<RefCell<Option<SendMessageHandler>>>,
    message_action_handler: Rc<RefCell<Option<MessageActionHandler>>>,
    search_handler: Rc<RefCell<Option<SearchHandler>>>,
}

pub fn build_main_view(send_on_enter: Rc<Cell<bool>>) -> MainView {
    install_css();
    super::chat_view::install_css();

    let sidebar_header = HeaderBar::new();
    sidebar_header.set_title_widget(Some(&WindowTitle::new("AdwaGram", "")));
    let menu = gio::Menu::new();
    let preferences_label = gettext("Preferences");
    let add_account_label = gettext("Add account");
    let about_label = gettext("About AdwaGram");
    menu.append(Some(&preferences_label), Some("app.preferences"));
    menu.append(Some(&add_account_label), Some("app.add-account"));
    menu.append(Some(&about_label), Some("app.about"));
    let menu_button = MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text(gettext("Main menu"))
        .build();
    sidebar_header.pack_end(&menu_button);

    let chat_list = ListBox::new();
    chat_list.set_selection_mode(SelectionMode::Single);
    chat_list.add_css_class("navigation-sidebar");
    let no_chats_label = Label::new(Some(&gettext("No chats to show yet.")));
    no_chats_label.add_css_class("dim-label");
    chat_list.set_placeholder(Some(&no_chats_label));

    let sidebar_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vexpand(true)
        .child(&chat_list)
        .build();

    let search_entry = SearchEntry::new();
    search_entry.set_placeholder_text(Some(&gettext("Search by name, surname or @username...")));
    search_entry.set_margin_top(8);
    search_entry.set_margin_bottom(8);
    search_entry.set_margin_start(12);
    search_entry.set_margin_end(12);

    let sidebar_content = GtkBox::new(Orientation::Vertical, 0);
    sidebar_content.append(&search_entry);
    sidebar_content.append(&sidebar_scroll);

    let sidebar_toolbar = ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_content));

    let sidebar_page = NavigationPage::builder()
        .title(gettext("Chats"))
        .child(&sidebar_toolbar)
        .build();

    let content_header = HeaderBar::new();
    let chat_title = WindowTitle::new(&gettext("Select a chat"), "");
    content_header.set_title_widget(Some(&chat_title));

    let empty_status = StatusPage::builder()
        .icon_name("mail-send-symbolic")
        .title(gettext("Welcome to AdwaGram"))
        .description(gettext(
            "Choose a conversation from the sidebar to get started.",
        ))
        .vexpand(true)
        .build();

    let input_box = GtkBox::new(Orientation::Horizontal, 8);
    input_box.set_margin_top(8);
    input_box.set_margin_bottom(8);
    input_box.set_margin_start(12);
    input_box.set_margin_end(12);

    let attachment_button = Button::builder()
        .icon_name("mail-attachment-symbolic")
        .tooltip_text(gettext("Attach a file"))
        .valign(gtk4::Align::Center)
        .build();
    attachment_button.add_css_class("flat");
    set_accessible_metadata(
        &attachment_button,
        &gettext("Attach a file"),
        &gettext("Choose a file to attach to this message"),
        false,
    );

    let message_entry = Entry::builder()
        .placeholder_text(gettext("Write a message..."))
        .hexpand(true)
        .valign(gtk4::Align::Center)
        .build();
    set_accessible_metadata(
        &message_entry,
        &gettext("Message text"),
        &gettext("Write a message to send in the selected conversation"),
        false,
    );

    let emoji_button = Button::builder()
        .icon_name("face-smile-symbolic")
        .tooltip_text(gettext("Insert emoji"))
        .focus_on_click(false)
        .valign(gtk4::Align::Center)
        .build();
    emoji_button.add_css_class("flat");
    set_accessible_metadata(
        &emoji_button,
        &gettext("Insert emoji"),
        &gettext("Open the emoji picker to insert an emoji at the cursor position"),
        true,
    );

    let send_button = Button::builder()
        .icon_name("mail-send-symbolic")
        .tooltip_text(gettext("Send"))
        .valign(gtk4::Align::Center)
        .build();
    send_button.add_css_class("suggested-action");
    send_button.add_css_class("circular");
    set_accessible_metadata(
        &send_button,
        &gettext("Send"),
        &gettext("Send the current message"),
        false,
    );
    message_entry.set_sensitive(false);
    send_button.set_sensitive(false);
    attachment_button.set_sensitive(false);
    message_entry
        .bind_property("sensitive", &emoji_button, "sensitive")
        .sync_create()
        .build();

    let entry_for_emoji = message_entry.clone();
    emoji_button.connect_clicked(move |_| {
        open_emoji_picker(&entry_for_emoji);
    });

    let composer_mode = Rc::new(RefCell::new(ComposerMode::Normal));
    let saved_draft = Rc::new(RefCell::new(None));
    let pending_attachment = Rc::new(RefCell::new(None::<AttachmentSubmission>));

    let attachment_preview = GtkBox::new(Orientation::Vertical, 8);
    attachment_preview.add_css_class("composer-context");
    attachment_preview.set_margin_top(6);
    attachment_preview.set_margin_start(12);
    attachment_preview.set_margin_end(12);
    let attachment_summary = GtkBox::new(Orientation::Horizontal, 8);
    let attachment_picture = Picture::new();
    attachment_picture.set_can_shrink(true);
    attachment_picture.set_content_fit(gtk4::ContentFit::Contain);
    attachment_picture.set_size_request(96, 72);
    attachment_picture.set_visible(false);
    let attachment_filename = Label::new(None);
    attachment_filename.set_xalign(0.0);
    attachment_filename.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    attachment_filename.set_hexpand(true);
    attachment_summary.append(&attachment_picture);
    attachment_summary.append(&attachment_filename);
    attachment_preview.append(&attachment_summary);

    let attachment_options = GtkBox::new(Orientation::Horizontal, 12);
    let photo_option = CheckButton::with_label(&gettext("Send as photo"));
    let video_option = CheckButton::builder()
        .label(gettext("Send as video"))
        .group(&photo_option)
        .build();
    let document_option = CheckButton::builder()
        .label(gettext("Send as document"))
        .group(&photo_option)
        .build();
    attachment_options.append(&photo_option);
    attachment_options.append(&video_option);
    attachment_options.append(&document_option);
    attachment_preview.append(&attachment_options);

    let caption_entry = Entry::builder()
        .placeholder_text(gettext("Add a caption (optional)"))
        .hexpand(true)
        .build();
    attachment_preview.append(&caption_entry);

    let attachment_actions = GtkBox::new(Orientation::Horizontal, 8);
    attachment_actions.set_halign(gtk4::Align::End);
    let cancel_attachment_button = Button::with_label(&gettext("Cancel"));
    let attachment_send_button = Button::with_label(&gettext("Send"));
    attachment_send_button.add_css_class("suggested-action");
    attachment_actions.append(&cancel_attachment_button);
    attachment_actions.append(&attachment_send_button);
    attachment_preview.append(&attachment_actions);
    attachment_preview.set_visible(false);

    let composer_context = GtkBox::new(Orientation::Horizontal, 8);
    composer_context.add_css_class("composer-context");
    composer_context.set_margin_top(6);
    composer_context.set_margin_start(12);
    composer_context.set_margin_end(12);
    let composer_context_label = Label::new(None);
    composer_context_label.set_xalign(0.0);
    composer_context_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    composer_context_label.set_hexpand(true);
    let cancel_context_button = Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(gettext("Cancel"))
        .build();
    cancel_context_button.add_css_class("flat");
    composer_context.append(&composer_context_label);
    composer_context.append(&cancel_context_button);
    composer_context.set_visible(false);

    let send_message_handler = Rc::new(RefCell::new(None::<SendMessageHandler>));
    let handler_for_button = send_message_handler.clone();
    let entry_for_button = message_entry.clone();
    let mode_for_button = composer_mode.clone();
    let context_for_button = composer_context.clone();
    let context_label_for_button = composer_context_label.clone();
    let button_for_button = send_button.clone();
    let attach_button_for_button = attachment_button.clone();
    let draft_for_button = saved_draft.clone();
    let mode_for_button_state = composer_mode.clone();
    send_button.connect_clicked(move |_| {
        let was_editing = matches!(*mode_for_button_state.borrow(), ComposerMode::Edit(_));
        submit_message(
            &entry_for_button,
            &mode_for_button,
            &context_for_button,
            &context_label_for_button,
            &button_for_button,
            &draft_for_button,
            &handler_for_button,
        );
        if was_editing && !matches!(*mode_for_button_state.borrow(), ComposerMode::Edit(_)) {
            attach_button_for_button.set_sensitive(true);
        }
    });

    let handler_for_entry = send_message_handler.clone();
    let entry_for_activate = message_entry.clone();
    let mode_for_entry = composer_mode.clone();
    let context_for_entry = composer_context.clone();
    let context_label_for_entry = composer_context_label.clone();
    let button_for_entry = send_button.clone();
    let attach_button_for_entry = attachment_button.clone();
    let draft_for_entry = saved_draft.clone();
    let mode_for_entry_state = composer_mode.clone();
    message_entry.connect_activate(move |_| {
        if send_on_enter.get() {
            let was_editing = matches!(*mode_for_entry_state.borrow(), ComposerMode::Edit(_));
            submit_message(
                &entry_for_activate,
                &mode_for_entry,
                &context_for_entry,
                &context_label_for_entry,
                &button_for_entry,
                &draft_for_entry,
                &handler_for_entry,
            );
            if was_editing && !matches!(*mode_for_entry_state.borrow(), ComposerMode::Edit(_)) {
                attach_button_for_entry.set_sensitive(true);
            }
        }
    });

    let pending_for_photo = pending_attachment.clone();
    photo_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_photo.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Photo;
            }
        }
    });
    let pending_for_video = pending_attachment.clone();
    video_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_video.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Video;
            }
        }
    });
    let pending_for_document = pending_attachment.clone();
    document_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_document.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Document;
            }
        }
    });

    let preview_for_picker = attachment_preview.clone();
    let picture_for_picker = attachment_picture.clone();
    let filename_for_picker = attachment_filename.clone();
    let photo_for_picker = photo_option.clone();
    let video_for_picker = video_option.clone();
    let document_for_picker = document_option.clone();
    let caption_for_picker = caption_entry.clone();
    let pending_for_picker = pending_attachment.clone();
    let entry_for_picker = message_entry.clone();
    let send_for_picker = send_button.clone();
    let attachment_button_for_picker = attachment_button.clone();
    let mode_for_picker = composer_mode.clone();
    attachment_button.connect_clicked(move |button| {
        if matches!(*mode_for_picker.borrow(), ComposerMode::Edit(_)) {
            return;
        }

        let preview = preview_for_picker.clone();
        let picture = picture_for_picker.clone();
        let filename_label = filename_for_picker.clone();
        let photo_option = photo_for_picker.clone();
        let video_option = video_for_picker.clone();
        let document_option = document_for_picker.clone();
        let caption = caption_for_picker.clone();
        let pending = pending_for_picker.clone();
        let entry = entry_for_picker.clone();
        let send = send_for_picker.clone();
        let attachment_button = attachment_button_for_picker.clone();
        let dialog = build_attachment_file_dialog();
        let parent = button
            .root()
            .and_then(|root| root.downcast::<gtk4::Window>().ok());
        dialog.open(
            parent.as_ref(),
            None::<&gio::Cancellable>,
            move |result| match result {
                Ok(file) => {
                    let Some(path) = file.path() else {
                        eprintln!("Selected attachment has no local filesystem path");
                        return;
                    };
                    let Some(path_string) = path.to_str() else {
                        eprintln!("Selected attachment path is not valid UTF-8");
                        return;
                    };
                    let content_type = gio::content_type_guess(Some(path.as_path()), &[]).0;
                    let kind = detect_attachment_kind(content_type.as_str(), path.as_path());
                    let is_image = kind == AttachmentKind::Photo;
                    let is_video = kind == AttachmentKind::Video;
                    let filename = file
                        .basename()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());

                    *pending.borrow_mut() = Some(AttachmentSubmission {
                        path: path_string.to_owned(),
                        kind,
                        caption: String::new(),
                    });
                    filename_label.set_text(&filename);
                    picture.set_filename(if is_image { Some(path.as_path()) } else { None });
                    picture.set_visible(is_image);
                    photo_option.set_sensitive(is_image);
                    video_option.set_sensitive(is_video);
                    photo_option.set_active(is_image);
                    video_option.set_active(is_video);
                    document_option.set_active(!is_image && !is_video);
                    caption.set_text("");
                    preview.set_visible(true);
                    entry.set_sensitive(false);
                    send.set_sensitive(false);
                    attachment_button.set_sensitive(false);
                }
                Err(error) if error.matches(gio::IOErrorEnum::Cancelled) => {}
                Err(error) => eprintln!("Could not open attachment picker: {error}"),
            },
        );
    });

    let pending_for_cancel = pending_attachment.clone();
    let preview_for_cancel = attachment_preview.clone();
    let picture_for_cancel = attachment_picture.clone();
    let filename_for_cancel = attachment_filename.clone();
    let caption_for_cancel = caption_entry.clone();
    let entry_for_cancel_attachment = message_entry.clone();
    let send_for_cancel_attachment = send_button.clone();
    let attach_for_cancel = attachment_button.clone();
    cancel_attachment_button.connect_clicked(move |_| {
        clear_attachment_preview(
            &pending_for_cancel,
            &preview_for_cancel,
            &picture_for_cancel,
            &filename_for_cancel,
            &caption_for_cancel,
        );
        entry_for_cancel_attachment.set_sensitive(true);
        send_for_cancel_attachment.set_sensitive(true);
        attach_for_cancel.set_sensitive(true);
    });

    let pending_for_send = pending_attachment.clone();
    let caption_for_send = caption_entry.clone();
    let mode_for_attachment_send = composer_mode.clone();
    let handler_for_attachment_send = send_message_handler.clone();
    let preview_for_send = attachment_preview.clone();
    let picture_for_send = attachment_picture.clone();
    let filename_for_send = attachment_filename.clone();
    let entry_for_attachment_send = message_entry.clone();
    let context_for_attachment_send = composer_context.clone();
    let context_label_for_attachment_send = composer_context_label.clone();
    let button_for_attachment_send = send_button.clone();
    let draft_for_attachment_send = saved_draft.clone();
    let attach_for_send = attachment_button.clone();
    attachment_send_button.connect_clicked(move |_| {
        let Some(mut attachment) = pending_for_send.borrow().clone() else {
            return;
        };
        if matches!(*mode_for_attachment_send.borrow(), ComposerMode::Edit(_)) {
            return;
        }
        attachment.caption = caption_for_send.text().to_string();
        let submission = ComposerSubmission {
            text: String::new(),
            mode: *mode_for_attachment_send.borrow(),
            attachment: Some(attachment),
        };
        let send = handler_for_attachment_send.borrow().clone();
        if send.is_some_and(|send| send(submission)) {
            clear_attachment_preview(
                &pending_for_send,
                &preview_for_send,
                &picture_for_send,
                &filename_for_send,
                &caption_for_send,
            );
            entry_for_attachment_send.set_sensitive(true);
            button_for_attachment_send.set_sensitive(true);
            attach_for_send.set_sensitive(true);
            reset_composer(
                &mode_for_attachment_send,
                &entry_for_attachment_send,
                &context_for_attachment_send,
                &context_label_for_attachment_send,
                &button_for_attachment_send,
                &draft_for_attachment_send,
                false,
            );
        }
    });

    let mode_for_cancel = composer_mode.clone();
    let entry_for_cancel = message_entry.clone();
    let context_for_cancel = composer_context.clone();
    let context_label_for_cancel = composer_context_label.clone();
    let button_for_cancel = send_button.clone();
    let attach_button_for_cancel = attachment_button.clone();
    let preview_for_context_cancel = attachment_preview.clone();
    let draft_for_cancel = saved_draft.clone();
    cancel_context_button.connect_clicked(move |_| {
        let restore_draft = matches!(*mode_for_cancel.borrow(), ComposerMode::Edit(_));
        reset_composer(
            &mode_for_cancel,
            &entry_for_cancel,
            &context_for_cancel,
            &context_label_for_cancel,
            &button_for_cancel,
            &draft_for_cancel,
            restore_draft,
        );
        attach_button_for_cancel.set_sensitive(!preview_for_context_cancel.is_visible());
    });

    input_box.append(&attachment_button);
    input_box.append(&message_entry);
    input_box.append(&emoji_button);
    input_box.append(&send_button);
    let composer_box = GtkBox::new(Orientation::Vertical, 0);
    composer_box.append(&attachment_preview);
    composer_box.append(&composer_context);
    composer_box.append(&input_box);

    let content_toolbar = ToolbarView::new();
    content_toolbar.add_top_bar(&content_header);
    content_toolbar.set_content(Some(&empty_status));
    content_toolbar.add_bottom_bar(&composer_box);
    let chat_view = build_chat_view();

    let content_page = NavigationPage::builder()
        .title(gettext("Conversation"))
        .child(&content_toolbar)
        .build();

    let split_view = NavigationSplitView::builder()
        .sidebar(&sidebar_page)
        .content(&content_page)
        .min_sidebar_width(260.0)
        .max_sidebar_width(360.0)
        .build();
    let toast_overlay = ToastOverlay::new();
    toast_overlay.set_child(Some(&split_view));

    let rows = Rc::new(RefCell::new(HashMap::<i64, ChatRow>::new()));
    let selected_chat_id = Rc::new(Cell::new(None));
    let updating_selection = Rc::new(Cell::new(false));
    let chat_selected_handler = Rc::new(RefCell::new(None::<ChatSelectedHandler>));
    let rows_for_selection = rows.clone();
    let selected_for_callback = selected_chat_id.clone();
    let updating_for_callback = updating_selection.clone();
    let chat_title_for_selection = chat_title.clone();
    let split_view_for_selection = split_view.clone();
    let content_toolbar_for_selection = content_toolbar.clone();
    let empty_status_for_selection = empty_status.clone();
    let chat_view_for_selection = chat_view.clone();
    let message_entry_for_selection = message_entry.clone();
    let send_button_for_selection = send_button.clone();
    let attachment_button_for_selection = attachment_button.clone();
    let pending_for_selection = pending_attachment.clone();
    let preview_for_selection = attachment_preview.clone();
    let picture_for_selection = attachment_picture.clone();
    let filename_for_selection = attachment_filename.clone();
    let caption_for_selection = caption_entry.clone();
    let composer_mode_for_selection = composer_mode.clone();
    let composer_context_for_selection = composer_context.clone();
    let composer_context_label_for_selection = composer_context_label.clone();
    let saved_draft_for_selection = saved_draft.clone();
    let handler_for_selection = chat_selected_handler.clone();
    chat_list.connect_row_selected(move |_, selected_row| {
        if updating_for_callback.get() {
            return;
        }
        let Some(selected_row) = selected_row else {
            selected_for_callback.set(None);
            chat_title_for_selection.set_title(&gettext("Select a chat"));
            content_toolbar_for_selection.set_content(Some(&empty_status_for_selection));
            message_entry_for_selection.set_sensitive(false);
            send_button_for_selection.set_sensitive(false);
            attachment_button_for_selection.set_sensitive(false);
            clear_attachment_preview(
                &pending_for_selection,
                &preview_for_selection,
                &picture_for_selection,
                &filename_for_selection,
                &caption_for_selection,
            );
            message_entry_for_selection.set_text("");
            reset_composer(
                &composer_mode_for_selection,
                &message_entry_for_selection,
                &composer_context_for_selection,
                &composer_context_label_for_selection,
                &send_button_for_selection,
                &saved_draft_for_selection,
                false,
            );
            attachment_button_for_selection.set_sensitive(false);
            chat_view_for_selection.clear();
            if let Some(handler) = handler_for_selection.borrow().as_ref() {
                handler(None);
            }
            return;
        };
        let selected_chat = rows_for_selection
            .borrow()
            .values()
            .find(|chat_row| chat_row.widget.as_ptr() == selected_row.as_ptr())
            .map(|chat_row| (chat_row.id, chat_row.title()));
        if let Some((chat_id, title)) = selected_chat {
            selected_for_callback.set(Some(chat_id));
            chat_title_for_selection.set_title(&title);
            split_view_for_selection.set_show_content(true);
            content_toolbar_for_selection.set_content(Some(&chat_view_for_selection.widget));
            chat_view_for_selection.clear();
            message_entry_for_selection.set_sensitive(true);
            send_button_for_selection.set_sensitive(true);
            attachment_button_for_selection.set_sensitive(true);
            clear_attachment_preview(
                &pending_for_selection,
                &preview_for_selection,
                &picture_for_selection,
                &filename_for_selection,
                &caption_for_selection,
            );
            message_entry_for_selection.set_text("");
            reset_composer(
                &composer_mode_for_selection,
                &message_entry_for_selection,
                &composer_context_for_selection,
                &composer_context_label_for_selection,
                &send_button_for_selection,
                &saved_draft_for_selection,
                false,
            );
            if let Some(handler) = handler_for_selection.borrow().as_ref() {
                handler(Some((chat_id, title)));
            }
        }
    });

    let chats = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_results = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_query = Rc::new(RefCell::new(String::new()));
    let local_result_count = Rc::new(Cell::new(0));
    let search_handler = Rc::new(RefCell::new(None::<SearchHandler>));
    let message_action_handler = Rc::new(RefCell::new(None::<MessageActionHandler>));
    let action_handler_for_view = message_action_handler.clone();
    let chats_for_actions = chats.clone();
    let widget_for_actions = toast_overlay.clone();
    chat_view.set_message_action_handler(move |action, message| {
        let Some(handler) = action_handler_for_view.borrow().clone() else {
            return;
        };
        if action == MessageAction::Forward {
            let parent = widget_for_actions
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok());
            show_forward_dialog(
                parent,
                chats_for_actions.borrow().clone(),
                move |destination| {
                    handler(MessageAction::ForwardTo(destination), message.clone());
                },
            );
        } else if action == MessageAction::Delete {
            let parent = widget_for_actions
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok());
            show_delete_dialog(parent, move |revoke| {
                handler(MessageAction::DeleteFor(revoke), message.clone());
            });
        } else {
            handler(action, message);
        }
    });
    let refresh_sidebar: SidebarRefresh = {
        let chats = chats.clone();
        let search_results = search_results.clone();
        let search_query = search_query.clone();
        let local_result_count = local_result_count.clone();
        let rows = rows.clone();
        let chat_list = chat_list.clone();
        let updating_selection = updating_selection.clone();
        let selected_chat_id = selected_chat_id.clone();
        let no_chats_label = no_chats_label.clone();
        let chat_title = chat_title.clone();
        let split_view = split_view.clone();
        let content_toolbar = content_toolbar.clone();
        let empty_status = empty_status.clone();
        let message_entry = message_entry.clone();
        let send_button = send_button.clone();
        let attachment_button = attachment_button.clone();
        let pending_attachment = pending_attachment.clone();
        let attachment_preview = attachment_preview.clone();
        let attachment_picture = attachment_picture.clone();
        let attachment_filename = attachment_filename.clone();
        let caption_entry = caption_entry.clone();
        let composer_mode = composer_mode.clone();
        let saved_draft = saved_draft.clone();
        let composer_context = composer_context.clone();
        let composer_context_label = composer_context_label.clone();
        let chat_view = chat_view.clone();
        let handler = chat_selected_handler.clone();
        Rc::new(move || {
            let query = search_query.borrow().clone();
            let source_chats = chats.borrow();
            let source_results = search_results.borrow();
            let mut visible_chats: Vec<_> = if query.is_empty() {
                source_chats.to_vec()
            } else {
                source_chats
                    .iter()
                    .filter(|chat| chat.matches_search(&query))
                    .cloned()
                    .collect()
            };
            let local_count = visible_chats.len();
            local_result_count.set(local_count);

            if !query.is_empty() {
                let mut visible_ids: HashSet<_> =
                    visible_chats.iter().map(|chat| chat.id).collect();
                for chat in source_results.iter() {
                    if visible_ids.insert(chat.id) {
                        visible_chats.push(chat.clone());
                    }
                }
            }

            let placeholder = if query.is_empty() {
                gettext("No chats to show yet.")
            } else {
                gettext("No conversations found.")
            };
            no_chats_label.set_text(&placeholder);

            let selected_id = selected_chat_id.get();
            let mut all_known_ids: HashSet<_> = source_chats.iter().map(|chat| chat.id).collect();
            all_known_ids.extend(source_results.iter().map(|chat| chat.id));
            let selected_chat = selected_id.and_then(|id| {
                source_chats
                    .iter()
                    .chain(source_results.iter())
                    .find(|chat| chat.id == id)
                    .cloned()
            });
            let selection_was_removed = selected_id.is_some_and(|id| !all_known_ids.contains(&id));

            updating_selection.set(true);
            let incoming_ids: HashSet<_> = visible_chats.iter().map(|chat| chat.id).collect();
            let mut rows = rows.borrow_mut();
            let removed_ids: Vec<_> = rows
                .keys()
                .filter(|chat_id| !incoming_ids.contains(chat_id))
                .copied()
                .collect();
            for chat_id in removed_ids {
                if let Some(chat_row) = rows.remove(&chat_id) {
                    chat_list.remove(&chat_row.widget);
                }
            }

            for chat in &visible_chats {
                if let Some(chat_row) = rows.get(&chat.id) {
                    chat_row.update(chat);
                } else {
                    let chat_row = build_chat_row(chat);
                    chat_list.append(&chat_row.widget);
                    rows.insert(chat.id, chat_row);
                }
                if let Some(chat_row) = rows.get(&chat.id) {
                    chat_row.set_username_match(chat.username_matches_search(&query));
                }
            }

            for (index, chat) in visible_chats.iter().enumerate() {
                let Some(chat_row) = rows.get(&chat.id) else {
                    continue;
                };
                let needs_reorder = chat_list
                    .row_at_index(index as i32)
                    .is_none_or(|current| current.as_ptr() != chat_row.widget.as_ptr());
                if needs_reorder {
                    chat_list.remove(&chat_row.widget);
                    chat_list.insert(&chat_row.widget, index as i32);
                }
            }

            let selected_is_visible = selected_id.is_some_and(|id| incoming_ids.contains(&id));
            if let Some(selected_chat) = selected_chat {
                selected_chat_id.set(Some(selected_chat.id));
                chat_title.set_title(&selected_chat.title);
                if selected_is_visible {
                    if let Some(chat_row) = rows.get(&selected_chat.id) {
                        chat_list.select_row(Some(&chat_row.widget));
                    }
                } else {
                    chat_list.unselect_all();
                }
                split_view.set_show_content(true);
            } else {
                selected_chat_id.set(None);
                chat_list.unselect_all();
                chat_title.set_title(&gettext("Select a chat"));
                split_view.set_show_content(false);
                content_toolbar.set_content(Some(&empty_status));
                message_entry.set_sensitive(false);
                send_button.set_sensitive(false);
                attachment_button.set_sensitive(false);
                clear_attachment_preview(
                    &pending_attachment,
                    &attachment_preview,
                    &attachment_picture,
                    &attachment_filename,
                    &caption_entry,
                );
                message_entry.set_text("");
                reset_composer(
                    &composer_mode,
                    &message_entry,
                    &composer_context,
                    &composer_context_label,
                    &send_button,
                    &saved_draft,
                    false,
                );
                attachment_button.set_sensitive(false);
                chat_view.clear();
            }

            drop(rows);
            drop(source_results);
            drop(source_chats);
            updating_selection.set(false);
            if selection_was_removed {
                if let Some(handler) = handler.borrow().as_ref() {
                    handler(None);
                }
            }
            local_count
        })
    };

    let search_entry_for_changed = search_entry.clone();
    let query_for_changed = search_query.clone();
    let results_for_changed = search_results.clone();
    let refresh_for_changed = refresh_sidebar.clone();
    let handler_for_changed = search_handler.clone();
    search_entry.connect_changed(move |_| {
        let query = search_entry_for_changed.text().to_string();
        *query_for_changed.borrow_mut() = query.clone();
        if query.is_empty() {
            results_for_changed.borrow_mut().clear();
        }
        let local_count = refresh_for_changed();
        if let Some(handler) = handler_for_changed.borrow().as_ref() {
            handler(query, local_count, false);
        }
    });

    let query_for_activate = search_query.clone();
    let count_for_activate = local_result_count.clone();
    let handler_for_activate = search_handler.clone();
    search_entry.connect_activate(move |_| {
        let query = query_for_activate.borrow().clone();
        if let Some(handler) = handler_for_activate.borrow().as_ref() {
            handler(query, count_for_activate.get(), true);
        }
    });

    let key_controller = gtk4::EventControllerKey::new();
    let search_entry_for_escape = search_entry.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == gtk4::gdk::Key::Escape {
            search_entry_for_escape.set_text("");
            gtk4::glib::Propagation::Stop
        } else {
            gtk4::glib::Propagation::Proceed
        }
    });
    search_entry.add_controller(key_controller);

    MainView {
        widget: toast_overlay,
        chat_list,
        chat_rows: rows,
        chats,
        search_results,
        search_query,
        search_entry,
        refresh_sidebar,
        selected_chat_id,
        updating_selection,
        chat_title,
        split_view,
        content_toolbar,
        empty_status,
        chat_view,
        message_entry,
        send_button,
        attachment_button,
        composer_mode,
        saved_draft,
        composer_context,
        composer_context_label,
        attachment_preview,
        attachment_picture,
        attachment_filename,
        caption_entry,
        pending_attachment,
        chat_selected_handler,
        send_message_handler,
        message_action_handler,
        search_handler,
    }
}

impl MainView {
    pub fn select_chat(&self, chat_id: i64) -> bool {
        if self.chat_rows.borrow().get(&chat_id).is_none() {
            self.clear_search();
        }
        let rows = self.chat_rows.borrow();
        let Some(row) = rows.get(&chat_id) else {
            return false;
        };
        self.chat_list.select_row(Some(&row.widget));
        self.split_view.set_show_content(true);
        true
    }

    pub fn is_chat_selected(&self, chat_id: i64) -> bool {
        self.selected_chat_id.get() == Some(chat_id)
    }

    pub fn set_chat_selected_handler<F>(&self, handler: F)
    where
        F: Fn(Option<(i64, String)>) + 'static,
    {
        *self.chat_selected_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_send_message_handler<F>(&self, handler: F)
    where
        F: Fn(ComposerSubmission) -> bool + 'static,
    {
        *self.send_message_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_message_action_handler<F>(&self, handler: F)
    where
        F: Fn(MessageAction, MessageItem) + 'static,
    {
        *self.message_action_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn mark_video_download_stopped(&self, file_id: i64) {
        self.chat_view.mark_video_download_stopped(file_id);
    }

    pub fn begin_reply(&self, message: &MessageItem) {
        if matches!(*self.composer_mode.borrow(), ComposerMode::Edit(_)) {
            reset_composer(
                &self.composer_mode,
                &self.message_entry,
                &self.composer_context,
                &self.composer_context_label,
                &self.send_button,
                &self.saved_draft,
                true,
            );
        }
        self.attachment_button
            .set_sensitive(!self.attachment_preview.is_visible());
        *self.composer_mode.borrow_mut() = ComposerMode::Reply(message.id);
        let excerpt = message
            .caption
            .as_deref()
            .unwrap_or(&message.text)
            .chars()
            .take(80)
            .collect::<String>();
        self.composer_context_label.set_text(&gettext_format(
            "Replying to {sender}: {text}",
            &[("sender", &message.sender_name), ("text", &excerpt)],
        ));
        self.composer_context.set_visible(true);
        self.message_entry.grab_focus();
    }

    pub fn begin_edit(&self, message: &MessageItem) {
        if !matches!(*self.composer_mode.borrow(), ComposerMode::Edit(_)) {
            *self.saved_draft.borrow_mut() = Some(self.message_entry.text().to_string());
        }
        clear_attachment_preview(
            &self.pending_attachment,
            &self.attachment_preview,
            &self.attachment_picture,
            &self.attachment_filename,
            &self.caption_entry,
        );
        self.message_entry.set_sensitive(true);
        self.send_button.set_sensitive(true);
        self.attachment_button.set_sensitive(false);
        *self.composer_mode.borrow_mut() = ComposerMode::Edit(message.id);
        self.message_entry.set_text(&message.text);
        self.composer_context_label.set_text(&gettext_format(
            "Editing message {id}",
            &[("id", &message.id.to_string())],
        ));
        self.composer_context.set_visible(true);
        self.message_entry.grab_focus();
    }

    pub fn set_search_handler<F>(&self, handler: F)
    where
        F: Fn(String, usize, bool) + 'static,
    {
        *self.search_handler.borrow_mut() = Some(Rc::new(handler));
        if !self.search_query.borrow().is_empty() {
            (self.refresh_sidebar)();
        }
    }

    pub fn set_messages(&self, chat_id: i64, messages: &[MessageItem]) {
        if self.selected_chat_id.get() == Some(chat_id) {
            self.chat_view.set_messages(messages);
        }
    }

    pub fn set_history_messages(&self, chat_id: i64, messages: &[MessageItem], prepend: bool) {
        if self.selected_chat_id.get() == Some(chat_id) {
            if prepend {
                self.chat_view.prepend_messages(messages);
            } else {
                self.chat_view.set_messages(messages);
            }
        }
    }

    pub fn update_message(&self, message: &MessageItem) {
        if self.selected_chat_id.get() == Some(message.chat_id) {
            self.chat_view.update_message(message);
        }
    }

    pub fn remove_messages(&self, chat_id: i64, message_ids: &[i64]) {
        if self.selected_chat_id.get() == Some(chat_id) {
            self.chat_view.remove_messages(chat_id, message_ids);
        }
    }

    pub fn set_load_older_handler<F>(&self, handler: F)
    where
        F: Fn() + 'static,
    {
        self.chat_view.set_load_older_handler(handler);
    }

    pub fn show_toast(&self, message: &str) {
        self.widget.add_toast(Toast::new(message));
    }

    pub fn set_chats(&self, chats: &[ChatItem]) {
        *self.chats.borrow_mut() = chats.to_vec();
        (self.refresh_sidebar)();
    }

    pub fn set_search_results(&self, chats: &[ChatItem]) {
        *self.search_results.borrow_mut() = chats.to_vec();
        (self.refresh_sidebar)();
    }

    pub fn clear_search(&self) {
        self.search_entry.set_text("");
        *self.search_query.borrow_mut() = String::new();
        self.search_results.borrow_mut().clear();
        (self.refresh_sidebar)();
    }

    pub fn clear_selection(&self) {
        self.updating_selection.set(true);
        self.chat_list.unselect_all();
        self.selected_chat_id.set(None);
        self.chat_title.set_title(&gettext("Select a chat"));
        self.split_view.set_show_content(false);
        self.content_toolbar.set_content(Some(&self.empty_status));
        self.message_entry.set_sensitive(false);
        self.send_button.set_sensitive(false);
        self.attachment_button.set_sensitive(false);
        clear_attachment_preview(
            &self.pending_attachment,
            &self.attachment_preview,
            &self.attachment_picture,
            &self.attachment_filename,
            &self.caption_entry,
        );
        self.message_entry.set_text("");
        reset_composer(
            &self.composer_mode,
            &self.message_entry,
            &self.composer_context,
            &self.composer_context_label,
            &self.send_button,
            &self.saved_draft,
            false,
        );
        self.attachment_button.set_sensitive(false);
        self.chat_view.clear();
        self.updating_selection.set(false);
        if let Some(handler) = self.chat_selected_handler.borrow().as_ref() {
            handler(None);
        }
    }
}

fn submit_message(
    entry: &Entry,
    mode: &Rc<RefCell<ComposerMode>>,
    context: &GtkBox,
    context_label: &Label,
    button: &Button,
    saved_draft: &Rc<RefCell<Option<String>>>,
    handler: &Rc<RefCell<Option<SendMessageHandler>>>,
) {
    let text = entry.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    let submission = ComposerSubmission {
        text,
        mode: *mode.borrow(),
        attachment: None,
    };
    let send = handler.borrow().clone();
    if send.is_some_and(|send| send(submission.clone())) {
        if matches!(submission.mode, ComposerMode::Edit(_)) {
            reset_composer(
                mode,
                entry,
                context,
                context_label,
                button,
                saved_draft,
                true,
            );
        } else {
            entry.set_text("");
            reset_composer(
                mode,
                entry,
                context,
                context_label,
                button,
                saved_draft,
                false,
            );
        }
        entry.grab_focus();
    }
}

fn reset_composer(
    mode: &Rc<RefCell<ComposerMode>>,
    entry: &Entry,
    context: &GtkBox,
    context_label: &Label,
    button: &Button,
    saved_draft: &Rc<RefCell<Option<String>>>,
    restore_draft: bool,
) {
    *mode.borrow_mut() = ComposerMode::Normal;
    context.set_visible(false);
    context_label.set_text("");
    button.set_icon_name("mail-send-symbolic");
    button.set_tooltip_text(Some(&gettext("Send")));
    entry.set_placeholder_text(Some(&gettext("Write a message...")));
    if restore_draft {
        if let Some(draft) = saved_draft.borrow_mut().take() {
            entry.set_text(&draft);
        }
    } else {
        saved_draft.borrow_mut().take();
    }
}

/// Sets translated accessibility label, description, and optional popup hint on a widget.
fn set_accessible_metadata(
    widget: &impl IsA<gtk4::Accessible>,
    label: &str,
    description: &str,
    has_popup: bool,
) {
    if has_popup {
        widget.update_property(&[
            gtk4::accessible::Property::Label(label),
            gtk4::accessible::Property::Description(description),
            gtk4::accessible::Property::HasPopup(true),
        ]);
    } else {
        widget.update_property(&[
            gtk4::accessible::Property::Label(label),
            gtk4::accessible::Property::Description(description),
        ]);
    }
}

/// Opens GTK4's native emoji chooser on the entry's text delegate while
/// keeping focus on the message field and preserving cursor/selection state.
fn open_emoji_picker(entry: &Entry) {
    if !entry.is_sensitive() {
        return;
    }
    let Some(text) = entry
        .delegate()
        .and_then(|delegate| delegate.downcast::<gtk4::Text>().ok())
    else {
        return;
    };
    if !text.has_focus() {
        entry.grab_focus_without_selecting();
    }
    text.emit_insert_emoji();
}

fn clear_attachment_preview(
    pending: &Rc<RefCell<Option<AttachmentSubmission>>>,
    preview: &GtkBox,
    picture: &Picture,
    filename: &Label,
    caption: &Entry,
) {
    pending.borrow_mut().take();
    preview.set_visible(false);
    picture.set_filename(None::<&std::path::Path>);
    picture.set_visible(false);
    filename.set_text("");
    caption.set_text("");
}

fn build_attachment_file_dialog() -> gtk4::FileDialog {
    let all_filter = gtk4::FileFilter::new();
    all_filter.set_name(Some(&gettext("All files")));
    all_filter.add_pattern("*");

    let media_filter = gtk4::FileFilter::new();
    media_filter.set_name(Some(&gettext("Photos and videos")));
    media_filter.add_mime_type("image/*");
    media_filter.add_mime_type("video/*");

    let video_filter = gtk4::FileFilter::new();
    video_filter.set_name(Some(&gettext("Videos")));
    for mime in [
        "video/mp4",
        "video/quicktime",
        "video/x-matroska",
        "video/webm",
        "video/x-msvideo",
    ] {
        video_filter.add_mime_type(mime);
    }
    for pattern in ["*.mp4", "*.mov", "*.mkv", "*.webm", "*.avi"] {
        video_filter.add_pattern(pattern);
    }

    let filters = gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&media_filter);
    filters.append(&video_filter);
    filters.append(&all_filter);

    let dialog = gtk4::FileDialog::builder()
        .title(gettext("Select a file to send"))
        .accept_label(gettext("Attach"))
        .filters(&filters)
        .default_filter(&media_filter)
        .build();
    dialog
}

fn is_image_content_type(content_type: &str) -> bool {
    gio::content_type_get_mime_type(content_type)
        .is_some_and(|mime_type| mime_type.starts_with("image/"))
}

fn is_video_content_type(content_type: &str) -> bool {
    gio::content_type_get_mime_type(content_type)
        .is_some_and(|mime_type| mime_type.starts_with("video/"))
}

fn detect_attachment_kind(content_type: &str, path: &std::path::Path) -> AttachmentKind {
    if is_image_content_type(content_type) {
        return AttachmentKind::Photo;
    }
    if is_video_content_type(content_type) {
        return AttachmentKind::Video;
    }
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v") => AttachmentKind::Video,
        _ => AttachmentKind::Document,
    }
}

#[allow(deprecated)]
fn show_forward_dialog(
    parent: Option<gtk4::Window>,
    chats: Vec<ChatItem>,
    on_select: impl Fn(i64) + 'static,
) {
    let dialog = gtk4::Dialog::builder()
        .title(gettext("Forward to"))
        .modal(true)
        .default_width(360)
        .default_height(480)
        .build();
    if let Some(parent) = parent.as_ref() {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_button(&gettext("Cancel"), gtk4::ResponseType::Cancel);
    let forward_button = dialog.add_button(&gettext("Forward"), gtk4::ResponseType::Accept);
    forward_button.set_sensitive(false);
    let content = dialog.content_area();
    let search = SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search conversations...")));
    search.set_margin_top(8);
    search.set_margin_start(8);
    search.set_margin_end(8);
    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::Single);
    let empty_label = Label::new(Some(&gettext("No conversations found.")));
    empty_label.add_css_class("dim-label");
    list.set_placeholder(Some(&empty_label));
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let body = GtkBox::new(Orientation::Vertical, 8);
    body.append(&search);
    body.append(&scroll);
    content.append(&body);

    let chats = Rc::new(chats);
    let refresh = {
        let chats = chats.clone();
        let list = list.clone();
        Rc::new(move |query: &str| {
            while let Some(row) = list.first_child() {
                list.remove(&row);
            }
            let query = query.trim().trim_start_matches('@').to_lowercase();
            for chat in chats
                .iter()
                .filter(|chat| query.is_empty() || chat.matches_search(&query))
            {
                let label_text = if chat.username.is_empty() {
                    chat.title.clone()
                } else {
                    format!(
                        "{} · @{}",
                        chat.title,
                        chat.username.trim_start_matches('@')
                    )
                };
                let label = Label::new(Some(&label_text));
                label.set_xalign(0.0);
                label.set_margin_top(8);
                label.set_margin_bottom(8);
                label.set_margin_start(12);
                label.set_margin_end(12);
                let row = ListBoxRow::new();
                row.set_widget_name(&chat.id.to_string());
                row.set_child(Some(&label));
                list.append(&row);
            }
        })
    };
    refresh("");
    let refresh_for_search = refresh.clone();
    search.connect_search_changed(move |entry| {
        refresh_for_search(&entry.text());
    });

    let on_select = Rc::new(on_select);
    let forward_button_for_selection = forward_button.clone();
    list.connect_row_selected(move |_, row| {
        forward_button_for_selection.set_sensitive(row.is_some());
    });
    let dialog_for_activate = dialog.clone();
    let on_select_for_activate = on_select.clone();
    list.connect_row_activated(move |_, row| {
        if let Ok(chat_id) = row.widget_name().parse::<i64>() {
            on_select_for_activate(chat_id);
            dialog_for_activate.close();
        }
    });
    let list_for_response = list.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk4::ResponseType::Accept {
            if let Some(row) = list_for_response.selected_row() {
                if let Ok(chat_id) = row.widget_name().parse::<i64>() {
                    on_select(chat_id);
                }
            }
        }
        dialog.close();
    });
    dialog.present();
}

#[allow(deprecated)]
fn show_delete_dialog(parent: Option<gtk4::Window>, on_select: impl Fn(bool) + 'static) {
    let dialog = gtk4::Dialog::builder()
        .title(gettext("Delete message"))
        .modal(true)
        .default_width(360)
        .build();
    if let Some(parent) = parent.as_ref() {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_button(&gettext("Cancel"), gtk4::ResponseType::Cancel);
    dialog.connect_response(|dialog, _| dialog.close());

    let content = dialog.content_area();
    let description = Label::new(Some(&gettext(
        "Choose whether to delete this message only for you or for everyone.",
    )));
    description.set_wrap(true);
    description.set_margin_top(12);
    description.set_margin_start(12);
    description.set_margin_end(12);
    let actions = GtkBox::new(Orientation::Vertical, 8);
    actions.set_margin_top(12);
    actions.set_margin_bottom(12);
    actions.set_margin_start(12);
    actions.set_margin_end(12);
    let delete_for_me = Button::with_label(&gettext("Only for me"));
    let delete_for_everyone = Button::with_label(&gettext("For everyone"));
    delete_for_me.add_css_class("destructive-action");
    delete_for_everyone.add_css_class("destructive-action");
    actions.append(&delete_for_me);
    actions.append(&delete_for_everyone);
    content.append(&description);
    content.append(&actions);

    let dialog_for_me = dialog.clone();
    let dialog_for_everyone = dialog.clone();
    let on_select_for_me = Rc::new(on_select);
    let on_select_for_everyone = on_select_for_me.clone();
    delete_for_me.connect_clicked(move |_| {
        on_select_for_me(false);
        dialog_for_me.close();
    });
    delete_for_everyone.connect_clicked(move |_| {
        on_select_for_everyone(true);
        dialog_for_everyone.close();
    });
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::{detect_attachment_kind, is_image_content_type, AttachmentKind};
    use std::path::Path;

    #[test]
    fn identifies_image_content_types_for_photo_uploads() {
        assert!(is_image_content_type("image/png"));
        assert!(is_image_content_type("image/jpeg"));
        assert!(!is_image_content_type("application/pdf"));
        assert!(!is_image_content_type("text/plain"));
    }

    #[test]
    fn detects_video_and_document_attachments() {
        assert_eq!(
            detect_attachment_kind("video/mp4", Path::new("/tmp/clip.mp4")),
            AttachmentKind::Video
        );
        assert_eq!(
            detect_attachment_kind("application/octet-stream", Path::new("/tmp/clip.mkv")),
            AttachmentKind::Video
        );
        assert_eq!(
            detect_attachment_kind("application/pdf", Path::new("/tmp/doc.pdf")),
            AttachmentKind::Document
        );
    }
}