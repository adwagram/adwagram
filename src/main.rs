pub mod i18n;
mod telegram;
mod ui;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::thread;

use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::glib;
use libadwaita::prelude::*;
use libadwaita::{AboutDialog, Application, ApplicationWindow, StatusPage};
use serde_json::{json, Value};

use i18n::{gettext, gettext_format};
use telegram::accounts::AccountManager;
use telegram::attachments::{photo_output_path, prepare_photo_as_jpeg};
use telegram::client::{Client, TdlibRuntime};
use telegram::messages::{MessageItem, MessageStatus, MessageStore};
use telegram::models::ChatStore;
use ui::chat_view::MessageAction;
use ui::login_wizard::LoginWizard;
use ui::window::{AttachmentKind, ComposerMode, ComposerSubmission, MainView};

const APP_ID: &str = "io.github.adwagram.AdwaGram";
const THUMBNAIL_DOWNLOAD_PRIORITY: i32 = 32;
const VIDEO_DOWNLOAD_PRIORITY: i32 = 16;

struct AccountSession {
    client: Option<Rc<Client>>,
    wizard: Rc<LoginWizard>,
    ready: bool,
    wizard_requested: bool,
    chat_store: ChatStore,
    open_chat_id: Option<i64>,
    message_store: MessageStore,
    pending_reply_sends: HashMap<String, ReplyPreview>,
    next_reply_send_id: u64,
    pending_photo_paths_by_extra: HashMap<String, PathBuf>,
    photo_paths_by_message_id: HashMap<i64, PathBuf>,
    next_attachment_send_id: u64,
    downloaded_photo_paths: HashMap<i64, String>,
    requested_photo_file_ids: HashSet<i64>,
    requested_reply_message_ids: HashSet<(i64, i64)>,
    user_names: HashMap<i64, String>,
    requested_user_ids: HashSet<i64>,
    requested_chat_ids: HashSet<i64>,
    search_query: String,
    search_generation: u64,
    local_search_ids: Vec<i64>,
    server_search_ids: Vec<i64>,
    local_search_sent: bool,
    server_search_sent: bool,
    history_generation: u64,
    history_request_id: Option<u64>,
    next_history_request_id: u64,
    history_request_is_older: bool,
    oldest_message_id: Option<i64>,
    has_more_history: bool,
    initial_history_retry_attempted: bool,
    connection_state: Option<String>,
    connection_was_waiting: bool,
    logout_requested: bool,
    logout_completion: Option<Rc<dyn Fn()>>,
}

#[derive(Clone)]
struct ReplyPreview {
    target_chat_id: i64,
    target_message_id: i64,
    sender_name: Option<String>,
    text: Option<String>,
}

