use super::telegram_error_message;
use crate::app::{
    accounts::account_username,
    history::{parse_history_request, should_retry_initial_history},
    media::set_photo_request_path,
    messaging::{build_message_request, notification_excerpt},
};
use crate::ui::window::{
    AttachmentKind, AttachmentSubmission, ComposerMode, ComposerSubmission,
};
use serde_json::json;

#[test]
fn notification_excerpt_trims_and_limits_message_content() {
    assert_eq!(notification_excerpt("  hello  "), "hello");
    let long_text = "a".repeat(181);
    assert_eq!(notification_excerpt(&long_text).chars().count(), 181);
    assert!(notification_excerpt(&long_text).ends_with('…'));
}

#[test]
fn builds_normal_reply_and_edit_requests_with_the_expected_tdlib_shapes() {
    let normal = build_message_request(
        7,
        &ComposerSubmission {
            text: "hello".to_owned(),
            mode: ComposerMode::Normal,
            attachment: None,
        },
    );
    assert_eq!(normal["@type"], "sendMessage");
    assert!(normal.get("reply_to_message_id").is_none());
    assert!(normal.get("reply_to").is_none());
    assert_eq!(
        normal.pointer("/input_message_content/text/text"),
        Some(&json!("hello"))
    );

    let reply = build_message_request(
        7,
        &ComposerSubmission {
            text: "answer".to_owned(),
            mode: ComposerMode::Reply(42),
            attachment: None,
        },
    );
    assert_eq!(reply.get("reply_to_message_id"), Some(&json!(42)));
    assert!(reply.get("reply_to").is_none());

    let mut photo = build_message_request(
        7,
        &ComposerSubmission {
            text: String::new(),
            mode: ComposerMode::Reply(42),
            attachment: Some(AttachmentSubmission {
                path: "/tmp/photo.png".to_owned(),
                kind: AttachmentKind::Photo,
                caption: "caption".to_owned(),
            }),
        },
    );
    assert_eq!(
        photo.pointer("/input_message_content/@type"),
        Some(&json!("inputMessagePhoto"))
    );
    assert_eq!(
        photo.pointer("/input_message_content/photo/@type"),
        Some(&json!("inputFileLocal"))
    );
    set_photo_request_path(
        &mut photo,
        std::path::Path::new("/cache/adwagram/outgoing/photo.jpg"),
    )
    .expect("replace photo path with the normalized JPEG");
    assert_eq!(
        photo.pointer("/input_message_content/photo/path"),
        Some(&json!("/cache/adwagram/outgoing/photo.jpg"))
    );
    assert_eq!(
        photo.pointer("/input_message_content/caption/text"),
        Some(&json!("caption"))
    );
    assert_eq!(photo.get("reply_to_message_id"), Some(&json!(42)));
    assert!(photo.get("reply_to").is_none());

    let document = build_message_request(
        7,
        &ComposerSubmission {
            text: String::new(),
            mode: ComposerMode::Normal,
            attachment: Some(AttachmentSubmission {
                path: "/tmp/document.pdf".to_owned(),
                kind: AttachmentKind::Document,
                caption: String::new(),
            }),
        },
    );
    assert_eq!(
        document.pointer("/input_message_content/@type"),
        Some(&json!("inputMessageDocument"))
    );
    assert_eq!(
        document.pointer("/input_message_content/document/path"),
        Some(&json!("/tmp/document.pdf"))
    );

    let edit = build_message_request(
        7,
        &ComposerSubmission {
            text: "edited".to_owned(),
            mode: ComposerMode::Edit(42),
            attachment: None,
        },
    );
    assert_eq!(edit["@type"], "editMessageText");
    assert_eq!(edit["message_id"], 42);
    assert_eq!(
        edit.pointer("/input_message_content/text/text"),
        Some(&json!("edited"))
    );
}

#[test]
fn reads_current_and_legacy_telegram_usernames() {
    assert_eq!(
        account_username(&json!({
            "usernames": {
                "active_usernames": ["active_name"],
                "editable_username": "editable_name"
            }
        }))
        .as_deref(),
        Some("active_name")
    );
    assert_eq!(
        account_username(&json!({
            "usernames": {
                "active_usernames": [],
                "editable_username": "editable_name"
            }
        }))
        .as_deref(),
        Some("editable_name")
    );
    assert_eq!(
        account_username(&json!({
            "usernames": {
                "active_usernames": [],
                "editable_username": ""
            },
            "username": "legacy_name"
        }))
        .as_deref(),
        Some("legacy_name")
    );
}

#[test]
fn explains_telegram_rejected_the_login_attempt() {
    assert_eq!(
        telegram_error_message(Some(406), "UPDATE_APP_TO_LOGIN"),
        "Telegram rejected this login attempt with UPDATE_APP_TO_LOGIN (406). It requires a client update before login can continue."
    );
}

#[test]
fn keeps_other_telegram_errors_in_their_existing_format() {
    assert_eq!(
        telegram_error_message(Some(400), "PHONE_NUMBER_INVALID"),
        "Telegram error 400: PHONE_NUMBER_INVALID"
    );
}

#[test]
fn parses_history_page_correlation_ids() {
    assert_eq!(
        parse_history_request("adwagram-history:42:3:8"),
        Some((42, 3, 8))
    );
    assert_eq!(parse_history_request("adwagram-history:42"), None);
    assert_eq!(parse_history_request("adwagram-history:bad:3:8"), None);
}

#[test]
fn retries_a_single_message_initial_history_only_once() {
    assert!(should_retry_initial_history(false, 1, false));
    assert!(!should_retry_initial_history(false, 1, true));
    assert!(!should_retry_initial_history(false, 2, false));
    assert!(!should_retry_initial_history(true, 1, false));
}