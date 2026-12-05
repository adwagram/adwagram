use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

fn attach_reply_to_message_id(payload: &mut Value, reply_to_message_id: Option<i64>) {
    if let Some(message_id) = reply_to_message_id.filter(|&id| id > 0) {
        payload["reply_to_message_id"] = json!(message_id);
    }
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
    let resolved_path = normalize_photo_send_path(path);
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

fn is_heic_or_heif(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "heic" | "heif"))
}

fn convert_heic_to_jpeg(source_path: &str) -> Option<PathBuf> {
    let pixbuf = gtk4::gdk_pixbuf::Pixbuf::from_file(source_path).ok()?;
    let width = pixbuf.width();
    let height = pixbuf.height();
    if width <= 0 || height <= 0 {
        return None;
    }

    let max_side = 2560;
    let scaled = if width.max(height) > max_side {
        let scale = max_side as f64 / width.max(height) as f64;
        let new_w = ((width as f64) * scale).round().max(1.0) as i32;
        let new_h = ((height as f64) * scale).round().max(1.0) as i32;
        pixbuf.scale_simple(new_w, new_h, gtk4::gdk_pixbuf::InterpType::Bilinear)?
    } else {
        pixbuf
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut target = std::env::temp_dir();
    target.push(format!("adwagram-heic-{nanos}.jpg"));

    if scaled.savev(&target, "jpeg", &[("quality", "85")]).is_ok() {
        Some(target)
    } else {
        let _ = fs::remove_file(&target);
        None
    }
}

fn normalize_photo_send_path(path: &str) -> String {
    if !is_heic_or_heif(path) {
        return path.to_owned();
    }
    convert_heic_to_jpeg(path)
        .and_then(|converted| converted.to_str().map(str::to_owned))
        .unwrap_or_else(|| {
            eprintln!("Impossibile convertire .heic/.heif in JPEG prima dell'invio ({path}); invio percorso originale");
            path.to_owned()
        })
}