struct ApplicationState {
    app: Application,
    manager: Rc<RefCell<AccountManager>>,
    runtime: Option<Rc<TdlibRuntime>>,
    sessions: RefCell<HashMap<String, AccountSession>>,
    window: ApplicationWindow,
    main_view: MainView,
    active_account_id: RefCell<String>,
    wizard_account_id: RefCell<Option<String>>,
    send_on_enter: Rc<Cell<bool>>,
    hide_notification_content: Rc<Cell<bool>>,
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
        let hide_notification_content = Rc::new(Cell::new(false));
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
            app: app.clone(),
            manager,
            runtime,
            sessions: RefCell::new(HashMap::new()),
            window,
            main_view,
            active_account_id: RefCell::new(active_account_id.clone()),
            wizard_account_id: RefCell::new(None),
            send_on_enter,
            hide_notification_content,
        });
        let weak_state = Rc::downgrade(&state);
        state.main_view.set_chat_selected_handler(move |selection| {
            if let Some(state) = weak_state.upgrade() {
                handle_chat_selection(&state, selection);
            }
        });
        let weak_state = Rc::downgrade(&state);
        state.main_view.set_send_message_handler(move |submission| {
            weak_state
                .upgrade()
                .is_some_and(|state| send_message(&state, &submission))
        });
        let weak_state = Rc::downgrade(&state);
        state
            .main_view
            .set_message_action_handler(move |action, message| {
                if let Some(state) = weak_state.upgrade() {
                    handle_message_action(&state, action, message);
                }
            });
        let weak_state = Rc::downgrade(&state);
        state
            .main_view
            .set_search_handler(move |query, local_count, submit| {
                if let Some(state) = weak_state.upgrade() {
                    handle_chat_search(&state, &query, local_count, submit);
                }
            });
        let weak_state = Rc::downgrade(&state);
        state.main_view.set_load_older_handler(move || {
            if let Some(state) = weak_state.upgrade() {
                request_older_history(&state);
            }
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
        let on_disconnect: ui::preferences::DisconnectHandler =
            Rc::new(move |account_id, on_complete| {
                if let Some(state) = weak_state.upgrade() {
                    return disconnect_account(&state, &account_id, on_complete);
                }
                false
            });
        let weak_state = Rc::downgrade(&state);
        let logout_pending: ui::preferences::LogoutPendingHandler = Rc::new(move |account_id| {
            weak_state
                .upgrade()
                .and_then(|state| {
                    state
                        .sessions
                        .borrow()
                        .get(account_id)
                        .map(|session| session.logout_requested)
                })
                .unwrap_or(false)
        });

        ui::preferences::present(
            &app,
            &state.window,
            state.manager.clone(),
            ui::preferences::AccountActions {
                activate: on_activate,
                add: on_add,
                disconnect: on_disconnect,
                logout_pending,
            },
            state.send_on_enter.clone(),
            state.hide_notification_content.clone(),
        );
    });
    app.add_action(&preferences);
    app.set_accels_for_action("app.preferences", &["<Control>comma"]);

    let open_chat_parameter_type = <(String, i64)>::static_variant_type();
    let open_chat = gio::SimpleAction::new("open-chat", Some(&open_chat_parameter_type));
    let state_for_open_chat = state_slot.clone();
    open_chat.connect_activate(move |_, parameter| {
        let Some((account_id, chat_id)) =
            parameter.and_then(|parameter| parameter.get::<(String, i64)>())
        else {
            eprintln!("app.open-chat received an invalid account_id/chat_id target");
            return;
        };
        let Some(state_slot) = state_for_open_chat.upgrade() else {
            return;
        };
        let Some(state) = state_slot.borrow().as_ref().cloned() else {
            return;
        };
        state.window.present();
        if state.active_account_id.borrow().as_str() != account_id {
            show_account(&state, &account_id);
        }
        state
            .app
            .withdraw_notification(&message_notification_id(&account_id, chat_id));
        if !state.main_view.select_chat(chat_id) {
            eprintln!("Could not open notification chat {chat_id} for account {account_id}");
        }
    });
    app.add_action(&open_chat);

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
    if update_type == Some("updateConnectionState") {
        process_connection_state(state, account_id, &update);
    }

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

    if update_type == Some("chats")
        && update
            .get("@extra")
            .and_then(Value::as_str)
            .is_some_and(|extra| extra.starts_with("adwagram-search-"))
    {
        process_search_chats_response(state, account_id, &update);
    }

    if update_type == Some("ok") {
        match update.get("@extra").and_then(Value::as_str) {
            Some("adwagram-load-chats") => {
                eprintln!("TDLib loadChats request accepted ({account_id})");
            }
            Some("adwagram-initial-chat-list") => {
                eprintln!("TDLib getChats request completed ({account_id})");
            }
            Some(extra) if extra.starts_with("adwagram-open-chat:") => {
                process_open_chat_response(state, account_id, extra);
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
            | Some("updateChatNotificationSettings")
            | Some("updateChatPhoto")
            | Some("updateChatReadInbox")
            | Some("updateChatReadOutbox")
            | Some("updateUser")
    );
    let initial_snapshot_order = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(|extra| extra.strip_prefix("adwagram-chat-snapshot:"))
        .and_then(|order| order.parse::<i64>().ok());
    let updated_chat_id = chat_id_from_update(&update);
    let (applied_update, visible_count, updated_chats, user_to_request) = {
        let mut sessions = state.sessions.borrow_mut();
        if let Some(session) = sessions.get_mut(account_id) {
            let applied_update = match initial_snapshot_order {
                Some(order) => session
                    .chat_store
                    .apply_initial_chat_snapshot(&update, order),
                None => session.chat_store.apply_update(&update),
            };
            if update_type == Some("chat") {
                if let Some(chat_id) = update.get("id").and_then(Value::as_i64) {
                    session.requested_chat_ids.remove(&chat_id);
                }
            }
            if update_type == Some("updateUser") {
                if let Some(user_id) = update.pointer("/user/id").and_then(Value::as_i64) {
                    session.requested_user_ids.remove(&user_id);
                }
            }
            let user_to_request = updated_chat_id.and_then(|chat_id| {
                let user_id = session.chat_store.private_user_id(chat_id)?;
                (!session.chat_store.has_user_profile(user_id)
                    && session.requested_user_ids.insert(user_id))
                .then_some(user_id)
            });
            let chats = session.chat_store.ordered_chats();
            let visible_count = chats.len();
            (
                applied_update,
                visible_count,
                applied_update.then_some(chats),
                user_to_request,
            )
        } else {
            (false, 0, None, None)
        }
    };
    if let Some(user_id) = user_to_request {
        request_user_profile(state, account_id, user_id);
    }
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
            refresh_search_results(state, account_id);
            eprintln!(
                "GTK sidebar updated ({account_id}): rendered {} chat rows",
                chats.len()
            );
        }
    }
    if update_type == Some("updateChatReadOutbox") {
        process_outbox_read_update(state, account_id, &update);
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
        let (wizard, client, was_ready, logout_requested) = {
            let sessions = state.sessions.borrow();
            let Some(session) = sessions.get(account_id) else {
                return;
            };
            (
                session.wizard.clone(),
                session.client.clone(),
                session.ready,
                session.logout_requested,
            )
        };
        let is_ready = wizard.handle_authorization_state(&update);
        match auth_state {
            "authorizationStateLoggingOut" if logout_requested => {
                show_account_notice(state, account_id, &gettext("Disconnecting from Telegram…"))
            }
            "authorizationStateClosing" if logout_requested => {
                show_account_notice(state, account_id, &gettext("Closing the Telegram session…"))
            }
            "authorizationStateClosed" if logout_requested => {
                complete_logout(state, account_id);
                return;
            }
            _ => {}
        }
        if is_ready && !was_ready {
            if let Some(client) = client {
                if let Err(error) = client.send(json!({
                    "@type": "getMe",
                    "@extra": "adwagram-me"
                })) {
                    eprintln!("Impossibile caricare il profilo Telegram: {error}");
                }
                request_account_chat_list(&client);
            }
            eprintln!("TDLib authorization ready ({account_id}); requesting initial chat list");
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
        let is_search_request =
            request.is_some_and(|request| request.starts_with("adwagram-search-"));
        let is_history_request =
            request.is_some_and(|request| request.starts_with("adwagram-history:"));
        let is_reply_request =
            request.is_some_and(|request| request.starts_with("adwagram-reply:"));
        let is_send_reply_request =
            request.is_some_and(|request| request.starts_with("adwagram-send-reply:"));
        let is_logout_request =
            request.is_some_and(|request| request.starts_with("adwagram-logout:"));
        if is_logout_request {
            cancel_logout(state, account_id);
        }
        let mut failed_photo_path = None;
        let mut failed_download_file_id = None;
        if let Some(request) = request {
            let mut sessions = state.sessions.borrow_mut();
            if let Some(session) = sessions.get_mut(account_id) {
                failed_photo_path = session.pending_photo_paths_by_extra.remove(request);
                let search_generation = request
                    .strip_prefix("adwagram-search-local:")
                    .or_else(|| request.strip_prefix("adwagram-search-server:"))
                    .and_then(|generation| generation.parse::<u64>().ok());
                if search_generation == Some(session.search_generation) {
                    if request.starts_with("adwagram-search-local:") {
                        session.local_search_sent = false;
                    } else {
                        session.server_search_sent = false;
                    }
                }
                if let Some(chat_id) = request
                    .strip_prefix("adwagram-search-chat:")
                    .and_then(|id| id.parse::<i64>().ok())
                {
                    session.requested_chat_ids.remove(&chat_id);
                }
                if let Some(file_id) = request
                    .strip_prefix("adwagram-photo-file:")
                    .and_then(|id| id.parse::<i64>().ok())
                {
                    session.requested_photo_file_ids.remove(&file_id);
                    failed_download_file_id = Some(file_id);
                }
                if let Some(target) = parse_reply_target_request(request) {
                    session.requested_reply_message_ids.remove(&target);
                }
                if is_send_reply_request {
                    session.pending_reply_sends.remove(request);
                }
            }
        }
        if let Some(file_id) = failed_download_file_id {
            if state.active_account_id.borrow().as_str() == account_id {
                state.main_view.mark_video_download_stopped(file_id);
            }
        }
        if let Some(path) = failed_photo_path {
            remove_photo_file(&path);
        }
        if code == Some(404) && request == Some("adwagram-load-chats") {
            eprintln!("TDLib loadChats reached the end of the list ({account_id}): {message}");
        } else if is_search_request {
            eprintln!("TDLib chat search failed ({account_id}, code={code:?}): {message}");
        } else if is_history_request {
            eprintln!("TDLib chat history failed ({account_id}, code={code:?}): {message}");
        } else if is_reply_request {
            eprintln!("TDLib reply target lookup failed ({account_id}, code={code:?}): {message}");
        } else {
            eprintln!("Errore TDLib ({account_id}, request={request:?}, code={code:?}): {message}");
        }
        let history_error_handled = if is_history_request {
            request
                .and_then(parse_history_request)
                .is_some_and(|request| process_history_error(state, account_id, request, code))
        } else {
            false
        };
        let suppress_history_error =
            is_history_request && (!history_error_handled || code == Some(404));
        let show_search_error = is_search_request
            && code != Some(404)
            && request.is_some_and(|request| is_current_search_request(state, account_id, request));
        let is_active_account = state.active_account_id.borrow().as_str() == account_id;
        let is_visible_wizard = state.wizard_account_id.borrow().as_deref() == Some(account_id);
        if !(code == Some(404) && request == Some("adwagram-load-chats"))
            && !suppress_history_error
            && !is_reply_request
            && (!is_search_request || show_search_error)
            && (is_active_account || is_visible_wizard)
        {
            let message = telegram_error_message(code, message);
            if !is_search_request && is_visible_wizard {
                if let Some(session) = state.sessions.borrow().get(account_id) {
                    session.wizard.show_error(&message);
                }
            } else {
                state.main_view.show_toast(&message);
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
    if let Some(chat_id) = selected_chat_id {
        state.app.withdraw_notification(&message_notification_id(
            state.active_account_id.borrow().as_str(),
            chat_id,
        ));
    }
    if selected_chat_id == previous_chat_id {
        return;
    }

    if let (Some(client), Some(chat_id)) = (client.as_ref(), previous_chat_id) {
        if let Err(error) = client.send(json!({"@type": "closeChat", "chat_id": chat_id})) {
            eprintln!("Impossibile chiudere la conversazione precedente: {error}");
        }
    }

    let history_generation = if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id)
    {
        session.open_chat_id = selected_chat_id;
        session.message_store.clear();
        session.history_generation = session.history_generation.wrapping_add(1);
        session.history_request_id = None;
        session.history_request_is_older = false;
        session.oldest_message_id = None;
        session.has_more_history = true;
        session.initial_history_retry_attempted = false;
        session.history_generation
    } else {
        return;
    };

    let Some((chat_id, _)) = selection else {
        return;
    };
    let Some(client) = client else {
        return;
    };

    if let Err(error) = client.send(json!({
        "@type": "openChat",
        "@extra": format!("adwagram-open-chat:{chat_id}:{history_generation}"),
        "chat_id": chat_id
    })) {
        eprintln!("Impossibile aprire la conversazione: {error}");
    }
}

fn process_open_chat_response(state: &Rc<ApplicationState>, account_id: &str, extra: &str) {
    let Some((chat_id, generation)) = extra.strip_prefix("adwagram-open-chat:").and_then(|value| {
        let mut parts = value.split(':');
        let chat_id = parts.next()?.parse::<i64>().ok()?;
        let generation = parts.next()?.parse::<u64>().ok()?;
        Some((chat_id, generation))
    }) else {
        eprintln!("TDLib openChat response had no valid correlation data ({account_id})");
        return;
    };
    let is_current_chat = state
        .sessions
        .borrow()
        .get(account_id)
        .is_some_and(|session| {
            session.open_chat_id == Some(chat_id) && session.history_generation == generation
        });
    if is_current_chat {
        eprintln!("TDLib openChat accepted ({account_id}); requesting initial history");
        request_chat_history(state, account_id, chat_id, false);
    }
}

fn is_current_search_request(
    state: &Rc<ApplicationState>,
    account_id: &str,
    request: &str,
) -> bool {
    let sessions = state.sessions.borrow();
    let Some(session) = sessions.get(account_id) else {
        return false;
    };
    if let Some(generation) = request
        .strip_prefix("adwagram-search-local:")
        .or_else(|| request.strip_prefix("adwagram-search-server:"))
        .and_then(|generation| generation.parse::<u64>().ok())
    {
        return generation == session.search_generation;
    }
    request
        .strip_prefix("adwagram-search-chat:")
        .and_then(|chat_id| chat_id.parse::<i64>().ok())
        .is_some_and(|chat_id| {
            session.local_search_ids.contains(&chat_id)
                || session.server_search_ids.contains(&chat_id)
        })
}

fn process_connection_state(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(connection_state) = update
        .pointer("/state/@type")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    let (previous_state, connection_restored) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let previous_state = session.connection_state.replace(connection_state.clone());
        if connection_state == "connectionStateWaitingForNetwork" {
            session.connection_was_waiting = true;
        }
        let connection_restored =
            connection_state == "connectionStateReady" && session.connection_was_waiting;
        if connection_restored {
            session.connection_was_waiting = false;
        }
        (
            (previous_state != Some(connection_state.clone())).then_some(previous_state),
            connection_restored,
        )
    };
    let Some(previous_state) = previous_state else {
        return;
    };
    eprintln!(
        "TDLib connection state ({account_id}): {} -> {connection_state}",
        previous_state.as_deref().unwrap_or("unknown")
    );
    if state.active_account_id.borrow().as_str() != account_id
        && state.wizard_account_id.borrow().as_deref() != Some(account_id)
    {
        return;
    }
    match connection_state.as_str() {
        "connectionStateWaitingForNetwork" => show_account_notice(
            state,
            account_id,
            &gettext("Waiting for a network connection"),
        ),
        "connectionStateReady" if connection_restored => {
            show_account_notice(
                state,
                account_id,
                &gettext("Connection to Telegram restored"),
            );
        }
        _ => {}
    }
}

fn show_account_notice(state: &Rc<ApplicationState>, account_id: &str, message: &str) {
    if state.wizard_account_id.borrow().as_deref() == Some(account_id) {
        if let Some(session) = state.sessions.borrow().get(account_id) {
            session.wizard.show_error(message);
        }
    } else {
        state.main_view.show_toast(message);
    }
}

fn cancel_logout(state: &Rc<ApplicationState>, account_id: &str) {
    let completion = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.logout_requested = false;
        session.logout_completion.take()
    };
    if let Some(completion) = completion {
        completion();
    }
}

