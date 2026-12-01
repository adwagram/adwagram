pub mod i18n;
mod telegram;
mod ui;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use libadwaita::{AboutDialog, Application, ApplicationWindow, StatusPage};
use serde_json::{json, Value};

use i18n::{gettext, gettext_format};
use telegram::accounts::AccountManager;
use telegram::client::{Client, TdlibRuntime};
use telegram::messages::{MessageItem, MessageStatus, MessageStore};
use telegram::models::ChatStore;
use ui::login_wizard::LoginWizard;
use ui::window::MainView;

const APP_ID: &str = "io.github.adwagram.AdwaGram";

struct AccountSession {
    client: Option<Rc<Client>>,
    wizard: Rc<LoginWizard>,
    ready: bool,
    wizard_requested: bool,
    chat_store: ChatStore,
    open_chat_id: Option<i64>,
    message_store: MessageStore,
    user_names: HashMap<i64, String>,
    requested_user_ids: HashSet<i64>,
}

struct ApplicationState {
    manager: Rc<RefCell<AccountManager>>,
    runtime: Option<Rc<TdlibRuntime>>,
    sessions: RefCell<HashMap<String, AccountSession>>,
    window: ApplicationWindow,
    main_view: MainView,
    active_account_id: RefCell<String>,
    wizard_account_id: RefCell<Option<String>>,
    send_on_enter: Rc<Cell<bool>>,
}

fn main() -> glib::ExitCode {
    if let Err(error) = i18n::init() {
        eprintln!("Failed to initialize gettext: {error}");
        return glib::ExitCode::FAILURE;
    }

    let app = Application::builder().application_id(APP_ID).build();
    let state_slot = Rc::new(RefCell::new(None::<Rc<ApplicationState>>));
    register_actions(&app, Rc::downgrade(&state_slot));

    let state_for_activate = Rc::downgrade(&state_slot);
    app.connect_activate(move |app| {
        let Some(state_slot) = state_for_activate.upgrade() else {
            return;
        };
        if let Some(state) = state_slot.borrow().as_ref() {
            state.window.present();
            return;
        }

        let manager = match AccountManager::open() {
            Ok(manager) => Rc::new(RefCell::new(manager)),
            Err(error) => {
                eprintln!("Impossibile caricare gli account: {error}");
                show_startup_error(app, &error.to_string());
                return;
            }
        };
        let runtime = match TdlibRuntime::new() {
            Ok(runtime) => Some(Rc::new(runtime)),
            Err(error) => {
                eprintln!("Impossibile avviare TDLib: {error}");
                None
            }
        };

        let send_on_enter = Rc::new(Cell::new(true));
        let main_view = ui::window::build_main_view(send_on_enter.clone());
        let window = ApplicationWindow::builder()
            .application(app)
            .title("AdwaGram")
            .default_width(980)
            .default_height(660)
            .content(&main_view.widget)
            .build();

        let (first_profile, show_wizard) = {
            let mut manager = manager.borrow_mut();
            if manager.profiles().is_empty() {
                match manager.create_account() {
                    Ok(profile) => (Some(profile.id), true),
                    Err(error) => {
                        eprintln!("Impossibile creare il primo account: {error}");
                        show_startup_error(app, &error.to_string());
                        return;
                    }
                }
            } else {
                (manager.active_id().map(str::to_owned), false)
            }
        };
        let Some(active_account_id) = first_profile else {
            show_startup_error(app, &gettext("Could not select an account."));
            return;
        };

        let state = Rc::new(ApplicationState {
            manager,
            runtime,
            sessions: RefCell::new(HashMap::new()),
            window,
            main_view,
            active_account_id: RefCell::new(active_account_id.clone()),
            wizard_account_id: RefCell::new(None),
            send_on_enter,
        });
        let weak_state = Rc::downgrade(&state);
        state.main_view.set_chat_selected_handler(move |selection| {
            if let Some(state) = weak_state.upgrade() {
                handle_chat_selection(&state, selection);
            }
        });
        let weak_state = Rc::downgrade(&state);
        state.main_view.set_send_message_handler(move |text| {
            weak_state
                .upgrade()
                .is_some_and(|state| send_message(&state, &text))
        });
        *state_slot.borrow_mut() = Some(state.clone());
        start_account(&state, active_account_id.clone(), show_wizard);
        show_account(&state, &active_account_id);
        state.window.present();
    });

    app.run()
}

