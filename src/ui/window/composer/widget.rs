use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Entry, Label, Orientation};

use crate::i18n::gettext;

use super::super::attachments::{build_attachment_composer, AttachmentComposer};
use super::actions::{open_emoji_picker, reset_composer, submit_message};
use super::{ComposerMode, MessageComposer, SendMessageHandler};

pub(in crate::ui::window) fn build_message_composer(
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

    let attachment_composer: AttachmentComposer = build_attachment_composer(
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