fn request_account_chat_list(client: &Client) {
    eprintln!("TDLib requesting chatListMain snapshot");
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

fn request_older_history(state: &Rc<ApplicationState>) {
    let account_id = state.active_account_id.borrow().clone();
    let chat_id = state
        .sessions
        .borrow()
        .get(&account_id)
        .and_then(|session| session.open_chat_id);
    if let Some(chat_id) = chat_id {
        request_chat_history(state, &account_id, chat_id, true);
    }
}

fn request_chat_history(
    state: &Rc<ApplicationState>,
    account_id: &str,
    chat_id: i64,
    older_page: bool,
) {
    let request = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id)
            || session.history_request_id.is_some()
            || (older_page && !session.has_more_history)
        {
            return;
        }
        let from_message_id = if older_page {
            let Some(message_id) = session.oldest_message_id else {
                return;
            };
            message_id
        } else {
            0
        };
        session.next_history_request_id = session.next_history_request_id.wrapping_add(1);
        let request_id = session.next_history_request_id;
        session.history_request_id = Some(request_id);
        session.history_request_is_older = older_page;
        Some((
            session.client.clone(),
            session.history_generation,
            request_id,
            from_message_id,
            if older_page { 40 } else { 50 },
        ))
    };
    let Some((Some(client), generation, request_id, from_message_id, limit)) = request else {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            session.history_request_id = None;
        }
        return;
    };
    let extra = format!("adwagram-history:{chat_id}:{generation}:{request_id}");
    eprintln!(
        "TDLib history request ({account_id}): request={request_id}, older_page={older_page}, limit={limit}, from_message_id={from_message_id}"
    );
    if let Err(error) = client.send(json!({
        "@type": "getChatHistory",
        "@extra": extra,
        "chat_id": chat_id,
        "from_message_id": from_message_id,
        "offset": 0,
        "limit": limit,
        "only_local": false
    })) {
        if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
            if session.history_request_id == Some(request_id) {
                session.history_request_id = None;
            }
        }
        eprintln!("Impossibile caricare la cronologia della chat: {error}");
    }
}

fn handle_chat_search(
    state: &Rc<ApplicationState>,
    query: &str,
    local_result_count: usize,
    submit_server_search: bool,
) {
    let account_id = state.active_account_id.borrow().clone();
    let query = query.trim().to_owned();
    let (generation, query_is_empty, is_ready, query_changed) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(&account_id) else {
            return;
        };
        let query_changed = session.search_query != query;
        if query_changed {
            session.search_generation = session.search_generation.wrapping_add(1);
            session.search_query.clone_from(&query);
            session.local_search_ids.clear();
            session.server_search_ids.clear();
            session.local_search_sent = false;
            session.server_search_sent = false;
        }
        if query.is_empty() {
            session.local_search_ids.clear();
            session.server_search_ids.clear();
        }
        (
            session.search_generation,
            query.is_empty(),
            session.ready,
            query_changed,
        )
    };

    if query_changed {
        state.main_view.set_search_results(&[]);
    }
    if query_is_empty {
        return;
    }
    if query.chars().count() < 2 || !is_ready {
        return;
    }

    if submit_server_search {
        dispatch_chat_search(
            state,
            &account_id,
            &query,
            generation,
            local_result_count,
            true,
        );
    } else {
        let account_id_for_timeout = account_id.clone();
        let query_for_timeout = query.clone();
        let weak_state = Rc::downgrade(state);
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if let Some(state) = weak_state.upgrade() {
                dispatch_chat_search(
                    &state,
                    &account_id_for_timeout,
                    &query_for_timeout,
                    generation,
                    local_result_count,
                    false,
                );
            }
        });
    }
}

fn dispatch_chat_search(
    state: &Rc<ApplicationState>,
    account_id: &str,
    query: &str,
    generation: u64,
    local_result_count: usize,
    submit_server_search: bool,
) {
    let (client, send_local, send_server) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.search_generation != generation
            || session.search_query != query
            || !session.ready
        {
            return;
        }
        let send_local = !session.local_search_sent;
        session.local_search_sent |= send_local;
        let should_search_server = submit_server_search || local_result_count < 3;
        let send_server = should_search_server && !session.server_search_sent;
        session.server_search_sent |= send_server;
        (session.client.clone(), send_local, send_server)
    };
    let Some(client) = client else {
        return;
    };

    if send_local {
        if let Err(error) = client.send(json!({
            "@type": "searchChats",
            "@extra": format!("adwagram-search-local:{generation}"),
            "query": query,
            "limit": 20
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                if session.search_generation == generation {
                    session.local_search_sent = false;
                }
            }
            eprintln!("Impossibile cercare nelle chat locali: {error}");
        }
    }
    if send_server {
        if let Err(error) = client.send(json!({
            "@type": "searchChatsOnServer",
            "@extra": format!("adwagram-search-server:{generation}"),
            "query": query,
            "limit": 20
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                if session.search_generation == generation {
                    session.server_search_sent = false;
                }
            }
            eprintln!("Impossibile cercare le chat sul server: {error}");
        }
    }
}

fn process_search_chats_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(extra) = update.get("@extra").and_then(Value::as_str) else {
        return;
    };
    let (is_server, generation) =
        if let Some(generation) = extra.strip_prefix("adwagram-search-local:") {
            (false, generation)
        } else if let Some(generation) = extra.strip_prefix("adwagram-search-server:") {
            (true, generation)
        } else {
            return;
        };
    let Some(generation) = generation.parse::<u64>().ok() else {
        return;
    };
    let Some(chat_ids) = update.get("chat_ids").and_then(Value::as_array) else {
        return;
    };
    let chat_ids: Vec<_> = chat_ids.iter().filter_map(Value::as_i64).collect();
    let (client, missing_chat_ids) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.search_generation != generation || session.search_query.is_empty() {
            return;
        }
        let results = if is_server {
            &mut session.server_search_ids
        } else {
            &mut session.local_search_ids
        };
        *results = chat_ids.clone();
        let missing_chat_ids = chat_ids
            .iter()
            .copied()
            .filter(|chat_id| {
                !session.chat_store.is_loaded(*chat_id)
                    && session.requested_chat_ids.insert(*chat_id)
            })
            .collect::<Vec<_>>();
        (session.client.clone(), missing_chat_ids)
    };
    if let Some(client) = client {
        for chat_id in missing_chat_ids {
            if let Err(error) = client.send(json!({
                "@type": "getChat",
                "@extra": format!("adwagram-search-chat:{chat_id}"),
                "chat_id": chat_id
            })) {
                eprintln!("Impossibile caricare una chat trovata: {error}");
            }
        }
    }
    refresh_search_results(state, account_id);
}

fn refresh_search_results(state: &Rc<ApplicationState>, account_id: &str) {
    if state.active_account_id.borrow().as_str() != account_id {
        return;
    }
    let results = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };
        let mut result_ids = session.local_search_ids.clone();
        for chat_id in &session.server_search_ids {
            if !result_ids.contains(chat_id) {
                result_ids.push(*chat_id);
            }
        }
        result_ids
            .iter()
            .filter_map(|chat_id| session.chat_store.get(*chat_id).cloned())
            .collect::<Vec<_>>()
    };
    state.main_view.set_search_results(&results);
}

