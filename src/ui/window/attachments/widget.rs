use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gio, Box as GtkBox, Button, CheckButton, Entry, Label, Orientation, Picture};

use crate::i18n::gettext;

use super::super::composer::{reset_composer, ComposerMode, ComposerSubmission, SendMessageHandler};
use super::detection::detect_attachment_kind_for_file;
use super::{AttachmentKind, AttachmentSubmission};

#[derive(Clone)]
pub(in crate::ui::window) struct AttachmentComposer {
    pub(in crate::ui::window) widget: GtkBox,
    pending: Rc<RefCell<Option<AttachmentSubmission>>>,
    picture: Picture,
    filename: Label,
    caption_entry: Entry,
}

pub(in crate::ui::window) fn build_attachment_composer(
    composer_mode: &Rc<RefCell<ComposerMode>>,
    saved_draft: &Rc<RefCell<Option<String>>>,
    composer_context: &GtkBox,
    composer_context_label: &Label,
    message_entry: &Entry,
    send_button: &Button,
    attachment_button: &Button,
    send_message_handler: &Rc<RefCell<Option<SendMessageHandler>>>,
) -> AttachmentComposer {
    let pending_attachment = Rc::new(RefCell::new(None::<AttachmentSubmission>));

    let attachment_preview = GtkBox::new(Orientation::Vertical, 8);
    attachment_preview.add_css_class("composer-context");
    attachment_preview.set_margin_top(6);
    attachment_preview.set_margin_start(12);
    attachment_preview.set_margin_end(12);

    let attachment_summary = GtkBox::new(Orientation::Horizontal, 8);
    let attachment_picture = Picture::new();
    attachment_picture.set_can_shrink(true);
    attachment_picture.set_content_fit(gtk4::ContentFit::Contain);
    attachment_picture.set_size_request(96, 72);
    attachment_picture.set_visible(false);

    let attachment_filename = Label::new(None);
    attachment_filename.set_xalign(0.0);
    attachment_filename.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    attachment_filename.set_hexpand(true);

    attachment_summary.append(&attachment_picture);
    attachment_summary.append(&attachment_filename);
    attachment_preview.append(&attachment_summary);

    let attachment_options = GtkBox::new(Orientation::Horizontal, 12);
    let photo_option = CheckButton::with_label(&gettext("Send as photo"));
    let video_option = CheckButton::builder()
        .label(gettext("Send as video"))
        .group(&photo_option)
        .build();
    let document_option = CheckButton::builder()
        .label(gettext("Send as document"))
        .group(&photo_option)
        .build();
    attachment_options.append(&photo_option);
    attachment_options.append(&video_option);
    attachment_options.append(&document_option);
    attachment_preview.append(&attachment_options);

    let caption_entry = Entry::builder()
        .placeholder_text(gettext("Add a caption (optional)"))
        .hexpand(true)
        .build();
    attachment_preview.append(&caption_entry);

    let attachment_actions = GtkBox::new(Orientation::Horizontal, 8);
    attachment_actions.set_halign(gtk4::Align::End);
    let cancel_attachment_button = Button::with_label(&gettext("Cancel"));
    let attachment_send_button = Button::with_label(&gettext("Send"));
    attachment_send_button.add_css_class("suggested-action");
    attachment_actions.append(&cancel_attachment_button);
    attachment_actions.append(&attachment_send_button);
    attachment_preview.append(&attachment_actions);
    attachment_preview.set_visible(false);

    let pending_for_photo = pending_attachment.clone();
    photo_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_photo.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Photo;
            }
        }
    });

    let pending_for_video = pending_attachment.clone();
    video_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_video.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Video;
            }
        }
    });

    let pending_for_document = pending_attachment.clone();
    document_option.connect_toggled(move |option| {
        if option.is_active() {
            if let Some(attachment) = pending_for_document.borrow_mut().as_mut() {
                attachment.kind = AttachmentKind::Document;
            }
        }
    });

    let composer = AttachmentComposer {
        widget: attachment_preview.clone(),
        pending: pending_attachment.clone(),
        picture: attachment_picture.clone(),
        filename: attachment_filename.clone(),
        caption_entry: caption_entry.clone(),
    };

    let composer_for_picker = composer.clone();
    let mode_for_picker = composer_mode.clone();
    let entry_for_picker = message_entry.clone();
    let send_for_picker = send_button.clone();
    let attach_for_picker = attachment_button.clone();
    attachment_button.connect_clicked(move |button| {
        if matches!(*mode_for_picker.borrow(), ComposerMode::Edit(_)) {
            return;
        }
        let dialog = build_attachment_file_dialog();
        let parent = button
            .root()
            .and_then(|root| root.downcast::<gtk4::Window>().ok());
        let composer = composer_for_picker.clone();
        let photo_option = photo_option.clone();
        let video_option = video_option.clone();
        let document_option = document_option.clone();
        let entry = entry_for_picker.clone();
        let send = send_for_picker.clone();
        let attach = attach_for_picker.clone();

        dialog.open(
            parent.as_ref(),
            None::<&gio::Cancellable>,
            move |result| match result {
                Ok(file) => {
                    let Some(path) = file.path() else {
                        eprintln!("Selected attachment has no local filesystem path");
                        return;
                    };
                    let Some(path_string) = path.to_str() else {
                        eprintln!("Selected attachment path is not valid UTF-8");
                        return;
                    };
                    let kind = detect_attachment_kind_for_file(&file, path.as_path());
                    let is_image = kind == AttachmentKind::Photo;
                    let is_video = kind == AttachmentKind::Video;
                    let filename = file
                        .basename()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());

                    *composer.pending.borrow_mut() = Some(AttachmentSubmission {
                        path: path_string.to_owned(),
                        kind,
                        caption: String::new(),
                    });
                    composer.filename.set_text(&filename);
                    composer
                        .picture
                        .set_filename(if is_image { Some(path.as_path()) } else { None });
                    if is_image {
                        if let Ok(texture) = gtk4::gdk::Texture::from_filename(path.as_path()) {
                            composer.picture.set_paintable(Some(&texture));
                        } else {
                            composer.picture.set_filename(Some(path.as_path()));
                        }
                        composer.picture.set_visible(true);
                    } else {
                        composer.picture.set_paintable(None::<&gtk4::gdk::Paintable>);
                        composer.picture.set_visible(false);
                    }
                    photo_option.set_sensitive(is_image);
                    video_option.set_sensitive(is_video);
                    document_option.set_sensitive(true);
                    photo_option.set_active(is_image);
                    video_option.set_active(is_video);
                    document_option.set_active(!is_image && !is_video);
                    composer.caption_entry.set_text("");
                    composer.widget.set_visible(true);
                    composer.caption_entry.grab_focus();
                    entry.set_sensitive(false);
                    send.set_sensitive(false);
                    attach.set_sensitive(false);
                }
                Err(error) if error.matches(gio::IOErrorEnum::Cancelled) => {}
                Err(error) => eprintln!("Could not open attachment picker: {error}"),
            },
        );
    });

    let composer_for_cancel = composer.clone();
    let entry_for_cancel = message_entry.clone();
    let send_for_cancel = send_button.clone();
    let attach_for_cancel = attachment_button.clone();
    cancel_attachment_button.connect_clicked(move |_| {
        composer_for_cancel.clear();
        entry_for_cancel.set_sensitive(true);
        send_for_cancel.set_sensitive(true);
        attach_for_cancel.set_sensitive(true);
    });

    let composer_for_send = composer.clone();
    let mode_for_send = composer_mode.clone();
    let handler_for_send = send_message_handler.clone();
    let entry_for_send = message_entry.clone();
    let context_for_send = composer_context.clone();
    let context_label_for_send = composer_context_label.clone();
    let button_for_send = send_button.clone();
    let draft_for_send = saved_draft.clone();
    let attach_for_send = attachment_button.clone();
    attachment_send_button.connect_clicked(move |_| {
        let Some(mut attachment) = composer_for_send.pending.borrow().clone() else {
            return;
        };
        if matches!(*mode_for_send.borrow(), ComposerMode::Edit(_)) {
            return;
        }
        attachment.caption = composer_for_send.caption_entry.text().to_string();
        let submission = ComposerSubmission {
            text: String::new(),
            mode: *mode_for_send.borrow(),
            attachment: Some(attachment),
        };
        let send = handler_for_send.borrow().clone();
        if send.is_some_and(|send| send(submission)) {
            composer_for_send.clear();
            entry_for_send.set_sensitive(true);
            button_for_send.set_sensitive(true);
            attach_for_send.set_sensitive(true);
            reset_composer(
                &mode_for_send,
                &entry_for_send,
                &context_for_send,
                &context_label_for_send,
                &button_for_send,
                &draft_for_send,
                false,
            );
        }
    });

    let send_button_for_caption = attachment_send_button.clone();
    caption_entry.connect_activate(move |_| {
        send_button_for_caption.emit_clicked();
    });

    composer
}

