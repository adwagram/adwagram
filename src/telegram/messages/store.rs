use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use super::parser::{format_service_text, MessageItem, MessageStatus};

#[derive(Default)]
pub struct MessageStore {
    messages: Vec<MessageItem>,
}

fn valid_existing_path(path: Option<&String>) -> Option<String> {
    path.map(String::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).exists())
        .map(str::to_owned)
}

impl MessageStore {
    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn upsert(&mut self, mut message: MessageItem) {
        if message
            .reply_to_text
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
        {
            if let Some(reply_id) = message.reply_to_message_id.filter(|&id| id > 0) {
                let reply_chat = message.reply_to_chat_id.unwrap_or(message.chat_id);
                if let Some(target) = self.get(reply_chat, reply_id) {
                    if message
                        .reply_to_sender
                        .as_deref()
                        .is_none_or(|s| s.trim().is_empty())
                        && !target.sender_name.trim().is_empty()
                    {
                        message.reply_to_sender = Some(target.sender_name.trim().to_owned());
                    }
                    let preview = target
                        .caption
                        .as_deref()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or(&target.text)
                        .trim();
                    if !preview.is_empty() {
                        message.reply_to_text = Some(preview.to_owned());
                    }
                }
            }
        }

        if let Some(existing) = self
            .messages
            .iter_mut()
            .find(|item| item.chat_id == message.chat_id && item.id == message.id)
        {
            let prev_photo_path = existing
                .photo
                .as_ref()
                .and_then(|p| valid_existing_path(p.local_path.as_ref()));
            if let (Some(prev_path), Some(new_photo)) = (prev_photo_path, message.photo.as_mut()) {
                let new_valid = valid_existing_path(new_photo.local_path.as_ref()).is_some();
                if !new_valid {
                    new_photo.local_path = Some(prev_path);
                    new_photo.is_downloading_completed = true;
                }
            }
            *existing = message;
        } else {
            self.messages.push(message);
        }
        self.messages.sort_by_key(|item| item.id);
    }

    pub fn replace(&mut self, chat_id: i64, old_id: i64, mut message: MessageItem) {
        let prev_photo_path = self
            .messages
            .iter()
            .find(|item| item.chat_id == chat_id && item.id == old_id)
            .and_then(|existing| existing.photo.as_ref())
            .and_then(|p| valid_existing_path(p.local_path.as_ref()));

        if let (Some(prev_path), Some(new_photo)) = (prev_photo_path, message.photo.as_mut()) {
            if valid_existing_path(new_photo.local_path.as_ref()).is_none() {
                new_photo.local_path = Some(prev_path);
                new_photo.is_downloading_completed = true;
            }
        }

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
        let prev_photo_path = item
            .photo
            .as_ref()
            .and_then(|p| valid_existing_path(p.local_path.as_ref()));
        item.apply_content(content, user_names);
        if let (Some(prev_path), Some(photo)) = (prev_photo_path, item.photo.as_mut()) {
            let current_valid = valid_existing_path(photo.local_path.as_ref()).is_some();
            if !current_valid {
                photo.local_path = Some(prev_path);
                photo.is_downloading_completed = true;
            }
        }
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
        let trimmed_sender = sender_name.trim();
        let trimmed_text = text.trim();

        for item in &mut self.messages {
            let reply_chat = item.reply_to_chat_id.unwrap_or(item.chat_id);
            if item.reply_to_message_id == Some(target_message_id) && reply_chat == target_chat_id {
                let mut changed = false;
                if !trimmed_sender.is_empty()
                    && item.reply_to_sender.as_deref() != Some(trimmed_sender)
                {
                    item.reply_to_sender = Some(trimmed_sender.to_owned());
                    changed = true;
                }
                if !trimmed_text.is_empty()
                    && item.reply_to_text.as_deref() != Some(trimmed_text)
                {
                    item.reply_to_text = Some(trimmed_text.to_owned());
                    changed = true;
                }
                if changed {
                    updated.push(item.clone());
                }
            }
        }
        updated
    }
}