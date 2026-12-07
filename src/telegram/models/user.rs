use serde_json::Value;

use crate::telegram::helpers::{find_existing_file_by_pointers, non_empty_str};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct UserProfile {
    pub(crate) first_name: String,
    pub(crate) last_name: String,
    pub(crate) username: String,
    pub(crate) avatar_path: Option<String>,
}

pub(crate) fn apply_user_profile(chat: &mut super::ChatItem, user: &UserProfile) {
    chat.first_name.clone_from(&user.first_name);
    chat.last_name.clone_from(&user.last_name);
    chat.username.clone_from(&user.username);
    if user.avatar_path.is_some() {
        chat.avatar_path.clone_from(&user.avatar_path);
    }
}

pub(crate) fn normalized_username(user: &Value) -> String {
    [
        user.pointer("/usernames/active_usernames")
            .and_then(Value::as_array)
            .and_then(|usernames| usernames.first()),
        user.pointer("/usernames/editable_username"),
        user.get("username"),
    ]
    .into_iter()
    .find_map(non_empty_str)
    .map(|username| username.trim_start_matches('@').to_owned())
    .unwrap_or_default()
}

pub(crate) fn string_value(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

pub(crate) fn extract_avatar_path(user: &Value) -> Option<String> {
    find_existing_file_by_pointers(
        user,
        &[
            "/profile_photo/small/local/path",
            "/profile_photo/big/local/path",
        ],
    )
}