impl AttachmentComposer {
    pub(in crate::ui::window) fn clear(&self) {
        self.pending.borrow_mut().take();
        self.widget.set_visible(false);
        self.picture.set_paintable(None::<&gtk4::gdk::Paintable>);
        self.picture.set_filename(None::<&Path>);
        self.picture.set_visible(false);
        self.filename.set_text("");
        self.caption_entry.set_text("");
    }

    pub(in crate::ui::window) fn is_visible(&self) -> bool {
        self.widget.is_visible()
    }
}

fn build_attachment_file_dialog() -> gtk4::FileDialog {
    let all_filter = gtk4::FileFilter::new();
    all_filter.set_name(Some(&gettext("All files")));
    all_filter.add_pattern("*");

    let media_filter = gtk4::FileFilter::new();
    media_filter.set_name(Some(&gettext("Photos and videos")));
    media_filter.add_mime_type("image/*");
    media_filter.add_mime_type("video/*");

    let video_filter = gtk4::FileFilter::new();
    video_filter.set_name(Some(&gettext("Videos")));
    for mime in [
        "video/mp4",
        "video/quicktime",
        "video/x-matroska",
        "video/webm",
        "video/x-msvideo",
    ] {
        video_filter.add_mime_type(mime);
    }
    for pattern in ["*.mp4", "*.mov", "*.mkv", "*.webm", "*.avi"] {
        video_filter.add_pattern(pattern);
    }

    let filters = gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&media_filter);
    filters.append(&video_filter);
    filters.append(&all_filter);

    gtk4::FileDialog::builder()
        .title(gettext("Select a file to send"))
        .accept_label(gettext("Attach"))
        .filters(&filters)
        .default_filter(&media_filter)
        .build()
}