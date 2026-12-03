use std::rc::Rc;

use serde_json::Value;

use crate::app::state::ApplicationState;
use crate::i18n::gettext;
use crate::ui::window::AccountMenuItem;

pub(crate) fn sync_account_menu(state: &Rc<ApplicationState>) {
    let active_id = state.active_account_id.borrow().clone();
    let items: Vec<AccountMenuItem> = {
        let manager = state.manager.borrow();
        let sessions = state.sessions.borrow();
        manager
            .profiles()
            .iter()
            .map(|profile| {
                let is_logging_out = sessions
                    .get(&profile.id)
                    .is_some_and(|session| session.logout_requested);
                let label = if is_logging_out {
                    format!("{} ({})", profile.id, gettext("Disconnecting…"))
                } else {
                    profile.id.clone()
                };
                AccountMenuItem {
                    id: profile.id.clone(),
                    label,
                    is_active: profile.id == active_id,
                }
            })
            .collect()
    };
    state.main_view.set_accounts(&items);
}

pub(crate) fn show_account_notice(state: &Rc<ApplicationState>, account_id: &str, message: &str) {
    if state.wizard_account_id.borrow().as_deref() == Some(account_id) {
        if let Some(session) = state.sessions.borrow().get(account_id) {
            session.wizard.show_error(message);
        }
    } else {
        state.main_view.show_toast(message);
    }
}

pub(crate) fn account_user(update: &Value) -> Option<&Value> {
    (update.get("@type").and_then(Value::as_str) == Some("user")).then_some(update)
}

pub(crate) fn account_username(user: &Value) -> Option<String> {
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