fn request_user_profile(state: &Rc<ApplicationState>, account_id: &str, user_id: i64) {
    let client = state
        .sessions
        .borrow()
        .get(account_id)
        .and_then(|session| session.client.clone());
    if let Some(client) = client {
        if let Err(error) = client.send(json!({
            "@type": "getUser",
            "@extra": format!("adwagram-chat-user:{user_id}"),
            "user_id": user_id
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session.requested_user_ids.remove(&user_id);
            }
            eprintln!("Impossibile caricare il profilo di una chat: {error}");
        }
    }
}

fn request_missing_reply_messages(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let (client, targets) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(client) = session.client.clone() else {
            return;
        };
        let targets = messages
            .iter()
            .filter(|message| message.reply_to_text.is_none())
            .filter_map(|message| {
                let message_id = message.reply_to_message_id?;
                let chat_id = message.reply_to_chat_id.unwrap_or(message.chat_id);
                session
                    .requested_reply_message_ids
                    .insert((chat_id, message_id))
                    .then_some((chat_id, message_id))
            })
            .collect::<Vec<_>>();
        (client, targets)
    };

    for (chat_id, message_id) in targets {
        let extra = format!("adwagram-reply:{chat_id}:{message_id}");
        if let Err(error) = client.send(json!({
            "@type": "getMessage",
            "@extra": extra,
            "chat_id": chat_id,
            "message_id": message_id
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session
                    .requested_reply_message_ids
                    .remove(&(chat_id, message_id));
            }
            eprintln!("Could not request a replied-to message ({account_id}): {error}");
        }
    }
}

fn parse_reply_target_request(extra: &str) -> Option<(i64, i64)> {
    let mut parts = extra.strip_prefix("adwagram-reply:")?.split(':');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn process_reply_message_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(target) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(parse_reply_target_request)
    else {
        return;
    };
    let Some(raw_message_id) = update.get("id").and_then(Value::as_i64) else {
        return;
    };
    let Some(raw_chat_id) = update.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    if target != (raw_chat_id, raw_message_id) {
        eprintln!("TDLib reply target response did not match its request ({account_id})");
        return;
    }

    let (updated_messages, requested_users) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.requested_reply_message_ids.remove(&target);
        let Some((target_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        let updated_messages = session.message_store.update_reply_references(
            target.0,
            target.1,
            &target_message.sender_name,
            &target_message.text,
        );
        (updated_messages, requested_users)
    };
    request_sender_users(state, account_id, requested_users);
    if state.active_account_id.borrow().as_str() == account_id {
        for message in &updated_messages {
            state.main_view.update_message(message);
        }
    }
    eprintln!(
        "TDLib reply target resolved ({account_id}): updated {} message references",
        updated_messages.len()
    );
}

fn process_reply_send_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(extra) = update.get("@extra").and_then(Value::as_str) else {
        return;
    };
    let (Some(chat_id), Some(message_id)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let (messages, requested_users, is_open_chat) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(preview) = session.pending_reply_sends.remove(extra) else {
            return;
        };
        if let Some(path) = session.pending_photo_paths_by_extra.remove(extra) {
            session.photo_paths_by_message_id.insert(message_id, path);
        }
        let Some((mut sent_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        sent_message.reply_to_message_id = Some(preview.target_message_id);
        sent_message.reply_to_chat_id = Some(preview.target_chat_id);
        sent_message.reply_to_sender = preview.sender_name.or(sent_message.reply_to_sender);
        sent_message.reply_to_text = preview.text.or(sent_message.reply_to_text);
        session
            .requested_reply_message_ids
            .remove(&(preview.target_chat_id, preview.target_message_id));
        session.message_store.upsert(sent_message);
        (
            session.message_store.ordered(),
            requested_users,
            session.open_chat_id == Some(chat_id),
        )
    };
    request_sender_users(state, account_id, requested_users);
    request_missing_reply_messages(state, account_id, &messages);
    if is_open_chat && state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
    eprintln!(
        "TDLib sent reply response applied ({account_id}): chat={chat_id}, message={message_id}"
    );
}

fn process_photo_send_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(extra) = update.get("@extra").and_then(Value::as_str) else {
        return;
    };
    let (Some(chat_id), Some(message_id)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("id").and_then(Value::as_i64),
    ) else {
        return;
    };
    let (messages, requested_users, is_open_chat) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(path) = session.pending_photo_paths_by_extra.remove(extra) else {
            return;
        };
        session.photo_paths_by_message_id.insert(message_id, path);
        let Some((sent_message, requested_users)) = prepare_message(session, update) else {
            return;
        };
        session.message_store.upsert(sent_message);
        (
            session.message_store.ordered(),
            requested_users,
            session.open_chat_id == Some(chat_id),
        )
    };
    request_sender_users(state, account_id, requested_users);
    request_missing_reply_messages(state, account_id, &messages);
    if is_open_chat && state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}

fn chat_id_from_update(update: &Value) -> Option<i64> {
    match update.get("@type").and_then(Value::as_str) {
        Some("chat") => update.get("id").and_then(Value::as_i64),
        Some("updateNewChat") => update.pointer("/chat/id").and_then(Value::as_i64),
        Some(
            "updateChatPosition"
            | "updateChatLastMessage"
            | "updateChatTitle"
            | "updateChatNotificationSettings"
            | "updateChatPhoto"
            | "updateChatReadInbox"
            | "updateChatReadOutbox",
        ) => update.get("chat_id").and_then(Value::as_i64),
        _ => None,
    }
}

fn send_message(state: &Rc<ApplicationState>, submission: &ComposerSubmission) -> bool {
    if submission.attachment.is_some() && matches!(submission.mode, ComposerMode::Edit(_)) {
        eprintln!("Attachments cannot be sent while editing a message");
        return false;
    }
    let account_id = state.active_account_id.borrow().clone();
    let photo_destination = if submission
        .attachment
        .as_ref()
        .is_some_and(|attachment| attachment.kind == AttachmentKind::Photo)
    {
        match photo_output_path(&account_id) {
            Ok(path) => Some(path),
            Err(error) => {
                state.main_view.show_toast(&gettext_format(
                    "Could not prepare or queue photo: {error}",
                    &[("error", &error)],
                ));
                return false;
            }
        }
    } else {
        None
    };
    let (client, mut request, pending_reply_extra, photo_extra) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(&account_id) else {
            return false;
        };
        let (Some(client), Some(chat_id)) = (session.client.clone(), session.open_chat_id) else {
            return false;
        };
        let mut request = build_message_request(chat_id, submission);
        let pending_reply_extra = if let ComposerMode::Reply(target_message_id) = submission.mode {
            session.next_reply_send_id = session.next_reply_send_id.wrapping_add(1);
            let extra = format!("adwagram-send-reply:{}", session.next_reply_send_id);
            let preview = session
                .message_store
                .get(chat_id, target_message_id)
                .map(|target| {
                    let text = target
                        .caption
                        .as_deref()
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(&target.text);
                    ReplyPreview {
                        target_chat_id: chat_id,
                        target_message_id,
                        sender_name: (!target.sender_name.is_empty())
                            .then(|| target.sender_name.clone()),
                        text: (!text.trim().is_empty()).then(|| text.to_owned()),
                    }
                })
                .unwrap_or(ReplyPreview {
                    target_chat_id: chat_id,
                    target_message_id,
                    sender_name: None,
                    text: None,
                });
            session.pending_reply_sends.insert(extra.clone(), preview);
            request["@extra"] = json!(extra);
            Some(extra)
        } else {
            None
        };
        let photo_extra = if let Some(path) = photo_destination.as_ref() {
            let extra = if let Some(extra) = pending_reply_extra.as_ref() {
                extra.clone()
            } else {
                session.next_attachment_send_id = session.next_attachment_send_id.wrapping_add(1);
                format!("adwagram-send-photo:{}", session.next_attachment_send_id)
            };
            request["@extra"] = json!(extra);
            session
                .pending_photo_paths_by_extra
                .insert(extra.clone(), path.clone());
            Some(extra)
        } else {
            None
        };
        (client, request, pending_reply_extra, photo_extra)
    };

    if let Some(destination) = photo_destination {
        let Some(attachment) = submission.attachment.as_ref() else {
            remove_pending_photo_send(
                state,
                &account_id,
                pending_reply_extra.as_deref(),
                &destination,
            );
            return false;
        };
        let source = attachment.path.clone();
        let Some(extra) = photo_extra else {
            remove_pending_photo_send(
                state,
                &account_id,
                pending_reply_extra.as_deref(),
                &destination,
            );
            return false;
        };
        let weak_state = Rc::downgrade(state);
        let completion_extra = extra.clone();
        let completion_account_id = account_id.clone();
        let completion_destination = destination.clone();
        let (completion_sender, completion_receiver) = async_channel::bounded(1);
        glib::MainContext::default().spawn_local(async move {
            let result = completion_receiver.recv().await;
            let error = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => error,
                Err(error) => format!("Photo preparation task stopped unexpectedly: {error}"),
            };
            if let Some(state) = weak_state.upgrade() {
                remove_pending_photo_send(
                    &state,
                    &completion_account_id,
                    Some(&completion_extra),
                    &completion_destination,
                );
                state.main_view.show_toast(&gettext_format(
                    "Could not prepare or queue photo: {error}",
                    &[("error", &error)],
                ));
            } else {
                remove_photo_file(&completion_destination);
            }
        });

        let worker_client = client.as_ref().clone();
        let worker_sender = completion_sender.clone();
        let spawn_result = thread::Builder::new()
            .name("adwagram-photo-prepare".to_owned())
            .spawn(move || {
                let result = prepare_photo_as_jpeg(std::path::Path::new(&source), &destination)
                    .and_then(|()| {
                        set_photo_request_path(&mut request, &destination)?;
                        worker_client.send(request)
                    });
                let _ = worker_sender.send_blocking(result);
            });
        if let Err(error) = spawn_result {
            let _ = completion_sender
                .try_send(Err(format!("Could not start image preparation: {error}")));
        }
        return true;
    }

    match client.send(request) {
        Ok(()) => true,
        Err(error) => {
            if let Some(extra) = pending_reply_extra {
                if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                    session.pending_reply_sends.remove(&extra);
                }
            }
            eprintln!("Impossibile inviare il messaggio: {error}");
            false
        }
    }
}