fn register_actions(app: &Application, state_slot: Weak<RefCell<Option<Rc<ApplicationState>>>>) {
    let preferences = gio::SimpleAction::new("preferences", None);
    let state_for_preferences = state_slot.clone();
    let app_weak = app.downgrade();
    preferences.connect_activate(move |_, _| {
        let Some(state_slot) = state_for_preferences.upgrade() else {
            return;
        };
        let Some(state) = state_slot.borrow().as_ref().cloned() else {
            return;
        };
        let Some(app) = app_weak.upgrade() else {
            return;
        };

        let weak_state = Rc::downgrade(&state);
        let on_activate: Rc<dyn Fn(String)> = Rc::new(move |account_id| {
            if let Some(state) = weak_state.upgrade() {
                activate_account(&state, &account_id);
            }
        });
        let weak_state = Rc::downgrade(&state);
        let on_add: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(state) = weak_state.upgrade() {
                add_account(&state);
            }
        });
        let weak_state = Rc::downgrade(&state);
        let on_disconnect: Rc<dyn Fn(String)> = Rc::new(move |account_id| {
            if let Some(state) = weak_state.upgrade() {
                disconnect_account(&state, &account_id);
            }
        });

        ui::preferences::present(
            &app,
            &state.window,
            state.manager.clone(),
            on_activate,
            on_add,
            on_disconnect,
            state.send_on_enter.clone(),
        );
    });
    app.add_action(&preferences);
    app.set_accels_for_action("app.preferences", &["<Control>comma"]);

    let add_account_action = gio::SimpleAction::new("add-account", None);
    let state_for_add = state_slot.clone();
    add_account_action.connect_activate(move |_, _| {
        if let Some(state_slot) = state_for_add.upgrade() {
            if let Some(state) = state_slot.borrow().as_ref() {
                add_account(state);
            }
        }
    });
    app.add_action(&add_account_action);

    let about = gio::SimpleAction::new("about", None);
    let state_for_about = state_slot;
    about.connect_activate(move |_, _| {
        let Some(state_slot) = state_for_about.upgrade() else {
            return;
        };
        let Some(state) = state_slot.borrow().as_ref().cloned() else {
            return;
        };
        let dialog = AboutDialog::builder()
            .application_name("AdwaGram")
            .application_icon(APP_ID)
            .developer_name(gettext("AdwaGram contributors"))
            .version(env!("CARGO_PKG_VERSION"))
            .website("https://github.com/adwagram/adwagram")
            .build();
        dialog.present(Some(&state.window));
    });
    app.add_action(&about);
}

fn start_account(state: &Rc<ApplicationState>, account_id: String, show_wizard: bool) {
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
            user_names: HashMap::new(),
            requested_user_ids: HashSet::new(),
        },
    );
    if show_wizard {
        *state.wizard_account_id.borrow_mut() = Some(account_id.clone());
    }

    if let Some(updates) = updates {
        let weak_state = Rc::downgrade(state);
        glib::MainContext::default().spawn_local(async move {
            eprintln!("TDLib GTK update consumer started ({account_id})");
            while let Ok(update) = updates.recv().await {
                let Some(state) = weak_state.upgrade() else {
                    break;
                };
                process_update(&state, &account_id, update);
            }
            eprintln!("TDLib GTK update consumer stopped ({account_id})");
        });
    }
}

