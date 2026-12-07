mod detection;
mod widget;

#[cfg(test)]
mod tests;

pub(in crate::ui::window) use self::widget::{build_attachment_composer, AttachmentComposer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachmentKind {
    Photo,
    Video,
    Document,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttachmentSubmission {
    pub path: String,
    pub kind: AttachmentKind,
    pub caption: String,
}