fn remove_pending_photo_send(
    state: &Rc<ApplicationState>,
    account_id: &str,
    extra: Option<&str>,
    destination: &std::path::Path,
) {
    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        if let Some(extra) = extra {
            session.pending_photo_paths_by_extra.remove(extra);
            session.pending_reply_sends.remove(extra);
        }
    }
    remove_photo_file(destination);
}

fn remove_photo_file(path: &std::path::Path) {
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "Could not remove temporary photo {}: {error}",
                path.display()
            );
        }
    }
}

fn set_photo_request_path(request: &mut Value, path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or_else(|| "Photo cache path is not valid UTF-8".to_owned())?;
    let photo_path = request
        .pointer_mut("/input_message_content/photo/path")
        .ok_or_else(|| "Photo request did not contain a local file path".to_owned())?;
    *photo_path = json!(path);
    Ok(())
}

fn build_message_request(chat_id: i64, submission: &ComposerSubmission) -> Value {
    match submission.mode {
        ComposerMode::Edit(message_id) => json!({
            "@type": "editMessageText",
            "chat_id": chat_id,
            "message_id": message_id,
            "input_message_content": {
                "@type": "inputMessageText",
                "text": {
                    "@type": "formattedText",
                    "text": submission.text.clone()
                }
            }
        }),
        mode => {
            let input_message_content = match submission.attachment.as_ref() {
                Some(attachment) => {
                    let input_file = json!({
                        "@type": "inputFileLocal",
                        "path": attachment.path
                    });
                    let caption = json!({
                        "@type": "formattedText",
                        "text": attachment.caption
                    });
                    match attachment.kind {
                        AttachmentKind::Photo => json!({
                            "@type": "inputMessagePhoto",
                            "photo": input_file,
                            "caption": caption
                        }),
                        AttachmentKind::Video => json!({
                            "@type": "inputMessageVideo",
                            "video": input_file,
                            "caption": caption,
                            "supports_streaming": true
                        }),
                        AttachmentKind::Document => json!({
                            "@type": "inputMessageDocument",
                            "document": input_file,
                            "caption": caption
                        }),
                    }
                }
                None => json!({
                    "@type": "inputMessageText",
                    "text": {
                        "@type": "formattedText",
                        "text": submission.text.clone()
                    }
                }),
            };
            let mut request = json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
                "input_message_content": input_message_content
            });
            if let ComposerMode::Reply(message_id) = mode {
                request["reply_to"] = json!({
                    "@type": "inputMessageReplyToMessage",
                    "message_id": message_id
                });
            }
            request
        }
    }
}

fn handle_message_action(
    state: &Rc<ApplicationState>,
    action: MessageAction,
    message: MessageItem,
) {
    let account_id = state.active_account_id.borrow().clone();
    let client = state
        .sessions
        .borrow()
        .get(&account_id)
        .and_then(|session| session.client.clone());
    let Some(client) = client else {
        return;
    };

    match action {
        MessageAction::Reply => state.main_view.begin_reply(&message),
        MessageAction::Edit => {
            if message.is_outgoing && message.is_text {
                state.main_view.begin_edit(&message);
            }
        }
        MessageAction::DeleteFor(revoke) => {
            if let Err(error) = client.send(json!({
                "@type": "deleteMessages",
                "chat_id": message.chat_id,
                "message_ids": [message.id],
                "revoke": revoke
            })) {
                eprintln!("Impossibile eliminare il messaggio: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not delete the message."));
            }
        }
        MessageAction::ForwardTo(destination_chat_id) => {
            if let Err(error) = client.send(json!({
                "@type": "forwardMessages",
                "chat_id": destination_chat_id,
                "from_chat_id": message.chat_id,
                "message_ids": [message.id],
                "options": {
                    "@type": "messageSendOptions",
                    "disable_notification": false,
                    "from_background": false
                },
                "send_copy": false,
                "remove_caption": false
            })) {
                eprintln!("Impossibile inoltrare il messaggio: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not forward the message."));
            } else {
                state.main_view.show_toast(&gettext("Message forwarded."));
            }
        }
        MessageAction::DownloadVideo => {
            let Some(video) = message.video.as_ref() else {
                return;
            };
            if video.file_id <= 0 || video.is_downloading_completed {
                return;
            }
            let should_send = state
                .sessions
                .borrow_mut()
                .get_mut(&account_id)
                .is_some_and(|session| session.requested_photo_file_ids.insert(video.file_id));
            if !should_send {
                return;
            }
            if let Err(error) = client.send(json!({
                "@type": "downloadFile",
                "@extra": format!("adwagram-photo-file:{}", video.file_id),
                "file_id": video.file_id,
                "priority": THUMBNAIL_DOWNLOAD_PRIORITY,
                "offset": 0,
                "limit": 0,
                "synchronous": false
            })) {
                if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                    session.requested_photo_file_ids.remove(&video.file_id);
                }
                if state.active_account_id.borrow().as_str() == account_id {
                    state.main_view.mark_video_download_stopped(video.file_id);
                }
                eprintln!("Could not start video download: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not start video download."));
            }
        }
        MessageAction::CancelVideoDownload => {
            let Some(video) = message.video.as_ref() else {
                return;
            };
            if video.file_id <= 0 || video.is_downloading_completed {
                return;
            }
            if let Some(session) = state.sessions.borrow_mut().get_mut(&account_id) {
                session.requested_photo_file_ids.remove(&video.file_id);
            }
            if state.active_account_id.borrow().as_str() == account_id {
                state.main_view.mark_video_download_stopped(video.file_id);
            }
            if let Err(error) = client.send(json!({
                "@type": "cancelDownloadFile",
                "@extra": format!("adwagram-cancel-video:{}", video.file_id),
                "file_id": video.file_id,
                "only_if_pending": false
            })) {
                eprintln!("Could not cancel video download: {error}");
                state
                    .main_view
                    .show_toast(&gettext("Could not cancel video download."));
            }
        }
        MessageAction::Delete => {}
        MessageAction::Forward => {}
    }
}

fn process_message_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    match update.get("@type").and_then(Value::as_str) {
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-reply:")) =>
        {
            process_reply_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-send-photo:")) =>
        {
            process_photo_send_response(state, account_id, update);
        }
        Some("message")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-reply:")) =>
        {
            process_reply_message_response(state, account_id, update);
        }
        Some("user") => process_user_response(state, account_id, update),
        Some("updateUser") => {
            if let Some(user) = update.get("user") {
                process_user_response(state, account_id, user);
            }
        }
        Some("messages") => process_history_response(state, account_id, update),
        Some("updateNewMessage") => process_new_message(state, account_id, update),
        Some("updateMessageSendSucceeded") => {
            process_message_send_succeeded(state, account_id, update)
        }
        Some("updateMessageSendFailed") => process_message_send_failed(state, account_id, update),
        Some("updateDeleteMessages") => process_deleted_messages(state, account_id, update),
        Some("updateMessageContent") => process_message_content_update(state, account_id, update),
        Some("updateFile") => {
            if let Some(file) = update.get("file") {
                process_photo_file(state, account_id, file);
                process_video_file(state, account_id, file);
            }
        }
        Some("file")
            if update
                .get("@extra")
                .and_then(Value::as_str)
                .is_some_and(|extra| extra.starts_with("adwagram-photo-file:")) =>
        {
            process_photo_file(state, account_id, update);
            process_video_file(state, account_id, update);
        }
        _ => {}
    }
}

fn process_user_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(user_id) = update.get("id").and_then(Value::as_i64) else {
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
    let name = if name.is_empty() {
        update
            .pointer("/usernames/active_usernames/0")
            .and_then(Value::as_str)
            .or_else(|| {
                update
                    .pointer("/usernames/editable_username")
                    .and_then(Value::as_str)
            })
            .or_else(|| update.get("username").and_then(Value::as_str))
            .filter(|username| !username.trim().is_empty())
            .map(|username| format!("@{}", username.trim().trim_start_matches('@')))
    } else {
        Some(name)
    };
    let (chat_id, messages, updated_chat_list) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session.chat_store.apply_user(update);
        session.requested_user_ids.remove(&user_id);
        if let Some(name) = name.as_ref() {
            session.user_names.insert(user_id, name.clone());
            session.message_store.update_sender_name(user_id, name);
        }
        let changed_service_messages = session
            .message_store
            .refresh_service_messages_for_user(user_id, &session.user_names);
        for message in changed_service_messages {
            session.chat_store.update_last_message_preview_if_id(
                message.chat_id,
                message.id,
                &message.text,
            );
        }
        (
            session.open_chat_id,
            session.message_store.ordered(),
            session.chat_store.ordered_chats(),
        )
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_chats(&updated_chat_list);
        refresh_search_results(state, account_id);
    }
    if let Some(chat_id) = chat_id {
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_messages(chat_id, &messages);
            request_photo_downloads(state, account_id, &messages);
            request_video_downloads(state, account_id, &messages);
        }
    }
}

