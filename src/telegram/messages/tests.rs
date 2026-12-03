#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use serde_json::json;
    use crate::i18n::gettext;
    use crate::telegram::messages::{MessageItem, MessageStore};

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
        let raw = sample_video_message_json("", "video/quicktime");
        let parsed = MessageItem::from_tdlib_with_user_names(
            &raw,
            Some("Mister"),
            "Unknown",
            &HashMap::new(),
        )
        .expect("video message should parse");
        let video = parsed.video.as_ref().expect("video attachment should parse");

        assert_eq!(video.duration, 135);
        assert_eq!(video.width, 1920);
        assert_eq!(video.height, 1080);
        assert_eq!(video.mime_type, "video/quicktime");
        assert_eq!(video.file_id, 702);
        assert_eq!(video.thumbnail_file_id, Some(701));
        assert_eq!(video.thumbnail_path.as_deref(), Some("/tmp/thumb_4201.jpg"));
        assert_eq!(video.local_path, None);
        assert!(!video.is_downloading_active);
        assert!(!video.is_downloading_completed);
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