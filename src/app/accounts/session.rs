use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use libadwaita::glib;
use libadwaita::prelude::*;

use crate::app::chats::request_account_chat_list;
use crate::app::state::{AccountSession, ApplicationState};
use crate::app::updates::process_update;
use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageStore;
use crate::telegram::models::ChatStore;
use crate::ui::login_wizard::LoginWizard;

use super::profile::sync_account_menu;

pub(crate) fn start_account(state: &Rc<ApplicationState>, account_id: String, show_wizard: bool) {
    if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
        if show_wizard {
            session.wizard_requested = true;
            *state.wizard_account_id.borrow_mut() = Some(account_id);
        }
        return;
    }

    let client_and_updates = (|| {
        let runtime = state
            .runtime
            .as_ref()
            .ok_or_else(|| "il runtime TDLib non è disponibile".to_owned())?;
        let (database_directory, files_directory) = state
            .manager
            .borrow()
            .directories(&account_id)
            .map_err(|error| error.to_string())?;
        runtime
            .create_client(database_directory, files_directory)
            .map_err(|error| error.to_string())
    })();

    let (client, updates, startup_error) = match client_and_updates {
        Ok((client, updates)) => (Some(Rc::new(client)), Some(updates), None),
        Err(error) => (None, None, Some(error)),
    };
    let weak_state = Rc::downgrade(state);
    let wizard_account_id = account_id.clone();
    let on_cancel: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(state) = weak_state.upgrade() {
            cancel_login_wizard(&state, &wizard_account_id);
        }
    });
    let wizard = Rc::new(LoginWizard::new(client.clone(), on_cancel));
    if let Some(error) = startup_error.as_deref() {
        wizard.show_error(&gettext_format(
            "Could not initialize TDLib: {error}",
            &[("error", error)],
        ));
    }

    state.sessions.borrow_mut().insert(
        account_id.clone(),
        AccountSession {
            client,
            wizard,
            ready: false,
            wizard_requested: show_wizard,
            chat_store: ChatStore::default(),
            open_chat_id: None,
            message_store: MessageStore::default(),
            pending_reply_sends: HashMap::new(),
            next_reply_send_id: 0,
            pending_photo_paths_by_extra: HashMap::new(),
            photo_paths_by_message_id: HashMap::new(),
            next_attachment_send_id: 0,
            downloaded_photo_paths: HashMap::new(),
            requested_photo_file_ids: HashSet::new(),
            requested_reply_message_ids: HashSet::new(),
            user_names: HashMap::new(),
            requested_user_ids: HashSet::new(),
            requested_chat_ids: HashSet::new(),
            search_query: String::new(),
            search_generation: 0,
            local_search_ids: Vec::new(),
            server_search_ids: Vec::new(),
            local_search_sent: false,
            server_search_sent: false,
            history_generation: 0,
            history_request_id: None,
            next_history_request_id: 0,
            history_request_is_older: false,
            oldest_message_id: None,
            has_more_history: true,
            initial_history_retry_attempted: false,
            connection_state: None,
            connection_was_waiting: false,
            logout_requested: false,
            logout_completion: None,
            user_id: None,
            avatar_file_id: None,
            chat_avatar_file_targets: HashMap::new(),
        },
    );
    if show_wizard {
        *state.wizard_account_id.borrow_mut() = Some(account_id.clone());
    }

    if let Some(updates) = updates {
        let weak_state = Rc::downgrade(state);
        glib::MainContext::default().spawn_local(async move {
            eprintln!("TDLib GTK update consumer started ({account_id})");
            let mut processed_in_batch = 0u32;
            while let Ok(update) = updates.recv().await {
                let Some(state) = weak_state.upgrade() else {
                    break;
                };
                process_update(&state, &account_id, update);
                processed_in_batch = processed_in_batch.wrapping_add(1);
                if processed_in_batch >= 20 && !updates.is_empty() {
                    processed_in_batch = 0;
                    glib::timeout_future(std::time::Duration::ZERO).await;
                }
            }
            eprintln!("TDLib GTK update consumer stopped ({account_id})");
        });
    }
}

pub(crate) fn add_account(state: &Rc<ApplicationState>) {
    let profile = match state.manager.borrow_mut().create_account() {
        Ok(profile) => profile,
        Err(error) => {
            eprintln!("Impossibile creare un account: {error}");
            return;
        }
    };
    start_account(state, profile.id.clone(), true);
    if let Some(session) = state.sessions.borrow().get(&profile.id) {
        state.window.set_content(Some(&session.wizard.widget));
    }
    sync_account_menu(state);
}

pub(crate) fn activate_account(state: &Rc<ApplicationState>, account_id: &str) {
    let is_logging_out = state
        .sessions
        .borrow()
        .get(account_id)
        .is_some_and(|session| session.logout_requested);
    if is_logging_out {
        let current_account_id = state.active_account_id.borrow().clone();
        if let Err(error) = state.manager.borrow_mut().set_active(&current_account_id) {
            eprintln!("Could not restore the active account selection: {error}");
        }
        state
            .main_view
            .show_toast(&gettext("This account is currently disconnecting."));
        sync_account_menu(state);
        return;
    }
    if let Err(error) = state.manager.borrow_mut().set_active(account_id) {
        eprintln!("Could not activate account: {error}");
        return;
    }
    start_account(state, account_id.to_owned(), false);
    let (is_ready, client) = state
        .sessions
        .borrow()
        .get(account_id)
        .map(|session| (session.ready, session.client.clone()))
        .unwrap_or((false, None));
    if !is_ready {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.wizard_requested = true;
            *state.wizard_account_id.borrow_mut() = Some(account_id.to_owned());
        }
    } else if let Some(client) = client {
        request_account_chat_list(&client);
    }
    show_account(state, account_id);
    sync_account_menu(state);
}

pub(crate) fn cancel_login_wizard(state: &Rc<ApplicationState>, account_id: &str) {
    if state.wizard_account_id.borrow().as_deref() != Some(account_id) {
        return;
    }
    *state.wizard_account_id.borrow_mut() = None;
    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        session.wizard_requested = false;
    }
    let active_account_id = state.active_account_id.borrow().clone();
    show_account(state, &active_account_id);
    sync_account_menu(state);
}

pub(crate) fn show_account(state: &Rc<ApplicationState>, account_id: &str) {
    let account_changed = state.active_account_id.borrow().as_str() != account_id;
    if account_changed {
        state.main_view.clear_selection();
        *state.active_account_id.borrow_mut() = account_id.to_owned();
        state.main_view.clear_search();
    }
    let session = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };
        (
            session.ready,
            session.wizard_requested,
            session.wizard.widget.clone(),
            session.chat_store.ordered_chats(),
        )
    };
    if session.0 || !session.1 {
        state.main_view.set_chats(&session.3);
        state.window.set_content(Some(&state.main_view.widget));
    } else {
        state.window.set_content(Some(&session.2));
    }
    sync_account_menu(state);
}