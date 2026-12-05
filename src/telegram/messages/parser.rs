use std::collections::HashMap;

use serde_json::Value;

use crate::i18n::gettext;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageStatus {
    Sending,
    Sent,
    Read,
    Failed,
}

#[derive(Clone, Debug)]
pub struct PhotoAttachment {
    pub file_id: i64,
    pub width: i32,
    pub height: i32,
    pub local_path: Option<String>,
    pub is_downloading_completed: bool,
}

#[derive(Clone, Debug)]
pub struct VideoAttachment {
    pub file_id: i64,
    pub thumbnail_file_id: Option<i64>,
    pub duration: i32,
    pub width: i32,
    pub height: i32,
    pub mime_type: String,
    pub thumbnail_path: Option<String>,
    pub local_path: Option<String>,
    pub is_downloading_active: bool,
    pub is_downloading_completed: bool,
}

#[derive(Clone, Debug)]
pub struct DocumentAttachment {
    pub file_id: i64,
    pub file_name: String,
    pub mime_type: String,
    pub local_path: Option<String>,
    pub is_downloading_completed: bool,
}

#[derive(Clone, Debug)]
pub struct MessageItem {
    pub chat_id: i64,
    pub id: i64,
    pub sender_user_id: Option<i64>,
    pub sender_name: String,
    pub text: String,
    pub caption: Option<String>,
    pub is_outgoing: bool,
    pub is_text: bool,
    pub is_edited: bool,
    pub status: MessageStatus,
    pub timestamp: i64,
    pub service_action: Option<String>,
    pub service_user_ids: Vec<i64>,
    pub reply_to_message_id: Option<i64>,
    pub reply_to_chat_id: Option<i64>,
    pub reply_to_sender: Option<String>,
    pub reply_to_text: Option<String>,
    pub photo: Option<PhotoAttachment>,
    pub video: Option<VideoAttachment>,
    pub document: Option<DocumentAttachment>,
}

impl MessageItem {
    pub fn formatted_time(&self) -> String {
        if self.timestamp <= 0 {
            return String::new();
        }
        let secs_of_day = self.timestamp.rem_euclid(86_400);
        let hours = secs_of_day / 3_600;
        let minutes = (secs_of_day % 3_600) / 60;
        format!("{hours:02}:{minutes:02}")
    }