fn process_update(state: &Rc<ApplicationState>, account_id: &str, update: Value) {
    let update_type = update.get("@type").and_then(Value::as_str);
    process_message_update(state, account_id, &update);

    if update_type == Some("chats")
        && update.get("@extra").and_then(Value::as_str) == Some("adwagram-initial-chat-list")
    {
        let chat_ids = update.get("chat_ids").and_then(Value::as_array);
        eprintln!(
            "TDLib getChats response ({account_id}): {} chat IDs",
            chat_ids.map_or(0, Vec::len)
        );
        let client = state
            .sessions
            .borrow()
            .get(account_id)
            .and_then(|session| session.client.clone());
        if let (Some(client), Some(chat_ids)) = (client, chat_ids) {
            let chat_count = chat_ids.len();
            for (index, chat_id) in chat_ids
                .iter()
                .enumerate()
                .filter_map(|(index, id)| id.as_i64().map(|id| (index, id)))
            {
                let fallback_order = (chat_count - index) as i64;
                if let Err(error) = client.send(json!({
                    "@type": "getChat",
                        "chat_id": chat_id,
                        "@extra": format!("adwagram-chat-snapshot:{fallback_order}")
                })) {
                    eprintln!("Impossibile caricare una chat iniziale: {error}");
                }
            }
        }
    }

    if update_type == Some("ok") {
        match update.get("@extra").and_then(Value::as_str) {
            Some("adwagram-load-chats") => {
                eprintln!("TDLib loadChats request accepted ({account_id})");
            }
            Some("adwagram-initial-chat-list") => {
                eprintln!("TDLib getChats request completed ({account_id})");
            }
            _ => {}
        }
    }

    let is_chat_update = matches!(
        update_type,
        Some("chat")
            | Some("updateNewChat")
            | Some("updateChatPosition")
            | Some("updateChatLastMessage")
            | Some("updateChatTitle")
            | Some("updateChatReadInbox")
    );
    let initial_snapshot_order = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(|extra| extra.strip_prefix("adwagram-chat-snapshot:"))
        .and_then(|order| order.parse::<i64>().ok());
    let (applied_update, visible_count, updated_chats) = {
        let mut sessions = state.sessions.borrow_mut();
        if let Some(session) = sessions.get_mut(account_id) {
            let applied_update = match initial_snapshot_order {
                Some(order) => session
                    .chat_store
                    .apply_initial_chat_snapshot(&update, order),
                None => session.chat_store.apply_update(&update),
            };
            let chats = session.chat_store.ordered_chats();
            let visible_count = chats.len();
            (
                applied_update,
                visible_count,
                applied_update.then_some(chats),
            )
        } else {
            (false, 0, None)
        }
    };
    if is_chat_update {
        let order = main_order_value(&update)
            .map(Value::to_string)
            .unwrap_or_else(|| "missing".to_owned());
        eprintln!(
            "TDLib chat update ({account_id}): type={update_type:?}, applied={applied_update}, main_order={order}, snapshot_order={initial_snapshot_order:?}, visible={visible_count}"
        );
    }
    if let Some(chats) = updated_chats {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_chats(&chats);
            eprintln!(
                "GTK sidebar updated ({account_id}): rendered {} chat rows",
                chats.len()
            );
        }
    }

    if update.get("@extra").and_then(Value::as_str) == Some("adwagram-me") {
        if let Some(account_user) = account_user(&update) {
            let display_name = [
                account_user
                    .get("first_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                account_user
                    .get("last_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
            let username = account_username(account_user);
            let phone_number = account_user
                .get("phone_number")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let Err(error) = state.manager.borrow_mut().update_identity(
                account_id,
                (!display_name.is_empty()).then_some(display_name),
                username,
                phone_number,
            ) {
                eprintln!("Impossibile aggiornare il profilo account: {error}");
            }
        }
    }

    let auth_state = update
        .pointer("/authorization_state/@type")
        .and_then(Value::as_str);
    if let Some(auth_state) = auth_state {
        eprintln!("TDLib authorization state ({account_id}): {auth_state}");
        let (wizard, client, was_ready) = {
            let sessions = state.sessions.borrow();
            let Some(session) = sessions.get(account_id) else {
                return;
            };
            (
                session.wizard.clone(),
                session.client.clone(),
                session.ready,
            )
        };
        let is_ready = wizard.handle_authorization_state(&update);
        if is_ready && !was_ready {
            eprintln!("TDLib authorization ready ({account_id}); requesting initial chat list");
            if let Some(client) = client {
                if let Err(error) = client.send(json!({
                    "@type": "getMe",
                    "@extra": "adwagram-me"
                })) {
                    eprintln!("Impossibile caricare il profilo Telegram: {error}");
                }
                // getChats provides an initial snapshot; loadChats keeps the list in sync.
                if let Err(error) = client.send(json!({
                    "@type": "getChats",
                    "@extra": "adwagram-initial-chat-list",
                    "chat_list": {"@type": "chatListMain"},
                    "limit": 50
                })) {
                    eprintln!("Impossibile leggere la lista iniziale delle chat: {error}");
                }
                if let Err(error) = client.send(json!({
                    "@type": "loadChats",
                    "@extra": "adwagram-load-chats",
                    "chat_list": {"@type": "chatListMain"},
                    "limit": 50
                })) {
                    eprintln!("Impossibile caricare le chat di Telegram: {error}");
                }
            }
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session.ready = true;
                session.wizard_requested = false;
            }
            if state.wizard_account_id.borrow().as_deref() == Some(account_id) {
                if state.active_account_id.borrow().as_str() != account_id {
                    state.main_view.clear_selection();
                }
                if let Err(error) = state.manager.borrow_mut().set_active(account_id) {
                    eprintln!("Impossibile selezionare l'account autenticato: {error}");
                }
                *state.active_account_id.borrow_mut() = account_id.to_owned();
                *state.wizard_account_id.borrow_mut() = None;
            }
            if state.active_account_id.borrow().as_str() == account_id {
                let chats = state
                    .sessions
                    .borrow()
                    .get(account_id)
                    .map(|session| session.chat_store.ordered_chats())
                    .unwrap_or_default();
                state.main_view.set_chats(&chats);
                state.window.set_content(Some(&state.main_view.widget));
                eprintln!(
                    "GTK sidebar shown ({account_id}): {} cached chat rows",
                    chats.len()
                );
            }
        }
    } else if update_type == Some("error") {
        let code = update.get("code").and_then(Value::as_i64);
        let request = update.get("@extra").and_then(Value::as_str);
        let fallback_message = gettext("Unexpected TDLib error");
        let message = update
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or(&fallback_message);
        if code == Some(404) && request == Some("adwagram-load-chats") {
            eprintln!("TDLib loadChats reached the end of the list ({account_id}): {message}");
        } else {
            eprintln!("Errore TDLib ({account_id}, request={request:?}, code={code:?}): {message}");
        }
        if !(code == Some(404) && request == Some("adwagram-load-chats"))
            && state.active_account_id.borrow().as_str() == account_id
        {
            if let Some(session) = state.sessions.borrow().get(account_id) {
                let message = telegram_error_message(code, message);
                session.wizard.show_error(&message);
            }
        }
    }
}

fn handle_chat_selection(state: &Rc<ApplicationState>, selection: Option<(i64, String)>) {
    let account_id = state.active_account_id.borrow().clone();
    let (client, previous_chat_id) = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(&account_id) else {
            return;
        };
        (session.client.clone(), session.open_chat_id)
    };
    let selected_chat_id = selection.as_ref().map(|(chat_id, _)| *chat_id);
    if selected_chat_id == previous_chat_id {
        return;
    }

    if let (Some(client), Some(chat_id)) = (client.as_ref(), previous_chat_id) {
        if let Err(error) = client.send(json!({"@type": "closeChat", "chat_id": chat_id})) {
            eprintln!("Impossibile chiudere la conversazione precedente: {error}");
        }
    }

    if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
        session.open_chat_id = selected_chat_id;
        session.message_store.clear();
    }

    let Some((chat_id, _)) = selection else {
        return;
    };
    let Some(client) = client else {
        return;
    };

    if let Err(error) = client.send(json!({"@type": "openChat", "chat_id": chat_id})) {
        eprintln!("Impossibile aprire la conversazione: {error}");
    }
    if let Err(error) = client.send(json!({
        "@type": "getChatHistory",
        "@extra": format!("adwagram-history:{chat_id}"),
        "chat_id": chat_id,
        "from_message_id": 0,
        "offset": 0,
        "limit": 50,
        "only_local": false
    })) {
        eprintln!("Impossibile caricare la cronologia: {error}");
    }
}

