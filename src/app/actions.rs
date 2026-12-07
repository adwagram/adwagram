use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use libadwaita::{AboutDialog, Application, ApplicationWindow, StatusPage};

use crate::app::accounts::{activate_account, add_account, disconnect_account, show_account};
use crate::app::notifications::notification_id;
use crate::app::state::ApplicationState;
use crate::i18n::gettext;
use crate::ui;
use crate::ui::chat_view::MessageActionMenuLayout;

pub(crate) const APP_ID: &str = "io.github.adwagram.AdwaGram";

pub(crate) fn register_actions(
    app: &Application,
    state_slot: Weak<RefCell<Option<Rc<ApplicationState>>>>,
) {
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
        let weak_state = Rc::downgrade(&state);
        let on_layout_changed: Rc<dyn Fn(MessageActionMenuLayout)> = Rc::new(move |next_layout| {
            if let Some(state) = weak_state.upgrade() {
                state.main_view.set_action_menu_layout(next_layout);
            }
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
            state.message_action_layout.clone(),
            state.settings.clone(),
            Some(on_layout_changed),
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
            .withdraw_notification(&notification_id(&account_id, chat_id));
        if !state.main_view.select_chat(chat_id) {
            eprintln!("Could not open notification chat {chat_id} for account {account_id}");
        }
    });
    app.add_action(&open_chat);

    let switch_account =
        gio::SimpleAction::new("switch-account", Some(&String::static_variant_type()));
    let state_for_switch = state_slot.clone();
    switch_account.connect_activate(move |_, parameter| {
        let Some(account_id) = parameter.and_then(|param| param.get::<String>()) else {
            eprintln!("app.switch-account received an invalid account_id target");
            return;
        };
        let Some(state_slot) = state_for_switch.upgrade() else {
            return;
        };
        let Some(state) = state_slot.borrow().as_ref().cloned() else {
            return;
        };
        activate_account(&state, &account_id);
    });
    app.add_action(&switch_account);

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

pub(crate) fn show_startup_error(app: &Application, message: &str) {
    let status = StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title(gettext("Could not start AdwaGram"))
        .description(message)
        .build();
    let window = ApplicationWindow::builder()
        .application(app)
        .title("AdwaGram")
        .default_width(520)
        .default_height(360)
        .content(&status)
        .build();
    window.present();
}