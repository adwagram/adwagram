use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Entry, Label, Orientation};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::messages::MessageItem;

use super::attachments::{build_attachment_composer, AttachmentComposer, AttachmentSubmission};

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

pub(super) fn build_message_composer(
    send_on_enter: Rc<Cell<bool>>,
    send_message_handler: &Rc<RefCell<Option<SendMessageHandler>>>,
) -> MessageComposer {
    let input_box = GtkBox::new(Orientation::Horizontal, 8);
    input_box.set_margin_top(8);
    input_box.set_margin_bottom(8);
    input_box.set_margin_start(12);
    input_box.set_margin_end(12);

    let attachment_button = Button::builder()
        .icon_name("mail-attachment-symbolic")
        .tooltip_text(gettext("Attach a file"))
        .valign(gtk4::Align::Center)
        .build();
    attachment_button.add_css_class("flat");
    set_accessible_metadata(
        &attachment_button,
        &gettext("Attach a file"),
        &gettext("Choose a file to attach to this message"),
        false,
    );

    let message_entry = Entry::builder()
        .placeholder_text(gettext("Write a message..."))
        .hexpand(true)
        .valign(gtk4::Align::Center)
        .build();
    set_accessible_metadata(
        &message_entry,
        &gettext("Message text"),
        &gettext("Write a message to send in the selected conversation"),
        false,
    );

    let emoji_button = Button::builder()
        .icon_name("face-smile-symbolic")
        .tooltip_text(gettext("Insert emoji"))
        .focus_on_click(false)
        .valign(gtk4::Align::Center)
        .build();
    emoji_button.add_css_class("flat");
    set_accessible_metadata(
        &emoji_button,
        &gettext("Insert emoji"),
        &gettext("Open the emoji picker to insert an emoji at the cursor position"),
        true,
    );

    let send_button = Button::builder()
        .icon_name("mail-send-symbolic")
        .tooltip_text(gettext("Send"))
        .valign(gtk4::Align::Center)
        .build();
    send_button.add_css_class("suggested-action");
    send_button.add_css_class("circular");
    set_accessible_metadata(
        &send_button,
        &gettext("Send"),
        &gettext("Send the current message"),
        false,
    );

    message_entry.set_sensitive(false);
    send_button.set_sensitive(false);
    attachment_button.set_sensitive(false);
    message_entry
        .bind_property("sensitive", &emoji_button, "sensitive")
        .sync_create()
        .build();

    let entry_for_emoji = message_entry.clone();
    emoji_button.connect_clicked(move |_| {
        open_emoji_picker(&entry_for_emoji);
    });

    let composer_mode = Rc::new(RefCell::new(ComposerMode::Normal));
    let saved_draft = Rc::new(RefCell::new(None));

    let composer_context = GtkBox::new(Orientation::Horizontal, 8);
    composer_context.add_css_class("composer-context");
    composer_context.set_margin_top(6);
    composer_context.set_margin_start(12);
    composer_context.set_margin_end(12);
    let composer_context_label = Label::new(None);
    composer_context_label.set_xalign(0.0);
    composer_context_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    composer_context_label.set_hexpand(true);
    let cancel_context_button = Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(gettext("Cancel"))
        .build();
    cancel_context_button.add_css_class("flat");
    composer_context.append(&composer_context_label);
    composer_context.append(&cancel_context_button);
    composer_context.set_visible(false);

    let attachment_composer = build_attachment_composer(
        &composer_mode,
        &saved_draft,
        &composer_context,
        &composer_context_label,
        &message_entry,
        &send_button,
        &attachment_button,
        send_message_handler,
    );

    let handler_for_button = send_message_handler.clone();
    let entry_for_button = message_entry.clone();
    let mode_for_button = composer_mode.clone();
    let context_for_button = composer_context.clone();
    let context_label_for_button = composer_context_label.clone();
    let button_for_button = send_button.clone();
    let attach_button_for_button = attachment_button.clone();
    let draft_for_button = saved_draft.clone();
    let mode_for_button_state = composer_mode.clone();
    send_button.connect_clicked(move |_| {
        let was_editing = matches!(*mode_for_button_state.borrow(), ComposerMode::Edit(_));
        submit_message(
            &entry_for_button,
            &mode_for_button,
            &context_for_button,
            &context_label_for_button,
            &button_for_button,
            &draft_for_button,
            &handler_for_button,
        );
        if was_editing && !matches!(*mode_for_button_state.borrow(), ComposerMode::Edit(_)) {
            attach_button_for_button.set_sensitive(true);
        }
    });

    let handler_for_entry = send_message_handler.clone();
    let entry_for_activate = message_entry.clone();
    let mode_for_entry = composer_mode.clone();
    let context_for_entry = composer_context.clone();
    let context_label_for_entry = composer_context_label.clone();
    let button_for_entry = send_button.clone();
    let attach_button_for_entry = attachment_button.clone();
    let draft_for_entry = saved_draft.clone();
    let mode_for_entry_state = composer_mode.clone();
    message_entry.connect_activate(move |_| {
        if send_on_enter.get() {
            let was_editing = matches!(*mode_for_entry_state.borrow(), ComposerMode::Edit(_));
            submit_message(
                &entry_for_activate,
                &mode_for_entry,
                &context_for_entry,
                &context_label_for_entry,
                &button_for_entry,
                &draft_for_entry,
                &handler_for_entry,
            );
            if was_editing && !matches!(*mode_for_entry_state.borrow(), ComposerMode::Edit(_)) {
                attach_button_for_entry.set_sensitive(true);
            }
        }
    });

    let mode_for_cancel = composer_mode.clone();
    let entry_for_cancel = message_entry.clone();
    let context_for_cancel = composer_context.clone();
    let context_label_for_cancel = composer_context_label.clone();
    let button_for_cancel = send_button.clone();
    let attach_button_for_cancel = attachment_button.clone();
    let attachment_for_cancel = attachment_composer.clone();
    let draft_for_cancel = saved_draft.clone();
    cancel_context_button.connect_clicked(move |_| {
        let restore_draft = matches!(*mode_for_cancel.borrow(), ComposerMode::Edit(_));
        reset_composer(
            &mode_for_cancel,
            &entry_for_cancel,
            &context_for_cancel,
            &context_label_for_cancel,
            &button_for_cancel,
            &draft_for_cancel,
            restore_draft,
        );
        attach_button_for_cancel.set_sensitive(!attachment_for_cancel.is_visible());
    });

    input_box.append(&attachment_button);
    input_box.append(&message_entry);
    input_box.append(&emoji_button);
    input_box.append(&send_button);

    let widget = GtkBox::new(Orientation::Vertical, 0);
    widget.append(&attachment_composer.widget);
    widget.append(&composer_context);
    widget.append(&input_box);

    MessageComposer {
        widget,
        entry: message_entry,
        send_button,
        attachment_button,
        attachment_composer,
        mode: composer_mode,
        saved_draft,
        context: composer_context,
        context_label: composer_context_label,
    }
}

impl MessageComposer {
    pub(super) fn reset_state(&self, sensitive: bool) {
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

    pub(super) fn begin_reply(&self, message: &MessageItem) {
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

    pub(super) fn begin_edit(&self, message: &MessageItem) {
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

fn submit_message(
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

pub(super) fn reset_composer(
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

fn set_accessible_metadata(
    widget: &impl IsA<gtk4::Accessible>,
    label: &str,
    description: &str,
    has_popup: bool,
) {
    if has_popup {
        widget.update_property(&[
            gtk4::accessible::Property::Label(label),
            gtk4::accessible::Property::Description(description),
            gtk4::accessible::Property::HasPopup(true),
        ]);
    } else {
        widget.update_property(&[
            gtk4::accessible::Property::Label(label),
            gtk4::accessible::Property::Description(description),
        ]);
    }
}

fn open_emoji_picker(entry: &Entry) {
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