fn send_message(state: &Rc<ApplicationState>, text: &str) -> bool {
    let account_id = state.active_account_id.borrow().clone();
    let (client, chat_id) = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(&account_id) else {
            return false;
        };
        (session.client.clone(), session.open_chat_id)
    };
    let (Some(client), Some(chat_id)) = (client, chat_id) else {
        return false;
    };
    match client.send(json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": {
                "@type": "formattedText",
                "text": text
            }
        }
    })) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Impossibile inviare il messaggio: {error}");
            false
        }
    }
}

fn process_message_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    match update.get("@type").and_then(Value::as_str) {
        Some("user") => process_sender_user_response(state, account_id, update),
        Some("messages") => process_history_response(state, account_id, update),
        Some("updateNewMessage") => process_new_message(state, account_id, update),
        Some("updateMessageSendSucceeded") => {
            process_message_send_succeeded(state, account_id, update)
        }
        Some("updateMessageSendFailed") => process_message_send_failed(state, account_id, update),
        Some("updateDeleteMessages") => process_deleted_messages(state, account_id, update),
        _ => {}
    }
}

fn process_sender_user_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(user_id) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(|extra| extra.strip_prefix("adwagram-sender-user:"))
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return;
    };
    let name = [
        update
            .get("first_name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        update
            .get("last_name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    if update.get("id").and_then(Value::as_i64) != Some(user_id) || name.is_empty() {
        return;
    }

    let (chat_id, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.user_names.insert(user_id, name.clone());
        session.requested_user_ids.remove(&user_id);
        session.message_store.update_sender_name(user_id, &name);
        (session.open_chat_id, session.message_store.ordered())
    };
    if let Some(chat_id) = chat_id {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_messages(chat_id, &messages);
        }
    }
}

