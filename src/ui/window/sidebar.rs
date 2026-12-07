use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    gio, glib, Box as GtkBox, Label, ListItem, ListView, MenuButton, Orientation, Overlay,
    PolicyType, ScrolledWindow, SearchEntry, SignalListItemFactory, SingleSelection, Spinner,
};
use libadwaita::{HeaderBar, NavigationPage, ToolbarView, WindowTitle};

use crate::i18n::gettext;
use crate::telegram::models::ChatItem;
use crate::ui::chat_row::{build_chat_row_widgets, install_css, ChatRowWidgets};
use crate::ui::chat_view;

use super::account_switcher::{build_account_switcher, AccountMenuItem, AccountSwitcher};

type ChatSelectedHandler = Rc<dyn Fn(Option<(i64, String)>)>;
type SearchHandler = Rc<dyn Fn(String, usize, bool)>;
type SidebarRefresh = Rc<dyn Fn() -> usize>;

const SIDEBAR_REFRESH_DEBOUNCE_MS: u64 = 35;

#[derive(Clone)]
pub(super) struct Sidebar {
    pub(super) widget: NavigationPage,
    pub(super) account_switcher: AccountSwitcher,
    pub(super) chat_list: ListView,
    pub(super) selection_model: SingleSelection,
    pub(super) chats: Rc<RefCell<Vec<ChatItem>>>,
    pub(super) search_results: Rc<RefCell<Vec<ChatItem>>>,
    pub(super) search_query: Rc<RefCell<String>>,
    pub(super) search_entry: SearchEntry,
    pub(super) loading: Rc<Cell<bool>>,
    pub(super) refresh_scheduled: Rc<Cell<bool>>,
    pub(super) refresh_sidebar: SidebarRefresh,
    pub(super) selected_chat_id: Rc<Cell<Option<i64>>>,
    pub(super) updating_selection: Rc<Cell<bool>>,
    pub(super) chat_selected_handler: Rc<RefCell<Option<ChatSelectedHandler>>>,
    pub(super) search_handler: Rc<RefCell<Option<SearchHandler>>>,
}

