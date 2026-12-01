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
            .pointer("/reply_to/message_id")
            .and_then(Value::as_i64)
            .filter(|&mid| mid > 0);
        let reply_to_chat_id = raw
            .pointer("/reply_to/chat_id")
            .and_then(Value::as_i64)
            .filter(|&cid| cid != 0);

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
            reply_to_sender: None,
            reply_to_text: None,
            photo: None,
            video: None,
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
            "messageAnimatedEmoji" => {
                self.text = extract_animated_emoji(content)
                    .unwrap_or_else(|| gettext("Emoji"));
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

fn extract_caption(content: &Value) -> Option<String> {
    content
        .pointer("/caption/text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn extract_animated_emoji(content: &Value) -> Option<String> {
    content
        .get("emoji")
        .or_else(|| content.pointer("/animated_emoji/sticker/emoji"))
        .or_else(|| content.pointer("/sticker/emoji"))
        .and_then(Value::as_str)
        .filter(|emoji| !emoji.trim().is_empty())
        .map(str::to_owned)
}

fn parse_photo_content(content: &Value) -> Option<PhotoAttachment> {
    let sizes = content.pointer("/photo/sizes")?.as_array()?;
    let chosen = sizes.last()?;
    let width = chosen.get("width").and_then(Value::as_i64).unwrap_or(0) as i32;
    let height = chosen.get("height").and_then(Value::as_i64).unwrap_or(0) as i32;
    let file = chosen.get("photo")?;
    let file_id = file.get("id").and_then(Value::as_i64).unwrap_or(0);
    let completed = file
        .pointer("/local/is_downloading_completed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let local_path = file
        .pointer("/local/path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned);

    Some(PhotoAttachment {
        file_id,
        width,
        height,
        local_path,
        is_downloading_completed: completed,
    })
}

fn parse_video_content(content: &Value) -> Option<VideoAttachment> {
    let video_obj = content.get("video")?;
    let duration = video_obj.get("duration").and_then(Value::as_i64).unwrap_or(0) as i32;
    let width = video_obj.get("width").and_then(Value::as_i64).unwrap_or(0) as i32;
    let height = video_obj.get("height").and_then(Value::as_i64).unwrap_or(0) as i32;
    let mime_type = video_obj
        .get("mime_type")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("video/mp4")
        .to_owned();

    let thumb_file = video_obj.pointer("/thumbnail/file");
    let thumbnail_file_id = thumb_file
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .filter(|&id| id > 0);
    let thumbnail_path = thumb_file
        .and_then(|f| f.pointer("/local/path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned);

    let file = video_obj.get("video");
    let file_id = file
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let is_downloading_active = file
        .and_then(|f| f.pointer("/local/is_downloading_active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_downloading_completed = file
        .and_then(|f| f.pointer("/local/is_downloading_completed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let local_path = file
        .and_then(|f| f.pointer("/local/path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned);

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

fn format_service_text(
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

#[derive(Default)]
pub struct MessageStore {
    messages: Vec<MessageItem>,
}

impl MessageStore {
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn upsert(&mut self, message: MessageItem) {
        if let Some(existing) = self
            .messages
            .iter_mut()
            .find(|item| item.chat_id == message.chat_id && item.id == message.id)
        {
            *existing = message;
        } else {
            self.messages.push(message);
        }
        self.messages.sort_by_key(|item| item.id);
    }

    pub fn replace(&mut self, chat_id: i64, old_id: i64, message: MessageItem) {
        self.messages
            .retain(|item| !(item.chat_id == chat_id && item.id == old_id));
        self.upsert(message);
    }

    pub fn remove(&mut self, chat_id: i64, message_ids: &[i64]) {
        self.messages
            .retain(|item| !(item.chat_id == chat_id && message_ids.contains(&item.id)));
    }

    pub fn mark_failed(&mut self, chat_id: i64, message_id: i64) {
        for item in &mut self.messages {
            if item.chat_id == chat_id && item.id == message_id {
                item.status = MessageStatus::Failed;
            }
        }
    }

    pub fn mark_read_through(&mut self, chat_id: i64, last_read_message_id: i64) -> Vec<MessageItem> {
        let mut changed = Vec::new();
        for item in &mut self.messages {
            if item.chat_id == chat_id
                && item.is_outgoing
                && item.id <= last_read_message_id
                && item.status != MessageStatus::Read
            {
                item.status = MessageStatus::Read;
                changed.push(item.clone());
            }
        }
        changed
    }

    pub fn get(&self, chat_id: i64, message_id: i64) -> Option<&MessageItem> {
        self.messages
            .iter()
            .find(|item| item.chat_id == chat_id && item.id == message_id)
    }

    pub fn ordered(&self) -> Vec<MessageItem> {
        let mut sorted = self.messages.clone();
        sorted.sort_by_key(|item| item.id);
        sorted
    }

    pub fn update_sender_name(&mut self, user_id: i64, name: &str) {
        for item in &mut self.messages {
            if item.sender_user_id == Some(user_id) {
                item.sender_name = name.to_owned();
            }
        }
    }

    pub fn refresh_service_messages_for_user(
        &mut self,
        user_id: i64,
        user_names: &HashMap<i64, String>,
    ) -> Vec<MessageItem> {
        let mut changed = Vec::new();
        for item in &mut self.messages {
            if item.service_action.is_some() && item.service_user_ids.contains(&user_id) {
                let updated_text =
                    format_service_text("messageChat", &item.service_user_ids, user_names);
                item.service_action = Some(updated_text.clone());
                item.text = updated_text;
                changed.push(item.clone());
            }
        }
        changed
    }

    pub fn update_content_with_user_names(
        &mut self,
        chat_id: i64,
        message_id: i64,
        content: &Value,
        user_names: &HashMap<i64, String>,
    ) -> Option<MessageItem> {
        let item = self
            .messages
            .iter_mut()
            .find(|item| item.chat_id == chat_id && item.id == message_id)?;
        item.apply_content(content, user_names);
        item.is_edited = true;
        Some(item.clone())
    }

    pub fn update_photo_file(&mut self, file_id: i64, path: &str) -> Vec<MessageItem> {
        let mut updated = Vec::new();
        for item in &mut self.messages {
            if let Some(photo) = item.photo.as_mut() {
                if photo.file_id == file_id {
                    photo.local_path = Some(path.to_owned());
                    photo.is_downloading_completed = true;
                    updated.push(item.clone());
                }
            }
        }
        updated
    }

    pub fn update_video_file(
        &mut self,
        file_id: i64,
        path: &str,
        completed: bool,
    ) -> Vec<MessageItem> {
        let is_downloading_active = !completed;
        self.update_video_download_state(file_id, Some(path), is_downloading_active, completed)
    }

    pub fn update_video_download_state(
        &mut self,
        file_id: i64,
        path: Option<&str>,
        is_downloading_active: bool,
        completed: bool,
    ) -> Vec<MessageItem> {
        let mut updated = Vec::new();
        for item in &mut self.messages {
            if let Some(video) = item.video.as_mut() {
                let mut touched = false;
                if video.thumbnail_file_id == Some(file_id) {
                    if let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) {
                        video.thumbnail_path = Some(path.to_owned());
                        touched = true;
                    }
                }
                if video.file_id == file_id {
                    if let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) {
                        video.local_path = Some(path.to_owned());
                    }
                    video.is_downloading_active = !completed && is_downloading_active;
                    video.is_downloading_completed = completed;
                    touched = true;
                }
                if touched {
                    updated.push(item.clone());
                }
            }
        }
        updated
    }

    pub fn update_reply_references(
        &mut self,
        target_chat_id: i64,
        target_message_id: i64,
        sender_name: &str,
        text: &str,
    ) -> Vec<MessageItem> {
        let mut updated = Vec::new();
        for item in &mut self.messages {
            let reply_chat = item.reply_to_chat_id.unwrap_or(item.chat_id);
            if item.reply_to_message_id == Some(target_message_id) && reply_chat == target_chat_id {
                item.reply_to_sender = Some(sender_name.to_owned());
                if !text.trim().is_empty() {
                    item.reply_to_text = Some(text.to_owned());
                }
                updated.push(item.clone());
            }
        }
        updated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_video_message_json(caption: &str, mime_type: &str) -> serde_json::Value {
        json!({
            "@type": "message",
            "id": 4201_i64,
            "chat_id": -1001234567890_i64,
            "sender_id": {
                "@type": "messageSenderUser",
                "user_id": 999_i64
            },
            "is_outgoing": false,
            "date": 1_764_600_000_i64,
            "is_edited": false,
            "content": {
                "@type": "messageVideo",
                "video": {
                    "duration": 135,
                    "width": 1920,
                    "height": 1080,
                    "mime_type": mime_type,
                    "supports_streaming": true,
                    "thumbnail": {
                        "file": {
                            "id": 701,
                            "local": {
                                "path": "/tmp/thumb_4201.jpg",
                                "is_downloading_completed": true
                            }
                        }
                    },
                    "video": {
                        "id": 702,
                        "local": {
                            "path": "",
                            "is_downloading_active": false,
                            "is_downloading_completed": false
                        }
                    }
                },
                "caption": {
                    "@type": "formattedText",
                    "text": caption
                }
            }
        })
    }

    #[test]
    fn parses_video_content_fields_and_thumbnail() {
        let content_json = &sample_video_message_json("", "video/quicktime")["content"];
        let parsed = parse_video_content(content_json).expect("video content should parse");

        assert_eq!(parsed.duration, 135);
        assert_eq!(parsed.width, 1920);
        assert_eq!(parsed.height, 1080);
        assert_eq!(parsed.mime_type, "video/quicktime");
        assert_eq!(parsed.file_id, 702);
        assert_eq!(parsed.thumbnail_file_id, Some(701));
        assert_eq!(parsed.thumbnail_path.as_deref(), Some("/tmp/thumb_4201.jpg"));
        assert_eq!(parsed.local_path, None);
        assert!(!parsed.is_downloading_active);
        assert!(!parsed.is_downloading_completed);
    }

    #[test]
    fn parses_message_video_with_caption() {
        let raw = sample_video_message_json("Gol allo scadere", "video/mp4");
        let message = MessageItem::from_tdlib_with_user_names(
            &raw,
            Some("Mister"),
            "Unknown",
            &HashMap::new(),
        )
        .expect("messageVideo should parse");

        assert_eq!(message.id, 4201);
        assert_eq!(message.chat_id, -1001234567890);
        assert_eq!(message.sender_name, "Mister");
        assert_eq!(message.caption.as_deref(), Some("Gol allo scadere"));
        assert_eq!(message.text, "Gol allo scadere");

        let video = message
            .video
            .as_ref()
            .expect("video attachment should be present");
        assert_eq!(video.duration, 135);
        assert_eq!(video.file_id, 702);
        assert!(!video.is_downloading_active);
        assert!(!video.is_downloading_completed);
    }

    #[test]
    fn updates_video_file_and_thumbnail_without_losing_caption() {
        let raw = sample_video_message_json("Clip allenamento", "video/mp4");
        let message = MessageItem::from_tdlib_with_user_names(
            &raw,
            None,
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageVideo should parse");

        let mut store = MessageStore::default();
        store.upsert(message);

        let updated_thumb = store.update_video_file(701, "/tmp/thumb_updated.jpg", true);
        assert_eq!(updated_thumb.len(), 1);
        assert_eq!(
            updated_thumb[0]
                .video
                .as_ref()
                .and_then(|v| v.thumbnail_path.as_deref()),
            Some("/tmp/thumb_updated.jpg")
        );

        let updated_video = store.update_video_file(702, "/tmp/clip_4201.mp4", true);
        assert_eq!(updated_video.len(), 1);
        let video = updated_video[0]
            .video
            .as_ref()
            .expect("video attachment should remain");
        assert_eq!(video.local_path.as_deref(), Some("/tmp/clip_4201.mp4"));
        assert!(!video.is_downloading_active);
        assert!(video.is_downloading_completed);
        assert_eq!(updated_video[0].caption.as_deref(), Some("Clip allenamento"));
    }

    #[test]
    fn parses_message_video_without_caption_using_video_label() {
        let raw = sample_video_message_json("", "video/mp4");
        let message = MessageItem::from_tdlib_with_user_names(
            &raw,
            Some("Mister"),
            "Unknown",
            &HashMap::new(),
        )
        .expect("messageVideo without caption should parse");

        assert_eq!(message.caption, None);
        assert_eq!(message.text, gettext("Video"));
        assert!(message.video.is_some());
    }

    #[test]
    fn updates_video_file_with_completed_false_keeps_flag_false() {
        let raw = sample_video_message_json("Analisi tattica", "video/mp4");
        let message = MessageItem::from_tdlib_with_user_names(
            &raw,
            None,
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageVideo should parse");

        let mut store = MessageStore::default();
        store.upsert(message);

        let updated = store.update_video_download_state(
            702,
            Some("/tmp/clip_4201.mp4.part"),
            true,
            false,
        );
        assert_eq!(updated.len(), 1);

        let video = updated[0]
            .video
            .as_ref()
            .expect("video attachment should remain");
        assert_eq!(
            video.local_path.as_deref(),
            Some("/tmp/clip_4201.mp4.part")
        );
        assert!(video.is_downloading_active);
        assert!(!video.is_downloading_completed);
        assert_eq!(updated[0].caption.as_deref(), Some("Analisi tattica"));
    }

    #[test]
    fn stopping_active_video_download_clears_active_flag_without_marking_completed() {
        let raw = sample_video_message_json("Clip annullata", "video/mp4");
        let message = MessageItem::from_tdlib_with_user_names(
            &raw,
            None,
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageVideo should parse");

        let mut store = MessageStore::default();
        store.upsert(message);

        store.update_video_download_state(702, Some("/tmp/clip_4201.mp4.part"), true, false);
        let stopped = store.update_video_download_state(702, None, false, false);

        assert_eq!(stopped.len(), 1);
        let video = stopped[0]
            .video
            .as_ref()
            .expect("video attachment should remain");
        assert!(!video.is_downloading_active);
        assert!(!video.is_downloading_completed);
        assert_eq!(
            video.local_path.as_deref(),
            Some("/tmp/clip_4201.mp4.part")
        );
    }

    #[test]
    fn parses_animated_emoji_message_from_emoji_or_sticker_fields() {
        let with_top_level_emoji = json!({
            "id": 5001,
            "chat_id": 42,
            "is_outgoing": true,
            "date": 1_700_000_000,
            "content": {
                "@type": "messageAnimatedEmoji",
                "emoji": "🔥",
                "animated_emoji": {
                    "@type": "animatedEmoji",
                    "sticker": null
                }
            }
        });
        let parsed = MessageItem::from_tdlib_with_user_names(
            &with_top_level_emoji,
            Some("Me"),
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageAnimatedEmoji should parse");
        assert_eq!(parsed.text, "🔥");
        assert!(!parsed.is_text);

        let with_sticker_emoji = json!({
            "id": 5002,
            "chat_id": 42,
            "is_outgoing": false,
            "date": 1_700_000_001,
            "content": {
                "@type": "messageAnimatedEmoji",
                "animated_emoji": {
                    "@type": "animatedEmoji",
                    "sticker": {
                        "@type": "sticker",
                        "emoji": "🫶"
                    }
                }
            }
        });
        let parsed_sticker = MessageItem::from_tdlib_with_user_names(
            &with_sticker_emoji,
            Some("Peer"),
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageAnimatedEmoji with sticker emoji should parse");
        assert_eq!(parsed_sticker.text, "🫶");

        let without_emoji = json!({
            "id": 5003,
            "chat_id": 42,
            "is_outgoing": false,
            "date": 1_700_000_002,
            "content": {
                "@type": "messageAnimatedEmoji"
            }
        });
        let parsed_fallback = MessageItem::from_tdlib_with_user_names(
            &without_emoji,
            Some("Peer"),
            "Fallback",
            &HashMap::new(),
        )
        .expect("messageAnimatedEmoji without emoji should fall back");
        assert_eq!(parsed_fallback.text, gettext("Emoji"));
    }
}