use serde_json::{json, Value};

pub(crate) fn build_reply_to_payload(reply_to_message_id: Option<i64>) -> Option<Value> {
    reply_to_message_id.filter(|&id| id > 0).map(|message_id| {
        json!({
            "@type": "inputMessageReplyToMessage",
            "message_id": message_id
        })
    })
}

pub(crate) fn build_text_message_payload(
    chat_id: i64,
    text: &str,
    reply_to_message_id: Option<i64>,
    extra: Option<&str>,
) -> Value {
    let mut payload = json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": {
                "@type": "formattedText",
                "text": text
            }
        }
    });
    if let Some(reply_to) = build_reply_to_payload(reply_to_message_id) {
        payload["reply_to"] = reply_to;
    }
    if let Some(extra) = extra {
        payload["@extra"] = json!(extra);
    }
    payload
}

pub(crate) fn build_photo_message_payload(
    chat_id: i64,
    path: &str,
    caption: &str,
    reply_to_message_id: Option<i64>,
    extra: Option<&str>,
) -> Value {
    let mut payload = json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "input_message_content": {
            "@type": "inputMessagePhoto",
            "photo": {
                "@type": "inputFileLocal",
                "path": path
            },
            "caption": {
                "@type": "formattedText",
                "text": caption
            }
        }
    });
    if let Some(reply_to) = build_reply_to_payload(reply_to_message_id) {
        payload["reply_to"] = reply_to;
    }
    if let Some(extra) = extra {
        payload["@extra"] = json!(extra);
    }
    payload
}

pub(crate) fn build_edit_message_text_payload(
    chat_id: i64,
    message_id: i64,
    text: &str,
    extra: Option<&str>,
) -> Value {
    let mut payload = json!({
        "@type": "editMessageText",
        "chat_id": chat_id,
        "message_id": message_id,
        "input_message_content": {
            "@type": "inputMessageText",
            "text": {
                "@type": "formattedText",
                "text": text
            }
        }
    });
    if let Some(extra) = extra {
        payload["@extra"] = json!(extra);
    }
    payload
}

pub(crate) fn build_delete_messages_payload(
    chat_id: i64,
    message_ids: &[i64],
    revoke: bool,
    extra: Option<&str>,
) -> Value {
    let mut payload = json!({
        "@type": "deleteMessages",
        "chat_id": chat_id,
        "message_ids": message_ids,
        "revoke": revoke
    });
    if let Some(extra) = extra {
        payload["@extra"] = json!(extra);
    }
    payload
}