fn process_message_content_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let (Some(chat_id), Some(message_id), Some(content)) = (
        update.get("chat_id").and_then(Value::as_i64),
        update.get("message_id").and_then(Value::as_i64),
        update.get("new_content"),
    ) else {
        return;
    };
    let (message, is_open_chat, updated_chats, requested_users) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let mut message = session.message_store.update_content_with_user_names(
            chat_id,
            message_id,
            content,
            &session.user_names,
        );
        if let Some(file_id) = message
            .as_ref()
            .and_then(|message| message.photo.as_ref())
            .map(|photo| photo.file_id)
        {
            if let Some(path) = session.downloaded_photo_paths.get(&file_id) {
                message = session
                    .message_store
                    .update_photo_file(file_id, path)
                    .into_iter()
                    .find(|message| message.chat_id == chat_id && message.id == message_id);
            }
        }
        if let Some(thumb_id) = message
            .as_ref()
            .and_then(|message| message.video.as_ref())
            .and_then(|video| video.thumbnail_file_id)
        {
            if let Some(path) = session.downloaded_photo_paths.get(&thumb_id) {
                message = session
                    .message_store
                    .update_video_file(thumb_id, path, true)
                    .into_iter()
                    .find(|message| message.chat_id == chat_id && message.id == message_id);
            }
        }
        let preview_updated = session
            .chat_store
            .update_last_message_content(chat_id, message_id, content);
        let requested_users = message
            .as_ref()
            .into_iter()
            .flat_map(|message| message.service_user_ids.iter().copied())
            .filter(|user_id| {
                !session.user_names.contains_key(user_id)
                    && session.requested_user_ids.insert(*user_id)
            })
            .collect();
        (
            message,
            session.open_chat_id == Some(chat_id),
            preview_updated.then(|| session.chat_store.ordered_chats()),
            requested_users,
        )
    };
    request_sender_users(state, account_id, requested_users);

    if state.active_account_id.borrow().as_str() != account_id {
        return;
    }
    if is_open_chat {
        if let Some(message) = message.as_ref() {
            state.main_view.update_message(message);
            request_photo_downloads(state, account_id, std::slice::from_ref(message));
            request_video_downloads(state, account_id, std::slice::from_ref(message));
        }
    }
    if let Some(chats) = updated_chats {
        state.main_view.set_chats(&chats);
        refresh_search_results(state, account_id);
    }
}

fn process_outbox_read_update(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(chat_id) = update.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let changed_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let last_read_message_id = session
            .chat_store
            .last_read_outbox_message_id(chat_id)
            .unwrap_or_default();
        session
            .message_store
            .mark_read_through(chat_id, last_read_message_id)
    };
    if state.active_account_id.borrow().as_str() == account_id {
        for message in &changed_messages {
            state.main_view.update_message(message);
        }
    }
}

fn process_history_response(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some((chat_id, generation, request_id)) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(parse_history_request)
    else {
        eprintln!("TDLib chat history response missing correlation metadata ({account_id})");
        return;
    };
    let Some(raw_messages) = update.get("messages").and_then(Value::as_array) else {
        eprintln!("TDLib returned an invalid chat history payload ({account_id})");
        let request_cleared =
            process_history_error(state, account_id, (chat_id, generation, request_id), None);
        if request_cleared && state.active_account_id.borrow().as_str() == account_id {
            state
                .main_view
                .show_toast(&gettext("Could not load chat history"));
        }
        return;
    };
    let (message_ids, requested_users, messages, prepend, retry_initial) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id)
            || session.history_generation != generation
            || session.history_request_id != Some(request_id)
        {
            eprintln!("TDLib history response ignored ({account_id}): stale request={request_id}");
            return;
        }
        let prepend = session.history_request_is_older;
        let requested_limit = if prepend { 40 } else { 50 };
        let retry_initial = should_retry_initial_history(
            prepend,
            raw_messages.len(),
            session.initial_history_retry_attempted,
        );
        if retry_initial {
            session.initial_history_retry_attempted = true;
        }
        session.history_request_id = None;
        let mut message_ids = Vec::new();
        let mut requested_users = Vec::new();
        for raw_message in raw_messages {
            let Some((message, message_requested_users)) = prepare_message(session, raw_message)
            else {
                continue;
            };
            message_ids.push(message.id);
            requested_users.extend(message_requested_users);
            session.message_store.upsert(message);
        }
        let ordered_messages = session.message_store.ordered();
        session.oldest_message_id = ordered_messages.first().map(|message| message.id);
        session.has_more_history = raw_messages.len() >= requested_limit;
        eprintln!(
            "TDLib history response applied ({account_id}): request={request_id}, received={}, loaded={}, older_page={prepend}, has_more={}",
            raw_messages.len(),
            ordered_messages.len(),
            session.has_more_history
        );
        (
            message_ids,
            requested_users,
            ordered_messages,
            prepend,
            retry_initial,
        )
    };
    request_sender_users(state, account_id, requested_users);
    request_missing_reply_messages(state, account_id, &messages);
    if state.active_account_id.borrow().as_str() == account_id {
        state
            .main_view
            .set_history_messages(chat_id, &messages, prepend);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
    mark_messages_viewed(state, account_id, chat_id, message_ids);
    if retry_initial {
        eprintln!(
            "TDLib initial history returned one message ({account_id}); retrying once after synchronization"
        );
        let weak_state = Rc::downgrade(state);
        let account_id = account_id.to_owned();
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            let Some(state) = weak_state.upgrade() else {
                return;
            };
            let is_current_chat = state
                .sessions
                .borrow()
                .get(&account_id)
                .is_some_and(|session| {
                    session.open_chat_id == Some(chat_id)
                        && session.history_generation == generation
                        && session.initial_history_retry_attempted
                });
            if is_current_chat {
                request_chat_history(&state, &account_id, chat_id, false);
            }
        });
    }
}

fn should_retry_initial_history(
    is_older_page: bool,
    received_count: usize,
    already_retried: bool,
) -> bool {
    !is_older_page && received_count == 1 && !already_retried
}

fn parse_history_request(extra: &str) -> Option<(i64, u64, u64)> {
    let mut parts = extra.strip_prefix("adwagram-history:")?.split(':');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

fn process_history_error(
    state: &Rc<ApplicationState>,
    account_id: &str,
    request: (i64, u64, u64),
    code: Option<i64>,
) -> bool {
    let (chat_id, generation, request_id) = request;
    let mut sessions = state.sessions.borrow_mut();
    let Some(session) = sessions.get_mut(account_id) else {
        return false;
    };
    if session.open_chat_id != Some(chat_id)
        || session.history_generation != generation
        || session.history_request_id != Some(request_id)
    {
        return false;
    }
    session.history_request_id = None;
    if code == Some(404) {
        session.has_more_history = false;
    }
    true
}

fn process_new_message(state: &Rc<ApplicationState>, account_id: &str, update: &Value) {
    let Some(message) = update.get("message") else {
        return;
    };
    let Some(chat_id) = message.get("chat_id").and_then(Value::as_i64) else {
        return;
    };
    let (message, requested_users, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some((message, requested_users)) = prepare_message(session, message) else {
            return;
        };
        let messages = if session.open_chat_id == Some(chat_id) {
            session.message_store.upsert(message.clone());
            Some(session.message_store.ordered())
        } else {
            None
        };
        (message, requested_users, messages)
    };
    request_sender_users(state, account_id, requested_users);
    if let Some(messages) = messages {
        request_missing_reply_messages(state, account_id, &messages);
        if state.active_account_id.borrow().as_str() == account_id {
            state.main_view.set_messages(chat_id, &messages);
            request_photo_downloads(state, account_id, &messages);
            request_video_downloads(state, account_id, &messages);
        }
        if state.active_account_id.borrow().as_str() == account_id {
            mark_messages_viewed(state, account_id, chat_id, vec![message.id]);
        }
    }
    show_new_message_notification(state, account_id, &message);
}

fn show_new_message_notification(
    state: &Rc<ApplicationState>,
    account_id: &str,
    message: &MessageItem,
) {
    if message.is_outgoing {
        return;
    }

    let (chat, hide_content) = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return;
        };
        (
            session.chat_store.get(message.chat_id).cloned(),
            state.hide_notification_content.get(),
        )
    };
    if chat.as_ref().is_some_and(|chat| chat.is_muted)
        || (state.window.is_active()
            && state.active_account_id.borrow().as_str() == account_id
            && state.main_view.is_chat_selected(message.chat_id))
    {
        return;
    }

    let title =
        if chat.as_ref().is_some_and(|chat| chat.is_group) && !message.sender_name.is_empty() {
            message.sender_name.clone()
        } else {
            chat.as_ref()
                .map(|chat| chat.title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| {
                    if message.sender_name.is_empty() {
                        gettext("New message")
                    } else {
                        message.sender_name.clone()
                    }
                })
        };
    let body = if hide_content {
        gettext("New message")
    } else {
        notification_excerpt(&message.text)
    };
    let notification = gio::Notification::new(&title);
    notification.set_body(Some(&body));
    notification.set_default_action_and_target_value(
        "app.open-chat",
        Some(&(account_id.to_owned(), message.chat_id).to_variant()),
    );
    if let Some(path) = chat.as_ref().and_then(|chat| chat.avatar_path.as_deref()) {
        let icon = gio::FileIcon::new(&gio::File::for_path(path));
        notification.set_icon(&icon);
    }
    state.app.send_notification(
        Some(&message_notification_id(account_id, message.chat_id)),
        &notification,
    );
}

fn notification_excerpt(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return gettext("New message");
    }
    let mut excerpt: String = text.chars().take(180).collect();
    if text.chars().count() > 180 {
        excerpt.push('…');
    }
    excerpt
}

