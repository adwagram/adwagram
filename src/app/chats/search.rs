use std::rc::Rc;

use libadwaita::glib;
use serde_json::{json, Value};

use crate::app::state::ApplicationState;

pub(crate) fn parse_search_request_generation(request: &str) -> Option<(bool, u64)> {
    let (is_server, generation) =
        if let Some(generation) = request.strip_prefix("adwagram-search-local:") {
            (false, generation)
        } else if let Some(generation) = request.strip_prefix("adwagram-search-server:") {
            (true, generation)
        } else {
            return None;
        };
    generation.parse::<u64>().ok().map(|gen| (is_server, gen))
}

pub(crate) fn is_current_search_request(
    state: &Rc<ApplicationState>,
    account_id: &str,
    request: &str,
) -> bool {
    let sessions = state.sessions.borrow();
    let Some(session) = sessions.get(account_id) else {
        return false;
    };
    if let Some((_, generation)) = parse_search_request_generation(request) {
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

pub(crate) fn handle_chat_search(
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

pub(super) fn dispatch_chat_search(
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

pub(crate) fn process_search_chats_response(
    state: &Rc<ApplicationState>,
    account_id: &str,
    update: &Value,
) {
    let Some((is_server, generation)) = update
        .get("@extra")
        .and_then(Value::as_str)
        .and_then(parse_search_request_generation)
    else {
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

pub(crate) fn refresh_search_results(state: &Rc<ApplicationState>, account_id: &str) {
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