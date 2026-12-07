mod app;
pub mod i18n;
mod telegram;
mod ui;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk4::gio::{self, prelude::*};
use gtk4::glib::{self, VariantTy};
use libadwaita::prelude::*;
use libadwaita::{Application, ApplicationWindow};

use app::accounts::{show_account, start_account};
use app::actions::{register_actions, show_startup_error, APP_ID};
use app::chats::{handle_chat_search, handle_chat_selection};
use app::history::request_older_history;
use app::messaging::{handle_message_action, send_message};
use app::notifications::withdraw_chat_notification;
use app::settings::AppSettings;
use app::state::ApplicationState;
use i18n::gettext;
use telegram::accounts::AccountManager;
use telegram::client::TdlibRuntime;

fn register_notification_hooks(
    app: &Application,
    state_slot: Weak<RefCell<Option<Rc<ApplicationState>>>>,
    state: &Rc<ApplicationState>,
) {
    let open_chat_action = gio::SimpleAction::new(
        "open-chat",
        Some(VariantTy::new("(sx)").expect("valid (account_id, chat_id) variant type")),
    );
    let slot_for_action = state_slot.clone();
    open_chat_action.connect_activate(move |_, param| {
        let Some(slot) = slot_for_action.upgrade() else {
            return;
        };
        let Some(state) = slot.borrow().as_ref().cloned() else {
            return;
        };
        let Some((account_id, chat_id)) = param.and_then(|value| value.get::<(String, i64)>())
        else {
            return;
        };
        state.window.present();
        withdraw_chat_notification(state.app.upcast_ref(), &account_id, chat_id);
        if state.main_view.select_chat(chat_id) {
            let title = state
                .sessions
                .borrow()
                .get(&account_id)
                .and_then(|session| session.chat_store.get(chat_id))
                .map(|chat| chat.title.clone())
                .unwrap_or_default();
            handle_chat_selection(&state, Some((chat_id, title)));
        }
    });
    app.add_action(&open_chat_action);

    let weak_state = Rc::downgrade(state);
    state.window.connect_is_active_notify(move |window| {
        if !window.is_active() {
            return;
        }
        let Some(state) = weak_state.upgrade() else {
            return;
        };
        let account_id = state.active_account_id.borrow().clone();
        let open_chat_id = state
            .sessions
            .borrow()
            .get(&account_id)
            .and_then(|session| session.open_chat_id);
        if let Some(chat_id) = open_chat_id {
            withdraw_chat_notification(state.app.upcast_ref(), &account_id, chat_id);
        }
    });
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

        let settings = Rc::new(RefCell::new(AppSettings::new()));
        let send_on_enter = Rc::new(Cell::new(settings.borrow().send_on_enter()));
        let hide_notification_content =
            Rc::new(Cell::new(settings.borrow().hide_notification_content()));
        let initial_layout = settings.borrow().message_action_layout();
        let message_action_layout = Rc::new(Cell::new(initial_layout));

        let main_view = ui::window::build_main_view(send_on_enter.clone());
        main_view.set_action_menu_layout(initial_layout);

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
            message_action_layout,
            settings,
        });
        register_notification_hooks(app, Rc::downgrade(&state_slot), &state);

        let weak_state = Rc::downgrade(&state);
        state.main_view.set_chat_selected_handler(move |selection| {
            if let Some(state) = weak_state.upgrade() {
                if let Some((chat_id, _)) = selection.as_ref() {
                    let account_id = state.active_account_id.borrow().clone();
                    withdraw_chat_notification(state.app.upcast_ref(), &account_id, *chat_id);
                }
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