fn process_history_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(chat_id) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(|extra| extra.strip_prefix("adwagram-history:"))
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return;
    };
    let Some(raw_messages) = update.get("messages").and_then(Value::as_array) else {
        return;
    };
    let (message_ids, requested_users, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let mut message_ids = Vec::new();
        let mut requested_users = Vec::new();
        for raw_message in raw_messages {
            let Some((message, requested_user)) = prepare_message(session, raw_message) else {
                continue;
            };
            message_ids.push(message.id);
            if let Some(user_id) = requested_user {
                requested_users.push(user_id);
            }
            session.message_store.upsert(message);
        }
        (
            message_ids,
            requested_users,
            session.message_store.ordered(),
        )
    };
    request_sender_users(state, account_id, requested_users);
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
    }
    mark_messages_viewed(state, account_id, chat_id, message_ids);
}

fn process_new_message(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(message) = update.get("message") else {
        return;
    };
    let Some(chat_id) = message.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let result = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let Some((message, requested_user)) = prepare_message(session, message) else {
            return;
        };
        let message_id = message.id;
        session.message_store.upsert(message);
        (message_id, requested_user, session.message_store.ordered())
    };
    if let Some(user_id) = result.1 {
        request_sender_users(state, account_id, vec![user_id]);
    }
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &result.2);
    }
    mark_messages_viewed(state, account_id, chat_id, vec![result.0]);
}

fn process_message_send_succeeded(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(message) = update.get("message") else {
        return;
    };
    let (Some(chat_id), Some(old_id)) = (
        message.get("chat_id").and_then(Value::as_i64),
        update.get("old_message_id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let (requested_user, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let Some((message, requested_user)) = prepare_message(session, message) else {
            return;
        };
        session.message_store.replace(old_id, message);
        (requested_user, session.message_store.ordered())
    };
    if let Some(user_id) = requested_user {
        request_sender_users(state, account_id, vec![user_id]);
    }
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
    }
}

fn process_message_send_failed(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(message) = update.get("message") else {
        return;
    };
    let (Some(chat_id), Some(old_id)) = (
        message.get("chat_id").and_then(Value::as_i64),
        update.get("old_message_id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        if let Some((mut message, _)) = prepare_message(session, message) {
            message.status = MessageStatus::Failed;
            if message.id == old_id {
                session.message_store.upsert(message);
            } else {
                session.message_store.replace(old_id, message);
            }
        } else {
            session.message_store.mark_failed(old_id);
        }
        session.message_store.ordered()
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
    }
}