pub(super) fn build_sidebar(chat_title: &WindowTitle) -> Sidebar {
    install_css();
    chat_view::install_css();

    let sidebar_header = HeaderBar::new();
    sidebar_header.set_title_widget(Some(&WindowTitle::new("AdwaGram", "")));

    let account_switcher = build_account_switcher();

    let main_menu = gio::Menu::new();
    let preferences_label = gettext("Preferences");
    let about_label = gettext("About AdwaGram");
    main_menu.append(Some(&preferences_label), Some("app.preferences"));
    main_menu.append(Some(&about_label), Some("app.about"));

    let main_menu_button = MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&main_menu)
        .tooltip_text(gettext("Main menu"))
        .build();
    sidebar_header.pack_end(&main_menu_button);

    let list_store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection_model = SingleSelection::new(Some(list_store.clone()));
    selection_model.set_autoselect(false);
    selection_model.set_can_unselect(true);

    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, list_item| {
        let Some(list_item) = list_item.downcast_ref::<ListItem>() else {
            return;
        };
        let widgets = build_chat_row_widgets();
        list_item.set_child(Some(&widgets.container));
    });
    factory.connect_bind(|_, list_item| {
        let Some(list_item) = list_item.downcast_ref::<ListItem>() else {
            return;
        };
        let Some(item) = list_item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let Some(container) = list_item.child().and_downcast::<GtkBox>() else {
            return;
        };
        let Some(widgets) = ChatRowWidgets::from_container(&container) else {
            return;
        };
        let (chat, username_matches) = &*item.borrow::<(ChatItem, bool)>();
        widgets.update(chat);
        widgets.set_username_match(*username_matches);
    });

    let chat_list = ListView::new(Some(selection_model.clone()), Some(factory));
    chat_list.add_css_class("navigation-sidebar");

    let loading_spinner = Spinner::new();
    loading_spinner.set_halign(gtk4::Align::Center);
    loading_spinner.start();

    let no_chats_label = Label::new(Some(&gettext("Loading chats…")));
    no_chats_label.add_css_class("dim-label");
    no_chats_label.set_halign(gtk4::Align::Center);

    let placeholder_box = GtkBox::new(Orientation::Vertical, 8);
    placeholder_box.set_valign(gtk4::Align::Center);
    placeholder_box.set_vexpand(true);
    placeholder_box.append(&loading_spinner);
    placeholder_box.append(&no_chats_label);
    let sidebar_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vexpand(true)
        .child(&chat_list)
        .build();

    let sidebar_overlay = Overlay::new();
    sidebar_overlay.set_vexpand(true);
    sidebar_overlay.set_child(Some(&sidebar_scroll));
    sidebar_overlay.add_overlay(&placeholder_box);

    let account_toolbar = GtkBox::new(Orientation::Horizontal, 8);
    account_toolbar.set_margin_top(6);
    account_toolbar.set_margin_bottom(2);
    account_toolbar.set_margin_start(12);
    account_toolbar.set_margin_end(12);
    account_toolbar.set_valign(gtk4::Align::Center);
    account_toolbar.append(&account_switcher.widget);

    let toolbar_spacer = GtkBox::new(Orientation::Horizontal, 0);
    toolbar_spacer.set_hexpand(true);
    account_toolbar.append(&toolbar_spacer);

    let search_entry = SearchEntry::new();
    search_entry.set_placeholder_text(Some(&gettext("Search by name, surname or @username...")));
    search_entry.set_margin_top(6);
    search_entry.set_margin_bottom(8);
    search_entry.set_margin_start(12);
    search_entry.set_margin_end(12);

    let sidebar_content = GtkBox::new(Orientation::Vertical, 0);
    sidebar_content.append(&account_toolbar);
    sidebar_content.append(&search_entry);
    sidebar_content.append(&sidebar_overlay);

    let sidebar_toolbar = ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_content));

    let sidebar_page = NavigationPage::builder()
        .title(gettext("Chats"))
        .child(&sidebar_toolbar)
        .build();

    let chats = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_results = Rc::new(RefCell::new(Vec::<ChatItem>::new()));
    let search_query = Rc::new(RefCell::new(String::new()));
    let local_result_count = Rc::new(Cell::new(0));
    let loading = Rc::new(Cell::new(true));
    let refresh_scheduled = Rc::new(Cell::new(false));
    let selected_chat_id = Rc::new(Cell::new(None));
    let updating_selection = Rc::new(Cell::new(false));
    let chat_selected_handler: Rc<RefCell<Option<ChatSelectedHandler>>> =
        Rc::new(RefCell::new(None));
    let search_handler: Rc<RefCell<Option<SearchHandler>>> = Rc::new(RefCell::new(None));

    let refresh_sidebar: SidebarRefresh = {
        let chats = chats.clone();
        let search_results = search_results.clone();
        let search_query = search_query.clone();
        let local_result_count = local_result_count.clone();
        let list_store = list_store.clone();
        let selection_model = selection_model.clone();
        let loading = loading.clone();
        let loading_spinner = loading_spinner.clone();
        let placeholder_box = placeholder_box.clone();
        let refresh_scheduled = refresh_scheduled.clone();
        let updating_selection = updating_selection.clone();
        let selected_chat_id = selected_chat_id.clone();
        let no_chats_label = no_chats_label.clone();
        let chat_title = chat_title.clone();
        let handler = chat_selected_handler.clone();
        Rc::new(move || {
            refresh_scheduled.set(false);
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

            let show_spinner = loading.get() && visible_chats.is_empty() && query.is_empty();
            placeholder_box.set_visible(visible_chats.is_empty());
            loading_spinner.set_visible(show_spinner);
            if show_spinner {
                loading_spinner.start();
            } else {
                loading_spinner.stop();
            }

            let placeholder = if show_spinner {
                gettext("Loading chats…")
            } else if query.is_empty() {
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
            let items: Vec<glib::BoxedAnyObject> = visible_chats
                .iter()
                .map(|chat| {
                    let username_matches = chat.username_matches_search(&query);
                    glib::BoxedAnyObject::new((chat.clone(), username_matches))
                })
                .collect();
            list_store.splice(0, list_store.n_items(), &items);

            if let Some(selected_chat) = selected_chat {
                selected_chat_id.set(Some(selected_chat.id));
                chat_title.set_title(&selected_chat.title);
                if let Some(pos) = visible_chats.iter().position(|c| c.id == selected_chat.id) {
                    selection_model.set_selected(pos as u32);
                } else {
                    selection_model.set_selected(gtk4::INVALID_LIST_POSITION);
                }
            } else {
                selected_chat_id.set(None);
                selection_model.set_selected(gtk4::INVALID_LIST_POSITION);
                chat_title.set_title(&gettext("Select a chat"));
            }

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

    Sidebar {
        widget: sidebar_page,
        account_switcher,
        chat_list,
        selection_model,
        chats,
        search_results,
        search_query,
        search_entry,
        loading,
        refresh_scheduled,
        refresh_sidebar,
        selected_chat_id,
        updating_selection,
        chat_selected_handler,
        search_handler,
    }
}

fn schedule_refresh(refresh_sidebar: &SidebarRefresh, refresh_scheduled: &Rc<Cell<bool>>) {
    if refresh_scheduled.replace(true) {
        return;
    }
    let refresh_sidebar = refresh_sidebar.clone();
    let refresh_scheduled = refresh_scheduled.clone();
    glib::timeout_add_local(Duration::from_millis(SIDEBAR_REFRESH_DEBOUNCE_MS), move || {
        refresh_scheduled.set(false);
        (refresh_sidebar)();
        glib::ControlFlow::Break
    });
}

impl Sidebar {
    pub(super) fn refresh(&self) -> usize {
        self.refresh_scheduled.set(false);
        (self.refresh_sidebar)()
    }

    pub(super) fn set_loading(&self, loading: bool) {
        self.loading.set(loading);
        schedule_refresh(&self.refresh_sidebar, &self.refresh_scheduled);
    }

    pub(super) fn set_accounts(&self, accounts: &[AccountMenuItem]) {
        self.account_switcher.set_accounts(accounts);
    }

    pub(super) fn set_chats(&self, chats: &[ChatItem]) {
        *self.chats.borrow_mut() = chats.to_vec();
        if !chats.is_empty() {
            self.loading.set(false);
        }
        schedule_refresh(&self.refresh_sidebar, &self.refresh_scheduled);
    }

    pub(super) fn set_search_results(&self, chats: &[ChatItem]) {
        *self.search_results.borrow_mut() = chats.to_vec();
        schedule_refresh(&self.refresh_sidebar, &self.refresh_scheduled);
    }

    pub(super) fn clear_search(&self) {
        self.search_entry.set_text("");
        *self.search_query.borrow_mut() = String::new();
        self.search_results.borrow_mut().clear();
        self.refresh();
    }

    pub(super) fn set_chat_selected_handler<F>(&self, handler: F)
    where
        F: Fn(Option<(i64, String)>) + 'static,
    {
        *self.chat_selected_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub(super) fn set_search_handler<F>(&self, handler: F)
    where
        F: Fn(String, usize, bool) + 'static,
    {
        *self.search_handler.borrow_mut() = Some(Rc::new(handler));
        if !self.search_query.borrow().is_empty() {
            self.refresh();
        }
    }
}