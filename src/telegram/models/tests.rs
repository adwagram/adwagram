#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::telegram::models::ChatStore;

    #[test]
    fn keeps_only_main_list_chats_and_sorts_by_order_then_id() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 20,
                "title": "Pinned",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10,
                    "is_pinned": true
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 21,
                "title": "Same order",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10,
                    "is_pinned": false
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 30,
                "title": "Archived",
                "positions": [{
                    "list": {"@type": "chatListArchive"},
                    "order": 100,
                    "is_pinned": false
                }]
            }
        }));

        let chats = store.ordered_chats();
        assert_eq!(
            chats.iter().map(|chat| chat.id).collect::<Vec<_>>(),
            vec![21, 20]
        );
        assert!(chats[1].is_pinned);
    }

    #[test]
    fn applies_title_position_and_unread_updates() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 45,
                "title": "Before",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 5,
                    "is_pinned": false
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateChatTitle",
            "chat_id": 45,
            "title": "Renamed"
        }));
        store.apply_update(&json!({
            "@type": "updateChatPosition",
            "chat_id": 45,
            "position": {
                "list": {"@type": "chatListMain"},
                "order": 50,
                "is_pinned": true
            }
        }));
        store.apply_update(&json!({
            "@type": "updateChatReadInbox",
            "chat_id": 45,
            "last_read_inbox_message_id": 15,
            "unread_count": 7
        }));
        store.apply_update(&json!({
            "@type": "updateChatReadOutbox",
            "chat_id": 45,
            "last_read_outbox_message_id": 19
        }));

        let chat = &store.ordered_chats()[0];
        assert_eq!(chat.title, "Renamed");
        assert_eq!(chat.order, 50);
        assert_eq!(chat.unread_count, 7);
        assert_eq!(chat.last_read_inbox_message_id, 15);
        assert_eq!(chat.last_read_outbox_message_id, 19);
        assert!(chat.is_pinned);
    }

    #[test]
    fn tracks_notification_mute_state_and_local_chat_avatar() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 5,
                "title": "Conversation",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10
                }],
                "notification_settings": {"mute_for": 0},
                "photo": {
                    "small": {
                        "local": {"path": "/tmp/avatar.png"}
                    }
                }
            }
        }));

        let chat = store.get(5).expect("chat should be present");
        assert!(!chat.is_muted);
        assert_eq!(chat.avatar_path.as_deref(), Some("/tmp/avatar.png"));

        store.apply_update(&json!({
            "@type": "updateChatNotificationSettings",
            "chat_id": 5,
            "notification_settings": {"mute_for": 60}
        }));
        assert!(store.get(5).unwrap().is_muted);

        store.apply_update(&json!({
            "@type": "updateChatNotificationSettings",
            "chat_id": 5,
            "notification_settings": {"mute_for": 0}
        }));
        assert!(!store.get(5).unwrap().is_muted);
    }

    #[test]
    fn updates_and_clears_the_preview_for_edited_or_deleted_last_message() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 90,
                "title": "Preview chat",
                "last_message": {
                    "id": 30,
                    "content": {
                        "@type": "messageText",
                        "text": {"text": "Before edit"}
                    }
                },
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10
                }]
            }
        }));

        assert!(store.update_last_message_content(
            90,
            30,
            &json!({
                "@type": "messageText",
                "text": {"text": "After edit"}
            })
        ));
        assert_eq!(
            store.get(90).expect("chat exists").last_message_preview,
            "After edit"
        );
        assert!(!store.clear_last_message_if_deleted(90, &[29]));
        assert!(store.clear_last_message_if_deleted(90, &[30]));
        let chat = store.get(90).expect("chat exists");
        assert_eq!(chat.last_message_id, None);
        assert_eq!(chat.last_message_preview, "No messages yet");
    }

    #[test]
    fn parses_chat_order_from_numeric_strings() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 76,
                "title": "String order",
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": "42",
                    "is_pinned": false
                }]
            }
        }));

        assert_eq!(store.ordered_chats()[0].order, 42);
    }

    #[test]
    fn hydrates_chat_from_get_chat_response() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "chat",
            "id": 75,
            "title": "Hydrated chat",
            "positions": [{
                "list": {"@type": "chatListMain"},
                "order": 12,
                "is_pinned": false
            }]
        }));

        let chats = store.ordered_chats();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].id, 75);
        assert_eq!(chats[0].title, "Hydrated chat");
    }

    #[test]
    fn uses_get_chats_order_when_initial_position_is_missing() {
        let mut store = ChatStore::default();
        assert!(store.apply_initial_chat_snapshot(
            &json!({
                "@type": "chat",
                "id": 77,
                "title": "Snapshot chat"
            }),
            3
        ));

        let chats = store.ordered_chats();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].order, 3);

        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 77,
                "title": "Updated snapshot chat"
            }
        }));
        assert_eq!(store.ordered_chats()[0].order, 3);
    }

    #[test]
    fn extracts_message_text_and_media_previews() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 60,
                "title": "Messages",
                "last_message": {
                    "content": {
                        "@type": "messageText",
                        "text": {"text": "Hello   AdwaGram"}
                    }
                },
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 1,
                    "is_pinned": false
                }]
            }
        }));
        assert_eq!(
            store.ordered_chats()[0].last_message_preview,
            "Hello AdwaGram"
        );

        store.apply_update(&json!({
            "@type": "updateChatLastMessage",
            "chat_id": 60,
            "last_message": {
                "content": {"@type": "messageSticker"}
            },
            "positions": []
        }));
        assert_eq!(store.ordered_chats()[0].last_message_preview, "Sticker");

        store.apply_update(&json!({
            "@type": "updateChatLastMessage",
            "chat_id": 60,
            "last_message": {
                "content": {
                    "@type": "messageChatAddMembers",
                    "member_user_ids": [7]
                }
            },
            "positions": []
        }));
        assert_eq!(
            store.ordered_chats()[0].last_message_preview,
            "Members were added to the chat"
        );
    }

    #[test]
    fn applies_private_user_updates_and_matches_normalized_username() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 61,
                "title": "Mario Rossi",
                "type": {"@type": "chatTypePrivate", "user_id": 88},
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 10,
                    "is_pinned": false
                }]
            }
        }));
        store.apply_update(&json!({
            "@type": "updateUser",
            "user": {
                "id": 88,
                "first_name": "Mario",
                "last_name": "Rossi",
                "usernames": {"active_usernames": ["mario_rossi"]}
            }
        }));

        let chat = store.get(61).expect("private chat should exist");
        assert_eq!(chat.first_name, "Mario");
        assert_eq!(chat.last_name, "Rossi");
        assert_eq!(chat.username, "mario_rossi");
        assert!(chat.matches_search("ROSSI"));
        assert!(chat.matches_search("@mario_rossi"));
        assert!(chat.username_matches_search("@MARIO"));
    }

    #[test]
    fn caches_user_updates_received_before_the_private_chat() {
        let mut store = ChatStore::default();
        store.apply_update(&json!({
            "@type": "updateUser",
            "user": {
                "id": 89,
                "first_name": "Ada",
                "last_name": "Lovelace",
                "username": "@ada_l"
            }
        }));
        store.apply_update(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 62,
                "title": "Ada Lovelace",
                "type": {"@type": "chatTypePrivate", "user_id": 89},
                "positions": [{
                    "list": {"@type": "chatListMain"},
                    "order": 9,
                    "is_pinned": false
                }]
            }
        }));

        let chat = store.get(62).expect("private chat should exist");
        assert_eq!(chat.username, "ada_l");
        assert!(chat.matches_search("Ada Lovelace"));
    }
}
