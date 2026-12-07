use std::path::Path;
use std::rc::Rc;

use gtk4::gdk::Texture;
use serde_json::Value;

use crate::app::state::ApplicationState;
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
                    .is_some_and(|s| s.logout_requested);

                AccountMenuItem {
                    id: profile.id.clone(),
                    full_name: profile.display_name.clone(),
                    username: profile.username.clone(),
                    phone_number: profile.phone_number.clone(),
                    avatar: load_avatar_texture(profile.avatar_path.as_deref()),
                    is_active: profile.id == active_id,
                    is_logging_out,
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

pub(crate) fn load_avatar_texture(path: Option<&str>) -> Option<Texture> {
    let path = path.map(str::trim).filter(|p| !p.is_empty())?;
    let file_path = Path::new(path);
    if !file_path.is_file() {
        return None;
    }
    Texture::from_filename(file_path).ok()
}
/*
pub(crate) fn user_avatar_local_path(user: &Value) -> Option<String> {
    [
        "/profile_photo/small/local/path",
        "/profile_photo/big/local/path",
    ]
    .into_iter()
    .find_map(|pointer| {
        user.pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty() && std::path::Path::new(path).is_file())
            .map(str::to_owned)
    })
}

pub(crate) fn user_avatar_file_id(user: &Value) -> Option<i64> {
    user.pointer("/profile_photo/small/id")
        .and_then(Value::as_i64)
        .or_else(|| user.pointer("/profile_photo/big/id").and_then(Value::as_i64))
}
        */