fn process_deleted_messages(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    if update.get("from_cache").and_then(Value::as_bool) != Some(false) {
        return;
    }
    let (Some(chat_id), Some(message_ids)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("message_ids").and_then(Value::as_array),
    ) else {
        return;
    };
    let messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let message_ids: Vec<_> = message_ids.iter().filter_map(Value::as_i64).collect();
        session.message_store.remove(&message_ids);
        session.message_store.ordered()
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
    }
}

fn prepare_message(
    session: &mut AccountSession,
    raw_message: &Value,
) -> Option<(MessageItem, Option<i64>)> {
    let chat_id = raw_message.get("chat_id").and_then(Value::as_i64)?;
    let sender_user_id = raw_message
        .pointer("/sender_id/@type")
        .and_then(Value::as_str)
        .filter(|kind| *kind == "messageSenderUser")
        .and_then(|_| raw_message.pointer("/sender_id/user_id"))
        .and_then(Value::as_i64);
    let resolved_name = sender_user_id.and_then(|id| session.user_names.get(&id).cloned());
    let fallback_name = session
        .chat_store
        .get(chat_id)
        .map(|chat| {
            if chat.is_group {
                gettext("Unknown sender")
            } else {
                chat.title.clone()
            }
        })
        .unwrap_or_else(|| gettext("Unknown sender"));
    let message = MessageItem::from_tdlib(raw_message, resolved_name.as_deref(), &fallback_name)?;
    let requested_user = message.sender_user_id.filter(|user_id| {
        !session.user_names.contains_key(user_id) && session.requested_user_ids.insert(*user_id)
    });
    Some((message, requested_user))
}

fn request_sender_users(state: &Rc<ApplicationState>, account_id: &str, user_ids: Vec<i64>) {
    let client = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.client.clone());
    let Some(client) = client else {
        return;
    };
    for user_id in user_ids {
        if let Err(error) = client.send(json!({
            "@type": "getUser",
            "@extra": format!("adwagram-sender-user:{user_id}"),
            "user_id": user_id
        })) {
            eprintln!("Impossibile caricare il nome di un mittente: {error}");
        }
    }
}

fn mark_messages_viewed(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
    message_ids: Vec<i64>,
) {
    if message_ids.is_empty() {
        return;
    }
    let client = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.client.clone());
    if let Some(client) = client {
        if let Err(error) = client.send(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            "source": null,
            "force_read": true
        })) {
            eprintln!("Impossibile segnare i messaggi come letti: {error}");
        }
    }
}

fn main_order_value(update: &Value) -> Option<&Value> {
    match update.get("@type").and_then(Value::as_str) {
        Some("updateNewChat") | Some("chat") => update
            .get("chat")
            .unwrap_or(update)
            .get("positions")?
            .as_array()?
            .iter()
            .find(|position| {
                position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
            })?
            .get("order"),
        Some("updateChatPosition") => {
            let position = update.get("position")?;
            (position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain"))
                .then(|| position.get("order"))
                .flatten()
        }
        Some("updateChatLastMessage") => update
            .get("positions")?
            .as_array()?
            .iter()
            .find(|position| {
                position.pointer("/list/@type").and_then(Value::as_str) == Some("chatListMain")
            })?
            .get("order"),
        _ => None,
    }
}

fn telegram_error_message(code: Option<i64>, message: &str) -> String {
    if code == Some(406) && message == "UPDATE_APP_TO_LOGIN" {
        return gettext(
            "Telegram rejected this login attempt with UPDATE_APP_TO_LOGIN (406). It requires a client update before login can continue.",
        );
    }

    match code {
        Some(code) => {
            let code = code.to_string();
            gettext_format(
                "Telegram error {code}: {message}",
                &[("code", &code), ("message", message)],
            )
        }
        None => gettext_format("Telegram error: {message}", &[("message", message)]),
    }
}

fn account_user(update: &Value) -> Option<&Value> {
    (update.get("@type").and_then(Value::as_str) == Some("user")).then_some(update)
}

fn account_username(user: &Value) -> Option<String> {
    user.pointer("/usernames/active_usernames")
        .and_then(Value::as_array)
        .and_then(|usernames| usernames.first())
        .and_then(Value::as_str)
        .filter(|username| !username.trim().is_empty())
        .or_else(|| {
            user.pointer("/usernames/editable_username")
                .and_then(Value::as_str)
                .filter(|username| !username.trim().is_empty())
        })
        .or_else(|| {
            user.get("username")
                .and_then(Value::as_str)
                .filter(|username| !username.trim().is_empty())
        })
        .map(str::to_owned)
}

fn add_account(state: &Rc<ApplicationState>) {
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
}

fn activate_account(state: &Rc<ApplicationState>, account_id: &str) {
    start_account(state, account_id.to_owned(), false);
    let is_ready = state
        .sessions
        .borrow()
        .get(account_id)
        .is_some_and(|session| session.ready);
    if !is_ready {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.wizard_requested = true;
            *state.wizard_account_id.borrow_mut() = Some(account_id.to_owned());
        }
    }
    show_account(state, account_id);
}