fn message_notification_id(account_id: &str, chat_id: i64) -> String {
    format!("adwagram-{account_id}-chat-{chat_id}")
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
    let new_id = message.get("id").and_then(Value::as_i64);
    let mut ids = vec![old_id];
    if let Some(new_id) = new_id {
        ids.push(new_id);
    }
    cleanup_photo_paths_for_message_ids(state, account_id, &ids);
    let (requested_user, messages) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if session.open_chat_id != Some(chat_id) {
            return;
        }
        let Some((message, requested_users)) = prepare_message(session, message) else {
            return;
        };
        session.message_store.replace(chat_id, old_id, message);
        (requested_users, session.message_store.ordered())
    };
    request_sender_users(state, account_id, requested_user);
    request_missing_reply_messages(state, account_id, &messages);
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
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
    let mut ids = vec![old_id];
    if let Some(message_id) = message.get("id").and_then(Value::as_i64) {
        ids.push(message_id);
    }
    cleanup_photo_paths_for_message_ids(state, account_id, &ids);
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
                session.message_store.replace(chat_id, old_id, message);
            }
        } else {
            session.message_store.mark_failed(chat_id, old_id);
        }
        session.message_store.ordered()
    };
    if state.active_account_id.borrow().as_str() == account_id {
        state.main_view.set_messages(chat_id, &messages);
        request_photo_downloads(state, account_id, &messages);
        request_video_downloads(state, account_id, &messages);
    }
}

fn cleanup_photo_paths_for_message_ids(
    state: &Rc<ApplicationState>,
    account_id: &str,
    message_ids: &[i64],
) {
    let paths = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        message_ids
            .iter()
            .filter_map(|message_id| session.photo_paths_by_message_id.remove(message_id))
            .collect::<Vec<_>>()
    };
    for path in paths {
        remove_photo_file(&path);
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
    let (deleted_message_ids, is_open_chat, last_message_deleted, updated_chats) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let deleted_message_ids: Vec<_> = message_ids.iter().filter_map(Value::as_i64).collect();
        if deleted_message_ids.is_empty() {
            return;
        }
        let last_message_deleted = session
            .chat_store
            .clear_last_message_if_deleted(chat_id, &deleted_message_ids);
        let is_open_chat = session.open_chat_id == Some(chat_id);
        let messages = if is_open_chat {
            session.message_store.remove(chat_id, &deleted_message_ids);
            session.message_store.ordered()
        } else {
            Vec::new()
        };
        if last_message_deleted {
            if let Some(last_message) = messages.last() {
                session.chat_store.update_last_message_preview(
                    chat_id,
                    last_message.id,
                    &last_message.text,
                );
            }
        }
        (
            deleted_message_ids,
            is_open_chat,
            last_message_deleted,
            last_message_deleted.then(|| session.chat_store.ordered_chats()),
        )
    };
    if state.active_account_id.borrow().as_str() == account_id {
        if is_open_chat {
            state
                .main_view
                .remove_messages(chat_id, &deleted_message_ids);
        }
        if let Some(chats) = updated_chats {
            state.main_view.set_chats(&chats);
            refresh_search_results(state, account_id);
        }
    }
    if last_message_deleted {
        let client = state
            .sessions
            .borrow()
            .get(account_id)
            .and_then(|session| session.client.clone());
        if let Some(client) = client {
            if let Err(error) = client.send(json!({
                "@type": "getChat",
                "@extra": format!("adwagram-delete-refresh:{chat_id}"),
                "chat_id": chat_id
            })) {
                eprintln!("Impossibile aggiornare l'anteprima della chat eliminata: {error}");
            }
        }
    }
}

fn prepare_message(
    session: &mut AccountSession,
    raw_message: &Value,
) -> Option<(MessageItem, Vec<i64>)> {
    let content_type = raw_message
        .pointer("/content/@type")
        .and_then(Value::as_str)
        .unwrap_or("<missing>");
    let source_text = raw_message
        .pointer("/content/text/text")
        .and_then(Value::as_str);
    let trace_special = content_type.starts_with("messageChat")
        || content_type == "messageAnimatedEmoji"
        || (content_type == "messageText" && source_text.is_some_and(|text| !text.is_ascii()));
    let Some(chat_id) = raw_message.get("chat_id").and_then(Value::as_i64) else {
        if trace_special {
            eprintln!(
                "TDLib special message skipped: content_type={content_type}, missing chat_id"
            );
        }
        return None;
    };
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
    let Some(mut message) = MessageItem::from_tdlib_with_user_names(
        raw_message,
        resolved_name.as_deref(),
        &fallback_name,
        &session.user_names,
    ) else {
        if trace_special {
            eprintln!("TDLib special message skipped: content_type={content_type}");
        }
        return None;
    };
    if trace_special {
        eprintln!(
            "TDLib special message parsed: content_type={content_type}, service={}, text_chars={}",
            message.service_action.is_some(),
            message.text.chars().count()
        );
    }
    let last_read_outbox_message_id = session
        .chat_store
        .last_read_outbox_message_id(chat_id)
        .unwrap_or_default();
    if message.is_outgoing
        && message.id <= last_read_outbox_message_id
        && message.status == MessageStatus::Sent
    {
        message.status = MessageStatus::Read;
    }
    if let Some(photo) = message.photo.as_mut() {
        if let Some(path) = session.downloaded_photo_paths.get(&photo.file_id) {
            photo.local_path = Some(path.clone());
            photo.is_downloading_completed = true;
        }
    }
    if let Some(video) = message.video.as_mut() {
        if video.thumbnail_path.is_none() {
            if let Some(thumb_id) = video.thumbnail_file_id {
                if let Some(path) = session.downloaded_photo_paths.get(&thumb_id) {
                    video.thumbnail_path = Some(path.clone());
                }
            }
        }
    }
    let requested_users = message
        .sender_user_id
        .into_iter()
        .chain(message.service_user_ids.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .filter(|user_id| {
            !session.user_names.contains_key(user_id) && session.requested_user_ids.insert(*user_id)
        })
        .collect();
    Some((message, requested_users))
}

fn request_photo_downloads(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let (client, file_ids) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(client) = session.client.clone() else {
            return;
        };
        let file_ids = messages
            .iter()
            .filter_map(|message| message.photo.as_ref())
            .filter(|photo| !photo.is_downloading_completed)
            .map(|photo| photo.file_id)
            .filter(|file_id| session.requested_photo_file_ids.insert(*file_id))
            .collect::<Vec<_>>();
        (client, file_ids)
    };

    for file_id in file_ids {
        if let Err(error) = client.send(json!({
            "@type": "downloadFile",
            "@extra": format!("adwagram-photo-file:{file_id}"),
            "file_id": file_id,
            "priority": 16,
            "offset": 0,
            "limit": 0,
            "synchronous": false
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session.requested_photo_file_ids.remove(&file_id);
            }
            eprintln!("Impossibile scaricare una foto da Telegram: {error}");
        }
    }
}

fn process_photo_file(state: &Rc<ApplicationState>, account_id: &str, file: &Value) {
    let (Some(file_id), Some(path)) = (
        file.get("id").and_then(Value::as_i64),
        file.pointer("/local/path")
            .and_then(Value::as_str)
            .filter(|path| !path.trim().is_empty()),
    ) else {
        return;
    };
    if !file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return;
    }

    let updated_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        session
            .downloaded_photo_paths
            .insert(file_id, path.to_owned());
        session.requested_photo_file_ids.remove(&file_id);
        session.message_store.update_photo_file(file_id, path)
    };

    if state.active_account_id.borrow().as_str() == account_id {
        for message in &updated_messages {
            state.main_view.update_message(message);
        }
    }
}

fn request_video_downloads(
    state: &Rc<ApplicationState>,
    account_id: &str,
    messages: &[MessageItem],
) {
    let (client, requests) = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        let Some(client) = session.client.clone() else {
            return;
        };
        let mut downloads: Vec<(i64, i32)> = Vec::new();
        for message in messages {
            let Some(video) = message.video.as_ref() else {
                continue;
            };
            if let Some(thumb_id) = video.thumbnail_file_id.filter(|&id| id > 0) {
                if video.thumbnail_path.is_none()
                    && session.requested_photo_file_ids.insert(thumb_id)
                {
                    downloads.push((thumb_id, THUMBNAIL_DOWNLOAD_PRIORITY));
                }
            }
            if video.file_id > 0
                && !video.is_downloading_completed
                && session.requested_photo_file_ids.insert(video.file_id)
            {
                downloads.push((video.file_id, VIDEO_DOWNLOAD_PRIORITY));
            }
        }
        (client, downloads)
    };

    for (file_id, priority) in requests {
        if let Err(error) = client.send(json!({
            "@type": "downloadFile",
            "@extra": format!("adwagram-photo-file:{file_id}"),
            "file_id": file_id,
            "priority": priority,
            "offset": 0,
            "limit": 0,
            "synchronous": false
        })) {
            if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
                session.requested_photo_file_ids.remove(&file_id);
            }
            eprintln!("Could not request video file download: {error}");
        }
    }
}

