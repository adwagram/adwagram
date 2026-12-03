use std::path::Path;
use serde_json::Value;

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
        .map(|username| username.trim().trim_start_matches('@').to_owned())
        .unwrap_or_default()
}

pub(crate) fn string_value(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

pub(crate) fn extract_avatar_path(user: &Value) -> Option<String> {
    [
        "/profile_photo/small/local/path",
        "/profile_photo/big/local/path",
    ]
    .into_iter()
    .find_map(|pointer| {
        user.pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty() && Path::new(path).is_file())
            .map(str::to_owned)
    })
}