fn disconnect_account(state: &Rc<ApplicationState>, account_id: &str) {
    if let Some(session) = state.sessions.borrow_mut().remove(account_id) {
        if let Some(client) = session.client {
            if let Err(error) = client.send(json!({"@type": "logOut"})) {
                eprintln!("Impossibile disconnettere l'account Telegram: {error}");
            }
        }
    }

    let (next_account_id, show_wizard) = {
        let mut manager = state.manager.borrow_mut();
        if manager.profiles().is_empty() {
            match manager.create_account() {
                Ok(profile) => (Some(profile.id), true),
                Err(error) => {
                    eprintln!("Impossibile creare un nuovo account: {error}");
                    (None, false)
                }
            }
        } else {
            (manager.active_id().map(str::to_owned), false)
        }
    };
    if let Some(next_account_id) = next_account_id {
        start_account(state, next_account_id.clone(), show_wizard);
        show_account(state, &next_account_id);
    }
}

fn cancel_login_wizard(state: &Rc<ApplicationState>, account_id: &str) {
    if state.wizard_account_id.borrow().as_deref() != Some(account_id) {
        return;
    }
    *state.wizard_account_id.borrow_mut() = None;
    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        session.wizard_requested = false;
    }
    let active_account_id = state.active_account_id.borrow().clone();
    show_account(state, &active_account_id);
}

fn show_account(state: &Rc<ApplicationState>, account_id: &str) {
    let account_changed = state.active_account_id.borrow().as_str() != account_id;
    if account_changed {
        state.main_view.clear_selection();
        *state.active_account_id.borrow_mut() = account_id.to_owned();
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
}

fn show_startup_error(app: &Application, message: &str) {
    let status = StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title(gettext("Could not start AdwaGram"))
        .description(message)
        .build();
    let window = ApplicationWindow::builder()
        .application(app)
        .title("AdwaGram")
        .default_width(640)
        .default_height(420)
        .content(&status)
        .build();
    window.present();
}

use libadwaita::glib;

#[cfg(test)]
mod tests {
    use super::{account_username, telegram_error_message};
    use serde_json::json;

    #[test]
    fn reads_current_and_legacy_telegram_usernames() {
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": ["active_name"],
                    "editable_username": "editable_name"
                }
            }))
            .as_deref(),
            Some("active_name")
        );
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": [],
                    "editable_username": "editable_name"
                }
            }))
            .as_deref(),
            Some("editable_name")
        );
        assert_eq!(
            account_username(&json!({
                "usernames": {
                    "active_usernames": [],
                    "editable_username": ""
                },
                "username": "legacy_name"
            }))
            .as_deref(),
            Some("legacy_name")
        );
    }

    #[test]
    fn explains_telegram_rejected_the_login_attempt() {
        assert_eq!(
            telegram_error_message(Some(406), "UPDATE_APP_TO_LOGIN"),
            "Telegram rejected this login attempt with UPDATE_APP_TO_LOGIN (406). It requires a client update before login can continue."
        );
    }

    #[test]
    fn keeps_other_telegram_errors_in_their_existing_format() {
        assert_eq!(
            telegram_error_message(Some(400), "PHONE_NUMBER_INVALID"),
            "Telegram error 400: PHONE_NUMBER_INVALID"
        );
    }
}