fn process_video_file(state: &Rc<ApplicationState>, account_id: &str, file: &Value) {
    let Some(file_id) = file.get("id").and_then(Value::as_i64).filter(|&id| id > 0) else {
        return;
    };
    let path = file
        .pointer("/local/path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let completed = file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let downloading_active = file
        .pointer("/local/is_downloading_active")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if !completed
        && !downloading_active
        && state.active_account_id.borrow().as_str() == account_id
    {
        state.main_view.mark_video_download_stopped(file_id);
    }

    let updated_messages = {
        let mut sessions = state.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(account_id) else {
            return;
        };
        if completed || !downloading_active {
            session.requested_photo_file_ids.remove(&file_id);
        }
        if completed {
            if let Some(path) = path {
                let is_thumb = session.message_store.ordered().iter().any(|msg| {
                    msg.video
                        .as_ref()
                        .and_then(|v| v.thumbnail_file_id)
                        == Some(file_id)
                });
                if is_thumb {
                    session
                        .downloaded_photo_paths
                        .insert(file_id, path.to_owned());
                }
            }
        }
        session.message_store.update_video_download_state(
            file_id,
            path,
            downloading_active,
            completed,
        )
    };

    if state.active_account_id.borrow().as_str() == account_id {
        for message in &updated_messages {
            if let Some(video) = message.video.as_ref() {
                let _ = &video.mime_type;
            }
            state.main_view.update_message(message);
        }
    }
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
}

fn disconnect_account(
    state: &Rc<ApplicationState>,
    account_id: &str,
    on_complete: Rc<dyn Fn()>,
) -> bool {
    let client = {
        let sessions = state.sessions.borrow();
        let Some(session) = sessions.get(account_id) else {
            return false;
        };
        if session.logout_requested {
            return false;
        }
        session.client.clone()
    };
    let Some(client) = client else {
        state
            .main_view
            .show_toast(&gettext("This account cannot be disconnected right now."));
        return false;
    };
    let extra = format!("adwagram-logout:{account_id}");
    if let Err(error) = client.send(json!({
        "@type": "logOut",
        "@extra": extra
    })) {
        eprintln!("Impossibile disconnettere l'account Telegram: {error}");
        state
            .main_view
            .show_toast(&gettext("Could not start account disconnection."));
        return false;
    }

    if let Some(session) = state.sessions.borrow_mut().get_mut(account_id) {
        session.logout_requested = true;
        session.logout_completion = Some(on_complete);
    } else {
        return false;
    }
    show_account_notice(state, account_id, &gettext("Disconnecting from Telegram…"));
    true
}

fn complete_logout(state: &Rc<ApplicationState>, account_id: &str) {
    let was_active = state.active_account_id.borrow().as_str() == account_id;
    match state.manager.borrow_mut().remove_account(account_id) {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("TDLib closed an account that was not in the account store");
        }
        Err(error) => {
            eprintln!("Could not remove the logged-out account profile: {error}");
            let completion = state
                .sessions
                .borrow_mut()
                .remove(account_id)
                .and_then(|mut session| session.logout_completion.take());
            if let Some(completion) = completion {
                completion();
            }
            state.main_view.show_toast(&gettext_format(
                "The account was logged out, but its profile could not be removed: {error}",
                &[("error", &error.to_string())],
            ));
            if was_active {
                start_account(state, account_id.to_owned(), true);
                show_account(state, account_id);
            }
            return;
        }
    }

    let completion = state
        .sessions
        .borrow_mut()
        .remove(account_id)
        .and_then(|mut session| session.logout_completion.take());
    if !was_active {
        if let Some(completion) = completion {
            completion();
        }
        return;
    }

    let ready_account_ids: HashSet<_> = state
        .sessions
        .borrow()
        .iter()
        .filter(|(_, session)| session.ready && !session.logout_requested)
        .map(|(id, _)| id.clone())
        .collect();
    let next_account = {
        let mut manager = state.manager.borrow_mut();
        let profiles = manager.profiles().to_vec();
        let next_profile = profiles
            .iter()
            .find(|profile| ready_account_ids.contains(&profile.id))
            .or_else(|| profiles.first())
            .cloned();
        match next_profile {
            Some(profile) => {
                if let Err(error) = manager.set_active(&profile.id) {
                    eprintln!("Could not activate the remaining account: {error}");
                    None
                } else {
                    let is_ready = ready_account_ids.contains(&profile.id);
                    Some((profile.id, is_ready))
                }
            }
            None => match manager.create_account() {
                Ok(profile) => Some((profile.id, false)),
                Err(error) => {
                    eprintln!("Impossibile creare un nuovo account: {error}");
                    None
                }
            },
        }
    };
    if let Some((next_account_id, is_ready)) = next_account {
        start_account(state, next_account_id.clone(), !is_ready);
        show_account(state, &next_account_id);
        if is_ready {
            if let Some(client) = state
                .sessions
                .borrow()
                .get(&next_account_id)
                .and_then(|session| session.client.clone())
            {
                request_account_chat_list(&client);
            }
        }
    }
    if let Some(completion) = completion {
        completion();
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

#[cfg(test)]
mod tests {
    use super::{
        account_username, build_message_request, notification_excerpt, parse_history_request,
        set_photo_request_path, should_retry_initial_history, telegram_error_message,
    };
    use crate::ui::window::{
        AttachmentKind, AttachmentSubmission, ComposerMode, ComposerSubmission,
    };
    use serde_json::json;

    #[test]
    fn notification_excerpt_trims_and_limits_message_content() {
        assert_eq!(notification_excerpt("  hello  "), "hello");
        let long_text = "a".repeat(181);
        assert_eq!(notification_excerpt(&long_text).chars().count(), 181);
        assert!(notification_excerpt(&long_text).ends_with('…'));
    }

    #[test]
    fn builds_normal_reply_and_edit_requests_with_the_expected_tdlib_shapes() {
        let normal = build_message_request(
            7,
            &ComposerSubmission {
                text: "hello".to_owned(),
                mode: ComposerMode::Normal,
                attachment: None,
            },
        );
        assert_eq!(normal["@type"], "sendMessage");
        assert!(normal.get("reply_to").is_none());
        assert_eq!(
            normal.pointer("/input_message_content/text/text"),
            Some(&json!("hello"))
        );

        let reply = build_message_request(
            7,
            &ComposerSubmission {
                text: "answer".to_owned(),
                mode: ComposerMode::Reply(42),
                attachment: None,
            },
        );
        assert_eq!(
            reply.get("reply_to"),
            Some(&json!({
                "@type": "inputMessageReplyToMessage",
                "message_id": 42
            }))
        );

        let mut photo = build_message_request(
            7,
            &ComposerSubmission {
                text: String::new(),
                mode: ComposerMode::Reply(42),
                attachment: Some(AttachmentSubmission {
                    path: "/tmp/photo.png".to_owned(),
                    kind: AttachmentKind::Photo,
                    caption: "caption".to_owned(),
                }),
            },
        );
        assert_eq!(
            photo.pointer("/input_message_content/@type"),
            Some(&json!("inputMessagePhoto"))
        );
        assert_eq!(
            photo.pointer("/input_message_content/photo/@type"),
            Some(&json!("inputFileLocal"))
        );
        set_photo_request_path(
            &mut photo,
            std::path::Path::new("/cache/adwagram/outgoing/photo.jpg"),
        )
        .expect("replace photo path with the normalized JPEG");
        assert_eq!(
            photo.pointer("/input_message_content/photo/path"),
            Some(&json!("/cache/adwagram/outgoing/photo.jpg"))
        );
        assert_eq!(
            photo.pointer("/input_message_content/caption/text"),
            Some(&json!("caption"))
        );
        assert_eq!(photo.pointer("/reply_to/message_id"), Some(&json!(42)));

        let document = build_message_request(
            7,
            &ComposerSubmission {
                text: String::new(),
                mode: ComposerMode::Normal,
                attachment: Some(AttachmentSubmission {
                    path: "/tmp/document.pdf".to_owned(),
                    kind: AttachmentKind::Document,
                    caption: String::new(),
                }),
            },
        );
        assert_eq!(
            document.pointer("/input_message_content/@type"),
            Some(&json!("inputMessageDocument"))
        );
        assert_eq!(
            document.pointer("/input_message_content/document/path"),
            Some(&json!("/tmp/document.pdf"))
        );

        let edit = build_message_request(
            7,
            &ComposerSubmission {
                text: "edited".to_owned(),
                mode: ComposerMode::Edit(42),
                attachment: None,
            },
        );
        assert_eq!(edit["@type"], "editMessageText");
        assert_eq!(edit["message_id"], 42);
        assert_eq!(
            edit.pointer("/input_message_content/text/text"),
            Some(&json!("edited"))
        );
    }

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

    #[test]
    fn parses_history_page_correlation_ids() {
        assert_eq!(
            parse_history_request("adwagram-history:42:3:8"),
            Some((42, 3, 8))
        );
        assert_eq!(parse_history_request("adwagram-history:42"), None);
        assert_eq!(parse_history_request("adwagram-history:bad:3:8"), None);
    }

    #[test]
    fn retries_a_single_message_initial_history_only_once() {
        assert!(should_retry_initial_history(false, 1, false));
        assert!(!should_retry_initial_history(false, 1, true));
        assert!(!should_retry_initial_history(false, 2, false));
        assert!(!should_retry_initial_history(true, 1, false));
    }
}