    pub fn from_tdlib_with_user_names(
        raw: &Value,
        resolved_sender_name: Option<&str>,
        fallback_sender_name: &str,
        user_names: &HashMap<i64, String>,
    ) -> Option<Self> {
        let id = raw.get("id").and_then(Value::as_i64)?;
        let chat_id = raw.get("chat_id").and_then(Value::as_i64)?;
        let is_outgoing = raw
            .get("is_outgoing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let timestamp = raw.get("date").and_then(Value::as_i64).unwrap_or(0);
        let is_edited = raw
            .get("edit_date")
            .and_then(Value::as_i64)
            .is_some_and(|d| d > 0);

        let sender_user_id = raw
            .pointer("/sender_id/@type")
            .and_then(Value::as_str)
            .filter(|kind| *kind == "messageSenderUser")
            .and_then(|_| raw.pointer("/sender_id/user_id"))
            .and_then(Value::as_i64);

        let sender_name = resolved_sender_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .or_else(|| sender_user_id.and_then(|uid| user_names.get(&uid)).cloned())
            .unwrap_or_else(|| fallback_sender_name.to_owned());

        let sending_state_type = raw
            .pointer("/sending_state/@type")
            .and_then(Value::as_str);
        let status = match sending_state_type {
            Some("messageSendingStatePending") => MessageStatus::Sending,
            Some("messageSendingStateFailed") => MessageStatus::Failed,
            _ if is_outgoing => MessageStatus::Sent,
            _ => MessageStatus::Read,
        };

        let reply_to_message_id = raw
            .get("reply_to_message_id")
            .and_then(Value::as_i64)
            .or_else(|| raw.pointer("/reply_to/message_id").and_then(Value::as_i64))
            .or_else(|| {
                raw.pointer("/reply_to/reply_to_message_id")
                    .and_then(Value::as_i64)
            })
            .filter(|&mid| mid > 0);

        let reply_to_chat_id = raw
            .get("reply_to_chat_id")
            .and_then(Value::as_i64)
            .or_else(|| raw.pointer("/reply_to/chat_id").and_then(Value::as_i64))
            .filter(|&cid| cid != 0)
            .or_else(|| reply_to_message_id.map(|_| chat_id));

        let reply_to_text = non_empty_trimmed_str(raw.pointer("/reply_to/quote/text/text"))
            .or_else(|| non_empty_trimmed_str(raw.pointer("/reply_to/quote_text/text")));

        let reply_to_sender_id = raw
            .pointer("/reply_to/origin/sender_user_id")
            .and_then(Value::as_i64);
        let reply_to_sender = reply_to_sender_id
            .and_then(|uid| user_names.get(&uid))
            .cloned()
            .or_else(|| non_empty_trimmed_str(raw.pointer("/reply_to/origin/sender_name")));

        let content = raw.get("content")?;
        let mut item = Self {
            chat_id,
            id,
            sender_user_id,
            sender_name,
            text: String::new(),
            caption: None,
            is_outgoing,
            is_text: false,
            is_edited,
            status,
            timestamp,
            service_action: None,
            service_user_ids: Vec::new(),
            reply_to_message_id,
            reply_to_chat_id,
            reply_to_sender,
            reply_to_text,
            photo: None,
            video: None,
            document: None,
        };
        item.apply_content(content, user_names);
        Some(item)
    }

    pub fn apply_content(&mut self, content: &Value, user_names: &HashMap<i64, String>) {
        let content_type = content.get("@type").and_then(Value::as_str).unwrap_or("");
        self.is_text = false;
        self.caption = None;
        self.service_action = None;
        self.service_user_ids.clear();
        self.photo = None;
        self.video = None;
        self.document = None;

        match content_type {
            "messageText" => {
                self.is_text = true;
                self.text = content
                    .pointer("/text/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
            }
            "messagePhoto" => {
                let caption = extract_caption(content);
                self.caption = caption.clone();
                self.text = caption.unwrap_or_default();
                self.photo = parse_photo_content(content);
            }
            "messageVideo" => {
                let caption = extract_caption(content);
                self.caption = caption.clone();
                self.text = caption.unwrap_or_else(|| gettext("Video"));
                self.video = parse_video_content(content);
            }
            "messageDocument" => {
                let caption = extract_caption(content);
                self.caption = caption.clone();
                let doc = parse_document_content(content);
                let fallback_label = doc
                    .as_ref()
                    .map(|d| d.file_name.clone())
                    .unwrap_or_else(|| gettext("Document"));
                self.text = caption.unwrap_or(fallback_label);
                self.document = parse_document_content(content);
            }
            "messageAnimatedEmoji" => {
                self.text = extract_animated_emoji(content).unwrap_or_else(|| gettext("Emoji"));
            }
            other if other.starts_with("messageChat") => {
                let mut ids = Vec::new();
                if let Some(uid) = content.get("user_id").and_then(Value::as_i64) {
                    ids.push(uid);
                }
                if let Some(arr) = content.get("member_user_ids").and_then(Value::as_array) {
                    ids.extend(arr.iter().filter_map(Value::as_i64));
                }
                self.service_user_ids = ids;
                let action_text =
                    format_service_text(content_type, &self.service_user_ids, user_names);
                self.service_action = Some(action_text.clone());
                self.text = action_text;
            }
            _ => {
                self.text = gettext("Unsupported message");
            }
        }
    }
}

pub(super) fn extract_caption(content: &Value) -> Option<String> {
    content
        .pointer("/caption/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn extract_animated_emoji(content: &Value) -> Option<String> {
    content
        .get("emoji")
        .or_else(|| content.pointer("/animated_emoji/sticker/emoji"))
        .or_else(|| content.pointer("/sticker/emoji"))
        .and_then(Value::as_str)
        .filter(|emoji| !emoji.trim().is_empty())
        .map(str::to_owned)
}

fn non_empty_trimmed_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn i64_to_i32_clamped(value: i64) -> i32 {
    i32::try_from(value).unwrap_or_else(|_| {
        if value < 0 {
            i32::MIN
        } else {
            i32::MAX
        }
    })
}

pub(super) fn parse_photo_content(content: &Value) -> Option<PhotoAttachment> {
    let sizes = content.pointer("/photo/sizes")?.as_array()?;
    let chosen = sizes
        .iter()
        .rev()
        .find(|size| {
            let file = size.get("photo");
            let completed = file
                .and_then(|f| f.pointer("/local/is_downloading_completed"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let has_path =
                non_empty_trimmed_str(file.and_then(|f| f.pointer("/local/path"))).is_some();
            completed && has_path
        })
        .or_else(|| sizes.last())?;

    let width = i64_to_i32_clamped(chosen.get("width").and_then(Value::as_i64).unwrap_or(0));
    let height = i64_to_i32_clamped(chosen.get("height").and_then(Value::as_i64).unwrap_or(0));
    let file = chosen.get("photo")?;
    let file_id = file.get("id").and_then(Value::as_i64).unwrap_or(0);
    let completed = file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let local_path = non_empty_trimmed_str(file.pointer("/local/path"));

    Some(PhotoAttachment {
        file_id,
        width,
        height,
        local_path,
        is_downloading_completed: completed,
    })
}

pub(super) fn parse_video_content(content: &Value) -> Option<VideoAttachment> {
    let video_obj = content.get("video")?;
    let duration = i64_to_i32_clamped(
        video_obj
            .get("duration")
            .and_then(Value::as_i64)
            .unwrap_or(0),
    );
    let width = i64_to_i32_clamped(video_obj.get("width").and_then(Value::as_i64).unwrap_or(0));
    let height = i64_to_i32_clamped(video_obj.get("height").and_then(Value::as_i64).unwrap_or(0));
    let mime_type = non_empty_trimmed_str(video_obj.get("mime_type"))
        .unwrap_or_else(|| "video/mp4".to_owned());

    let thumb_file = video_obj.pointer("/thumbnail/file");
    let thumbnail_file_id = thumb_file
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .filter(|&id| id > 0);
    let thumbnail_path = non_empty_trimmed_str(thumb_file.and_then(|f| f.pointer("/local/path")));

    let file = video_obj.get("video");
    let file_id = file.and_then(|f| f.get("id")).and_then(Value::as_i64).unwrap_or(0);
    let is_downloading_active = file
        .and_then(|f| f.pointer("/local/is_downloading_active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_downloading_completed = file
        .and_then(|f| f.pointer("/local/is_downloading_completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let local_path = non_empty_trimmed_str(file.and_then(|f| f.pointer("/local/path")));

    Some(VideoAttachment {
        file_id,
        thumbnail_file_id,
        duration,
        width,
        height,
        mime_type,
        thumbnail_path,
        local_path,
        is_downloading_active,
        is_downloading_completed,
    })
}

pub(super) fn parse_document_content(content: &Value) -> Option<DocumentAttachment> {
    let doc_obj = content.get("document")?;
    let file_name = non_empty_trimmed_str(doc_obj.get("file_name"))
        .unwrap_or_else(|| gettext("Document"));
    let mime_type = non_empty_trimmed_str(doc_obj.get("mime_type"))
        .unwrap_or_else(|| "application/octet-stream".to_owned());

    let file = doc_obj.get("document");
    let file_id = file.and_then(|f| f.get("id")).and_then(Value::as_i64).unwrap_or(0);
    let is_downloading_completed = file
        .and_then(|f| f.pointer("/local/is_downloading_completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let local_path = non_empty_trimmed_str(file.and_then(|f| f.pointer("/local/path")));

    Some(DocumentAttachment {
        file_id,
        file_name,
        mime_type,
        local_path,
        is_downloading_completed,
    })
}

pub(super) fn format_service_text(
    content_type: &str,
    user_ids: &[i64],
    user_names: &HashMap<i64, String>,
) -> String {
    let names: Vec<String> = user_ids
        .iter()
        .filter_map(|id| user_names.get(id).cloned())
        .collect();
    if !names.is_empty() {
        return format!("{} ({})", gettext("Service notification"), names.join(", "));
    }
    let _ = content_type;
    gettext("Service notification")
}