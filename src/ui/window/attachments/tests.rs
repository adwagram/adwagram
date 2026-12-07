use super::detection::{detect_attachment_kind, is_image_content_type};
use super::AttachmentKind;
use std::path::Path;

#[test]
fn identifies_image_content_types_for_photo_uploads() {
    assert!(is_image_content_type("image/png"));
    assert!(is_image_content_type("image/jpeg"));
    assert!(!is_image_content_type("application/pdf"));
    assert!(!is_image_content_type("text/plain"));
}

#[test]
fn detects_video_and_document_attachments() {
    assert_eq!(
        detect_attachment_kind("video/mp4", Path::new("/tmp/clip.mp4")),
        AttachmentKind::Video
    );
    assert_eq!(
        detect_attachment_kind("application/octet-stream", Path::new("/tmp/clip.mkv")),
        AttachmentKind::Video
    );
    assert_eq!(
        detect_attachment_kind("application/pdf", Path::new("/tmp/doc.pdf")),
        AttachmentKind::Document
    );
}
