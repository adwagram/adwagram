mod app;
pub mod i18n;
mod telegram;
mod ui;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita::glib;
use libadwaita::{Application, ApplicationWindow};

use app::accounts::{show_account, start_account};
use app::actions::{register_actions, show_startup_error, APP_ID};
use app::chats::{handle_chat_search, handle_chat_selection};
use app::history::request_older_history;
use app::messaging::{handle_message_action, send_message};
use app::state::ApplicationState;
use i18n::gettext;
use telegram::accounts::AccountManager;
use telegram::client::TdlibRuntime;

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
