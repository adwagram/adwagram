use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Entry, Label};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageItem;

use super::{ComposerMode, ComposerSubmission, MessageComposer, SendMessageHandler};

impl MessageComposer {
    pub(in crate::ui::window) fn reset_state(&self, sensitive: bool) {
        self.attachment_composer.clear();
        self.entry.set_text("");
        self.entry.set_sensitive(sensitive);
        self.send_button.set_sensitive(sensitive);
        self.attachment_button.set_sensitive(sensitive);
        reset_composer(
            &self.mode,
            &self.entry,
            &self.context,
            &self.context_label,
            &self.send_button,
            &self.saved_draft,
            false,
        );
    }

    pub(in crate::ui::window) fn begin_reply(&self, message: &MessageItem) {
        if matches!(*self.mode.borrow(), ComposerMode::Edit(_)) {
            reset_composer(
                &self.mode,
                &self.entry,
                &self.context,
                &self.context_label,
                &self.send_button,
                &self.saved_draft,
                true,
            );
        }
        self.attachment_button
            .set_sensitive(!self.attachment_composer.is_visible());
        *self.mode.borrow_mut() = ComposerMode::Reply(message.id);
        let excerpt = message
            .caption
            .as_deref()
            .unwrap_or(&message.text)
            .chars()
            .take(80)
            .collect::<String>();
        self.context_label.set_text(&gettext_format(
            "Replying to {sender}: {text}",
            &[("sender", &message.sender_name), ("text", &excerpt)],
        ));
        self.context.set_visible(true);
        self.entry.grab_focus();
    }

    pub(in crate::ui::window) fn begin_edit(&self, message: &MessageItem) {
        if !matches!(*self.mode.borrow(), ComposerMode::Edit(_)) {
            *self.saved_draft.borrow_mut() = Some(self.entry.text().to_string());
        }
        self.attachment_composer.clear();
        self.entry.set_sensitive(true);
        self.send_button.set_sensitive(true);
        self.attachment_button.set_sensitive(false);
        *self.mode.borrow_mut() = ComposerMode::Edit(message.id);
        self.entry.set_text(&message.text);
        self.context_label.set_text(&gettext_format(
            "Editing message {id}",
            &[("id", &message.id.to_string())],
        ));
        self.context.set_visible(true);
        self.entry.grab_focus();
    }
}

pub(in crate::ui::window) fn submit_message(
    entry: &Entry,
    mode: &Rc<RefCell<ComposerMode>>,
    context: &GtkBox,
    context_label: &Label,
    button: &Button,
    saved_draft: &Rc<RefCell<Option<String>>>,
    handler: &Rc<RefCell<Option<SendMessageHandler>>>,
) {
    let text = entry.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    let submission = ComposerSubmission {
        text,
        mode: *mode.borrow(),
        attachment: None,
    };
    let send = handler.borrow().clone();
    if send.is_some_and(|send| send(submission.clone())) {
        if matches!(submission.mode, ComposerMode::Edit(_)) {
            reset_composer(
                mode,
                entry,
                context,
                context_label,
                button,
                saved_draft,
                true,
            );
        } else {
            entry.set_text("");
            reset_composer(
                mode,
                entry,
                context,
                context_label,
                button,
                saved_draft,
                false,
            );
        }
        entry.grab_focus();
    }
}

pub(in crate::ui::window) fn reset_composer(
    mode: &Rc<RefCell<ComposerMode>>,
    entry: &Entry,
    context: &GtkBox,
    context_label: &Label,
    button: &Button,
    saved_draft: &Rc<RefCell<Option<String>>>,
    restore_draft: bool,
) {
    *mode.borrow_mut() = ComposerMode::Normal;
    context.set_visible(false);
    context_label.set_text("");
    button.set_icon_name("mail-send-symbolic");
    button.set_tooltip_text(Some(&gettext("Send")));
    entry.set_placeholder_text(Some(&gettext("Write a message...")));
    if restore_draft {
        if let Some(draft) = saved_draft.borrow_mut().take() {
            entry.set_text(&draft);
        }
    } else {
        saved_draft.borrow_mut().take();
    }
}

pub(in crate::ui::window) fn open_emoji_picker(entry: &Entry) {
    if !entry.is_sensitive() {
        return;
    }
    let Some(text) = entry
        .delegate()
        .and_then(|delegate| delegate.downcast::<gtk4::Text>().ok())
    else {
        return;
    };
    if !text.has_focus() {
        entry.grab_focus_without_selecting();
    }
    text.emit_insert_emoji();
}