use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    gio, Box as GtkBox, Button, Entry, Label, ListBox, MenuButton, Orientation, PolicyType,
    ScrolledWindow, SelectionMode,
};
use libadwaita::{
    HeaderBar, NavigationPage, NavigationSplitView, StatusPage, ToolbarView, WindowTitle,
};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;
use crate::telegram::models::ChatItem;

use super::chat_row::{build_chat_row, install_css, ChatRow};
use super::chat_view::{build_chat_view, ChatView};

type ChatSelectedHandler = Rc<dyn Fn(Option<(i64, String)>)>;
type SendMessageHandler = Rc<dyn Fn(String) -> bool>;

pub struct MainView {
    pub widget: NavigationSplitView,
    chat_list: ListBox,
    rows: Rc<RefCell<HashMap<i64, ChatRow>>>,
    selected_chat_id: Rc<Cell<Option<i64>>>,
    updating_selection: Rc<Cell<bool>>,
    chat_title: WindowTitle,
    split_view: NavigationSplitView,
    content_toolbar: ToolbarView,
    empty_status: StatusPage,
    chat_view: ChatView,
    message_entry: Entry,
    send_button: Button,
    chat_selected_handler: Rc<RefCell<Option<ChatSelectedHandler>>>,
    send_message_handler: Rc<RefCell<Option<SendMessageHandler>>>,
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
    let no_chats = Label::new(Some(&gettext("No chats to show yet.")));
    no_chats.add_css_class("dim-label");
    chat_list.set_placeholder(Some(&no_chats));

    let sidebar_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vexpand(true)
        .child(&chat_list)
        .build();

    let sidebar_toolbar = ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_scroll));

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

    let message_entry = Entry::builder()
        .placeholder_text(gettext("Write a message..."))
        .hexpand(true)
        .build();

    let send_button = Button::builder()
        .icon_name("mail-send-symbolic")
        .tooltip_text(gettext("Send"))
        .build();
    send_button.add_css_class("suggested-action");
    send_button.add_css_class("circular");
    message_entry.set_sensitive(false);
    send_button.set_sensitive(false);

    let send_message_handler = Rc::new(RefCell::new(None::<SendMessageHandler>));
    let handler_for_button = send_message_handler.clone();
    let entry_for_button = message_entry.clone();
    send_button.connect_clicked(move |_| {
        submit_message(&entry_for_button, &handler_for_button);
    });

    let handler_for_entry = send_message_handler.clone();
    let entry_for_activate = message_entry.clone();
    message_entry.connect_activate(move |_| {
        if send_on_enter.get() {
            submit_message(&entry_for_activate, &handler_for_entry);
        }
    });

    input_box.append(&message_entry);
    input_box.append(&send_button);

    let content_toolbar = ToolbarView::new();
    content_toolbar.add_top_bar(&content_header);
    content_toolbar.set_content(Some(&empty_status));
    content_toolbar.add_bottom_bar(&input_box);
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
            if let Some(handler) = handler_for_selection.borrow().as_ref() {
                handler(Some((chat_id, title)));
            }
        }
    });

    MainView {
        widget: split_view.clone(),
        chat_list,
        rows,
        selected_chat_id,
        updating_selection,
        chat_title,
        split_view,
        content_toolbar,
        empty_status,
        chat_view,
        message_entry,
        send_button,
        chat_selected_handler,
        send_message_handler,
    }
}

impl MainView {
    pub fn set_chat_selected_handler<F>(&self, handler: F)
    where
        F: Fn(Option<(i64, String)>) + 'static,
    {
        *self.chat_selected_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_send_message_handler<F>(&self, handler: F)
    where
        F: Fn(String) -> bool + 'static,
    {
        *self.send_message_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_messages(&self, chat_id: i64, messages: &[MessageItem]) {
        if self.selected_chat_id.get() == Some(chat_id) {
            self.chat_view.set_messages(messages);
        }
    }

    pub fn set_chats(&self, chats: &[ChatItem]) {
        let selected_chat_id = self.selected_chat_id.get();
        let incoming_ids: HashSet<_> = chats.iter().map(|chat| chat.id).collect();
        let selection_was_removed =
            selected_chat_id.is_some_and(|chat_id| !incoming_ids.contains(&chat_id));
        self.updating_selection.set(true);

        let mut rows = self.rows.borrow_mut();
        let removed_ids: Vec<_> = rows
            .keys()
            .filter(|chat_id| !incoming_ids.contains(chat_id))
            .copied()
            .collect();
        for chat_id in removed_ids {
            if let Some(chat_row) = rows.remove(&chat_id) {
                self.chat_list.remove(&chat_row.widget);
            }
        }

        for chat in chats {
            if let Some(chat_row) = rows.get(&chat.id) {
                chat_row.update(chat);
            } else {
                let chat_row = build_chat_row(chat);
                self.chat_list.append(&chat_row.widget);
                rows.insert(chat.id, chat_row);
            }
        }

        for (index, chat) in chats.iter().enumerate() {
            let Some(chat_row) = rows.get(&chat.id) else {
                continue;
            };
            let needs_reorder = self
                .chat_list
                .row_at_index(index as i32)
                .is_none_or(|current| current.as_ptr() != chat_row.widget.as_ptr());
            if needs_reorder {
                self.chat_list.remove(&chat_row.widget);
                self.chat_list.insert(&chat_row.widget, index as i32);
            }
        }

        if let Some(chat_id) = selected_chat_id.filter(|id| incoming_ids.contains(id)) {
            if let Some(chat_row) = rows.get(&chat_id) {
                self.selected_chat_id.set(Some(chat_id));
                self.chat_title.set_title(&chat_row.title());
                self.chat_list.select_row(Some(&chat_row.widget));
                self.split_view.set_show_content(true);
            }
        } else {
            self.selected_chat_id.set(None);
            self.chat_list.unselect_all();
            self.chat_title.set_title(&gettext("Select a chat"));
            self.split_view.set_show_content(false);
            self.content_toolbar.set_content(Some(&self.empty_status));
            self.message_entry.set_sensitive(false);
            self.send_button.set_sensitive(false);
            self.chat_view.clear();
        }

        drop(rows);
        self.updating_selection.set(false);
        if selection_was_removed {
            if let Some(handler) = self.chat_selected_handler.borrow().as_ref() {
                handler(None);
            }
        }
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
        self.chat_view.clear();
        self.updating_selection.set(false);
        if let Some(handler) = self.chat_selected_handler.borrow().as_ref() {
            handler(None);
        }
    }
}

fn submit_message(entry: &Entry, handler: &Rc<RefCell<Option<SendMessageHandler>>>) {
    let text = entry.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    let send = handler.borrow().clone();
    if send.is_some_and(|send| send(text)) {
        entry.set_text("");
        entry.grab_focus();
    }
}
