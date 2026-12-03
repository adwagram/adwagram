use std::rc::Rc;

use serde_json::json;

use crate::app::state::ApplicationState;

pub(crate) fn request_user_profile(state: &Rc<ApplicationState>, account_id: &str, user_id: i64) {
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

pub(crate) fn request_sender_users(
    state: &Rc<ApplicationState>,
    account_id: &str,
    user_ids: Vec<i64>,
) {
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