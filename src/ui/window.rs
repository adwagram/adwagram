use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    gio, Box as GtkBox, Button, Entry, Label, ListBox, MenuButton, Orientation, PolicyType,
    ScrolledWindow, SearchEntry, SelectionMode,
};
use libadwaita::{
    HeaderBar, NavigationPage, NavigationSplitView, StatusPage, Toast, ToastOverlay, ToolbarView,
    WindowTitle,
};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;
use crate::telegram::models::ChatItem;

use super::chat_row::{build_chat_row, install_css, ChatRow};
use super::chat_view::{build_chat_view, ChatView};

type ChatSelectedHandler = Rc<dyn Fn(Option<(i64, String)>)>;
type SendMessageHandler = Rc<dyn Fn(String) -> bool>;
type SearchHandler = Rc<dyn Fn(String, usize, bool)>;
type SidebarRefresh = Rc<dyn Fn() -> usize>;

pub struct MainView {
    pub widget: ToastOverlay,
    chat_list: ListBox,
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
    chat_selected_handler: Rc<RefCell<Option<ChatSelectedHandler>>>,
    send_message_handler: Rc<RefCell<Option<SendMessageHandler>>>,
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

    let chats = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_results = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_query = Rc::new(RefCell::new(String::new()));
    let local_result_count = Rc::new(Cell::new(0));
    let search_handler = Rc::new(RefCell::new(None::<SearchHandler>));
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
        chat_selected_handler,
        send_message_handler,
        search_handler,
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
