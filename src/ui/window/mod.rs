use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita::glib::object::ObjectType;
use libadwaita::{
    HeaderBar, NavigationPage, NavigationSplitView, StatusPage, Toast, ToastOverlay, ToolbarView,
    WindowTitle,
};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;
use crate::telegram::models::ChatItem;

use super::chat_row::install_css;
use super::chat_view::{build_chat_view, ChatView, MessageAction, MessageActionMenuLayout};

mod account_switcher;
mod attachments;
mod composer;
mod dialogs;
mod sidebar;

pub use account_switcher::AccountMenuItem;
pub use attachments::{AttachmentKind, AttachmentSubmission};
use composer::{build_message_composer, MessageComposer, SendMessageHandler};
pub use composer::{ComposerMode, ComposerSubmission};
use dialogs::{show_delete_dialog, show_forward_dialog};
use sidebar::{build_sidebar, Sidebar};

type MessageActionHandler = Rc<dyn Fn(MessageAction, MessageItem)>;

#[derive(Clone)]
struct ConversationState {
    chat_title: WindowTitle,
    split_view: NavigationSplitView,
    content_toolbar: ToolbarView,
    empty_status: StatusPage,
    chat_view: ChatView,
    composer: MessageComposer,
}

impl ConversationState {
    fn show_empty_state(&self) {
        self.chat_title.set_title(&gettext("Select a chat"));
        self.split_view.set_show_content(false);
        self.content_toolbar.set_content(Some(&self.empty_status));
        self.composer.reset_state(false);
        self.chat_view.clear();
    }

    fn show_chat(&self, title: &str) {
        self.chat_title.set_title(title);
        self.split_view.set_show_content(true);
        self.content_toolbar.set_content(Some(&self.chat_view.widget));
        self.chat_view.clear();
        self.composer.reset_state(true);
    }
}

pub struct MainView {
    pub widget: ToastOverlay,
    sidebar: Sidebar,
    conversation: ConversationState,
    send_message_handler: Rc<RefCell<Option<SendMessageHandler>>>,
    message_action_handler: Rc<RefCell<Option<MessageActionHandler>>>,
}

pub fn build_main_view(send_on_enter: Rc<Cell<bool>>) -> MainView {
    install_css();
    super::chat_view::install_css();

    let content_header = HeaderBar::new();
    let chat_title = WindowTitle::new(&gettext("Select a chat"), "");
    content_header.set_title_widget(Some(&chat_title));

    let sidebar = build_sidebar(&chat_title);

    let empty_status = StatusPage::builder()
        .icon_name("mail-send-symbolic")
        .title(gettext("Welcome to AdwaGram"))
        .description(gettext(
            "Choose a conversation from the sidebar to get started.",
        ))
        .vexpand(true)
        .build();

    let send_message_handler = Rc::new(RefCell::new(None::<SendMessageHandler>));
    let composer = build_message_composer(send_on_enter, &send_message_handler);

    let content_toolbar = ToolbarView::new();
    content_toolbar.add_top_bar(&content_header);
    content_toolbar.set_content(Some(&empty_status));
    content_toolbar.add_bottom_bar(&composer.widget);
    let chat_view = build_chat_view();

    let content_page = NavigationPage::builder()
        .title(gettext("Conversation"))
        .child(&content_toolbar)
        .build();

    let split_view = NavigationSplitView::builder()
        .sidebar(&sidebar.widget)
        .content(&content_page)
        .min_sidebar_width(260.0)
        .max_sidebar_width(360.0)
        .build();
    let toast_overlay = ToastOverlay::new();
    toast_overlay.set_child(Some(&split_view));

    let conversation = ConversationState {
        chat_title,
        split_view,
        content_toolbar,
        empty_status,
        chat_view: chat_view.clone(),
        composer,
    };

    let selected_for_callback = sidebar.selected_chat_id.clone();
    let updating_for_callback = sidebar.updating_selection.clone();
    let conversation_for_selection = conversation.clone();
    let handler_for_selection = sidebar.chat_selected_handler.clone();
    sidebar
        .selection_model
        .connect_selected_item_notify(move |selection_model| {
            if updating_for_callback.get() {
                return;
            }
            let Some(item) = selection_model
                .selected_item()
                .and_downcast::<gtk4::glib::BoxedAnyObject>()
            else {
                selected_for_callback.set(None);
                conversation_for_selection.show_empty_state();
                if let Some(handler) = handler_for_selection.borrow().as_ref() {
                    handler(None);
                }
                return;
            };
            let (chat, _) = &*item.borrow::<(crate::telegram::models::ChatItem, bool)>();
            let chat_id = chat.id;
            let title = chat.title.clone();
            selected_for_callback.set(Some(chat_id));
            conversation_for_selection.show_chat(&title);
            if let Some(handler) = handler_for_selection.borrow().as_ref() {
                handler(Some((chat_id, title)));
            }
        });

    let message_action_handler = Rc::new(RefCell::new(None::<MessageActionHandler>));
    let action_handler_for_view = message_action_handler.clone();
    let chats_for_actions = sidebar.chats.clone();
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

    MainView {
        widget: toast_overlay,
        sidebar,
        conversation,
        send_message_handler,
        message_action_handler,
    }
}

