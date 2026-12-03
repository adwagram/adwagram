mod actions;
mod widget;

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::{Box as GtkBox, Button, Entry, Label};

use super::attachments::{AttachmentComposer, AttachmentSubmission};

pub(super) use self::actions::reset_composer;
pub(super) use self::widget::build_message_composer;

pub(super) type SendMessageHandler = Rc<dyn Fn(ComposerSubmission) -> bool>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ComposerMode {
    #[default]
    Normal,
    Reply(i64),
    Edit(i64),
}

#[derive(Clone, Debug)]
pub struct ComposerSubmission {
    pub text: String,
    pub mode: ComposerMode,
    pub attachment: Option<AttachmentSubmission>,
}

#[derive(Clone)]
pub(super) struct MessageComposer {
    pub(super) widget: GtkBox,
    pub(super) entry: Entry,
    pub(super) send_button: Button,
    pub(super) attachment_button: Button,
    pub(super) attachment_composer: AttachmentComposer,
    pub(super) mode: Rc<RefCell<ComposerMode>>,
    pub(super) saved_draft: Rc<RefCell<Option<String>>>,
    pub(super) context: GtkBox,
    pub(super) context_label: Label,
}