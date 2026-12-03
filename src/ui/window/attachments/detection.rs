use std::path::Path;

use gtk4::gio;

use super::AttachmentKind;

pub(super) fn is_image_content_type(content_type: &str) -> bool {
    gio::content_type_get_mime_type(content_type)
        .is_some_and(|mime_type| mime_type.starts_with("image/"))
}

pub(super) fn is_video_content_type(content_type: &str) -> bool {
    gio::content_type_get_mime_type(content_type)
        .is_some_and(|mime_type| mime_type.starts_with("video/"))
}

pub(super) fn detect_attachment_kind(content_type: &str, path: &Path) -> AttachmentKind {
    if is_image_content_type(content_type) {
        return AttachmentKind::Photo;
    }
    if is_video_content_type(content_type) {
        return AttachmentKind::Video;
    }
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v") => AttachmentKind::Video,
        _ => AttachmentKind::Document,
    }
}

#[cfg(test)]
mod tests {
    use super::{detect_attachment_kind, is_image_content_type, AttachmentKind};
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
}