impl MainView {
    pub fn select_chat(&self, chat_id: i64) -> bool {
        let find_position = || -> Option<u32> {
            let model = self.sidebar.selection_model.model()?;
            for index in 0..model.n_items() {
                if let Some(item) = model.item(index).and_downcast::<gtk4::glib::BoxedAnyObject>() {
                    let (chat, _) = &*item.borrow::<(crate::telegram::models::ChatItem, bool)>();
                    if chat.id == chat_id {
                        return Some(index);
                    }
                }
            }
            None
        };

        let position = match find_position() {
            Some(pos) => pos,
            None => {
                self.clear_search();
                match find_position() {
                    Some(pos) => pos,
                    None => return false,
                }
            }
        };
        self.sidebar.selection_model.set_selected(position);
        self.conversation.split_view.set_show_content(true);
        true
    }

    pub fn is_chat_selected(&self, chat_id: i64) -> bool {
        self.sidebar.selected_chat_id.get() == Some(chat_id)
    }

    pub fn set_chat_selected_handler<F>(&self, handler: F)
    where
        F: Fn(Option<(i64, String)>) + 'static,
    {
        self.sidebar.set_chat_selected_handler(handler);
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

    pub fn set_chat_loading(&self, loading: bool) {
        self.conversation.chat_view.set_loading(loading);
    }

    pub fn set_action_menu_layout(&self, layout: MessageActionMenuLayout) {
        self.conversation.chat_view.set_action_menu_layout(layout);
    }

    pub fn mark_video_download_stopped(&self, file_id: i64) {
        self.conversation.chat_view.mark_video_download_stopped(file_id);
    }

    pub fn begin_reply(&self, message: &MessageItem) {
        self.conversation.composer.begin_reply(message);
    }

    pub fn begin_edit(&self, message: &MessageItem) {
        self.conversation.composer.begin_edit(message);
    }

    pub fn set_search_handler<F>(&self, handler: F)
    where
        F: Fn(String, usize, bool) + 'static,
    {
        self.sidebar.set_search_handler(handler);
    }

    pub fn set_messages(&self, chat_id: i64, messages: &[MessageItem]) {
        if self.sidebar.selected_chat_id.get() == Some(chat_id) {
            self.conversation.split_view.set_show_content(true);
            self.conversation
                .content_toolbar
                .set_content(Some(&self.conversation.chat_view.widget));
            self.conversation.chat_view.set_messages(messages);
        }
    }

    pub fn set_history_messages(&self, chat_id: i64, messages: &[MessageItem], prepend: bool) {
        if self.sidebar.selected_chat_id.get() == Some(chat_id) {
            self.conversation.split_view.set_show_content(true);
            self.conversation
                .content_toolbar
                .set_content(Some(&self.conversation.chat_view.widget));
            if prepend {
                self.conversation.chat_view.prepend_messages(messages);
            } else {
                self.conversation.chat_view.set_messages(messages);
            }
        }
    }

    pub fn update_message(&self, message: &MessageItem) {
        if self.sidebar.selected_chat_id.get() == Some(message.chat_id) {
            self.conversation.chat_view.update_message(message);
        }
    }

    pub fn remove_messages(&self, chat_id: i64, message_ids: &[i64]) {
        if self.sidebar.selected_chat_id.get() == Some(chat_id) {
            self.conversation.chat_view.remove_messages(chat_id, message_ids);
        }
    }

    pub fn set_load_older_handler<F>(&self, handler: F)
    where
        F: Fn() + 'static,
    {
        self.conversation.chat_view.set_load_older_handler(handler);
    }

    pub fn show_toast(&self, message: &str) {
        self.widget.add_toast(Toast::new(message));
    }

    pub fn set_accounts(&self, accounts: &[AccountMenuItem]) {
        self.sidebar.set_accounts(accounts);
    }

    pub fn set_chats(&self, chats: &[ChatItem]) {
        self.sidebar.set_chats(chats);
    }

    pub fn set_search_results(&self, chats: &[ChatItem]) {
        self.sidebar.set_search_results(chats);
    }

    pub fn clear_search(&self) {
        self.sidebar.clear_search();
    }

    pub fn clear_selection(&self) {
        self.sidebar.updating_selection.set(true);
        self.sidebar
            .selection_model
            .set_selected(gtk4::INVALID_LIST_POSITION);
        self.sidebar.selected_chat_id.set(None);
        self.conversation.show_empty_state();
        self.sidebar.updating_selection.set(false);
        if let Some(handler) = self.sidebar.chat_selected_handler.borrow().as_ref() {
            handler(None);
        }
    }

    pub fn is_window_active(&self) -> bool {
        self.widget
            .root()
            .and_then(|root| root.downcast::<gtk4::Window>().ok())
            .is_some_and(|window| window.is_active())
    }
}