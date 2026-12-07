use serde_json::{json, Value};

fn attach_reply_to_message_id(payload: &mut Value, reply_to_message_id: Option<i64>) {
    if let Some(message_id) = reply_to_message_id.filter(|&id| id > 0) {
        payload["reply_to_message_id"] = json!(message_id);
    }
}

fn with_extra(mut payload: Value, extra: Option<&str>) -> Value {
    if let Some(extra) = extra {
        payload["@extra"] = json!(extra);
    }
    payload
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
    attach_reply_to_message_id(&mut payload, reply_to_message_id);
    with_extra(payload, extra)
}

pub(crate) fn build_photo_message_payload(
    chat_id: i64,
    path: &str,
    caption: &str,
    reply_to_message_id: Option<i64>,
    extra: Option<&str>,
) -> Value {
    let resolved_path = path;
    let mut payload = json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "input_message_content": {
            "@type": "inputMessagePhoto",
            "photo": {
                "@type": "inputFileLocal",
                "path": resolved_path
            },
            "caption": {
                "@type": "formattedText",
                "text": caption
            }
        }
    });
    attach_reply_to_message_id(&mut payload, reply_to_message_id);
    with_extra(payload, extra)
}

pub(crate) fn build_edit_message_text_payload(
    chat_id: i64,
    message_id: i64,
    text: &str,
    extra: Option<&str>,
) -> Value {
    with_extra(
        json!({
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
        }),
        extra,
    )
}

pub(crate) fn build_delete_messages_payload(
    chat_id: i64,
    message_ids: &[i64],
    revoke: bool,
    extra: Option<&str>,
) -> Value {
    with_extra(
        json!({
            "@type": "deleteMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            "revoke": revoke
        }),
        extra,
    )
}