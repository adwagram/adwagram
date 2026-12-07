use std::cell::RefCell;

use super::{MessageAction, MessageActionHandler};
use std::path::Path;
use std::rc::Rc;

use gtk4::gio;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, ContentFit, Image, Label, Orientation, Picture};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

use super::MessageRow;

const THUMB_SIZE: i32 = 64;

pub(super) struct DocumentWidgets {
    pub(super) container: GtkBox,
    pub(super) preview: Picture,
    pub(super) badge: GtkBox,
    pub(super) badge_icon: Image,
    pub(super) badge_label: Label,
    pub(super) title: Label,
    pub(super) meta: Label,
    pub(super) path: Rc<RefCell<Option<String>>>,
}

fn is_image_document(path_str: &str, mime_type: &str) -> bool {
    let ext_match = Path::new(path_str)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "heic" | "heif" | "gif" | "bmp"
            )
        });
    let mime_match = mime_type.to_ascii_lowercase().starts_with("image/");
    ext_match || mime_match
}

fn file_badge_label(file_name: &str, mime_type: &str) -> String {
    if let Some(ext) = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ext.to_ascii_uppercase();
    }
    if let Some((_, sub)) = mime_type.split_once('/') {
        let clean = sub.trim();
        if !clean.is_empty() {
            return clean.to_ascii_uppercase();
        }
    }
    gettext("FILE")
}

fn file_icon_name(file_name: &str, mime_type: &str) -> &'static str {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("txt" | "md" | "log" | "csv" | "json" | "xml" | "rs" | "py" | "c" | "h") => {
            "text-x-generic-symbolic"
        }
        Some("pdf" | "doc" | "docx" | "odt" | "rtf") => "x-office-document-symbolic",
        Some("zip" | "tar" | "gz" | "xz" | "7z" | "rar") => "package-x-generic-symbolic",
        Some("mp3" | "ogg" | "flac" | "wav") => "audio-x-generic-symbolic",
        Some("mp4" | "mkv" | "webm" | "mov" | "avi") => "video-x-generic-symbolic",
        _ if mime_type.to_ascii_lowercase().starts_with("text/") => "text-x-generic-symbolic",
        _ => "application-x-executable-symbolic",
    }
}

fn attach_open_click<W: IsA<gtk4::Widget>>(
    widget: &W,
    path_cell: &Rc<RefCell<Option<String>>>,
    message_cell: &Rc<RefCell<MessageItem>>,
    action_handler: &Option<MessageActionHandler>,
) {
    widget.set_cursor_from_name(Some("pointer"));
    let gesture = gtk4::GestureClick::new();
    let path_for_click = path_cell.clone();
    let message_for_click = message_cell.clone();
    let handler_for_click = action_handler.clone();
    gesture.connect_released(move |gesture, _, _, _| {
        gesture.set_state(gtk4::EventSequenceState::Claimed);
        if let Some(file_path) = path_for_click.borrow().clone() {
            let path_obj = Path::new(&file_path);
            if !path_obj.exists() {
                return;
            }
            let uri = gio::File::for_path(path_obj).uri();
            if let Err(err) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE)
            {
                eprintln!("Impossibile aprire il documento '{file_path}': {err}");
            }
            return;
        }
        if let Some(handler) = handler_for_click.as_ref() {
            handler(
                MessageAction::DownloadDocument,
                message_for_click.borrow().clone(),
            );
        }
    });
    widget.add_controller(gesture);
}

pub(super) fn build_document_widgets(
    message_cell: &Rc<RefCell<MessageItem>>,
    action_handler: Option<MessageActionHandler>,
) -> DocumentWidgets {
    let container = GtkBox::new(Orientation::Horizontal, 10);
    container.add_css_class("document-attachment");
    container.set_visible(false);

    let path_cell: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let preview_slot = GtkBox::new(Orientation::Horizontal, 0);
    preview_slot.set_size_request(THUMB_SIZE, THUMB_SIZE);
    preview_slot.set_halign(Align::Start);
    preview_slot.set_valign(Align::Center);
    preview_slot.set_hexpand(false);
    preview_slot.set_vexpand(false);

    let preview = Picture::new();
    preview.set_can_shrink(true);
    preview.set_content_fit(ContentFit::Cover);
    preview.set_size_request(THUMB_SIZE, THUMB_SIZE);
    preview.set_hexpand(false);
    preview.set_vexpand(false);
    preview.set_visible(false);
    attach_open_click(&preview, &path_cell, message_cell, &action_handler);

    let badge = GtkBox::new(Orientation::Vertical, 2);
    badge.add_css_class("document-preview-badge");
    badge.set_size_request(THUMB_SIZE, THUMB_SIZE);
    badge.set_halign(Align::Center);
    badge.set_valign(Align::Center);
    badge.set_hexpand(false);
    badge.set_vexpand(false);
    badge.set_visible(false);
    attach_open_click(&badge, &path_cell, message_cell, &action_handler);

    let badge_icon = Image::from_icon_name("text-x-generic-symbolic");
    badge_icon.set_pixel_size(22);
    badge_icon.set_halign(Align::Center);
    badge_icon.set_valign(Align::End);
    badge_icon.set_vexpand(true);

    let badge_label = Label::new(None);
    badge_label.add_css_class("caption");
    badge_label.add_css_class("heading");
    badge_label.set_halign(Align::Center);
    badge_label.set_valign(Align::Start);
    badge_label.set_vexpand(true);
    badge_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    badge_label.set_max_width_chars(6);

    badge.append(&badge_icon);
    badge.append(&badge_label);

    preview_slot.append(&preview);
    preview_slot.append(&badge);

    let text_column = GtkBox::new(Orientation::Vertical, 2);
    text_column.set_valign(Align::Center);
    text_column.set_hexpand(true);

    let title = Label::new(None);
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title.add_css_class("heading");

    let meta = Label::new(None);
    meta.set_xalign(0.0);
    meta.add_css_class("caption");

    text_column.append(&title);
    text_column.append(&meta);

    container.append(&preview_slot);
    container.append(&text_column);

    DocumentWidgets {
        container,
        preview,
        badge,
        badge_icon,
        badge_label,
        title,
        meta,
        path: path_cell,
    }
}

pub(super) fn update_document_display(row: &MessageRow, message: &MessageItem) {
    let Some(doc) = message.document.as_ref() else {
        row.document_container.set_visible(false);
        row.document_preview.set_paintable(None::<&gtk4::gdk::Paintable>);
        row.document_preview.set_visible(false);
        row.document_badge.set_visible(false);
        row.document_badge_label.set_text("");
        row.document_title.set_text("");
        row.document_meta.set_text("");
        *row.document_path.borrow_mut() = None;
        return;
    };

    row.document_title.set_text(&doc.file_name);

    let local_path_opt = doc
        .local_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).exists());

    let local_exists = local_path_opt.is_some();
    *row.document_path.borrow_mut() = local_path_opt.map(str::to_owned);

    let mut showed_image_preview = false;
    if let Some(path_str) = local_path_opt.filter(|p| is_image_document(p, &doc.mime_type)) {
        if let Ok(texture) = gtk4::gdk::Texture::from_filename(Path::new(path_str)) {
            row.document_preview.set_paintable(Some(&texture));
            row.document_preview.set_visible(true);
            row.document_badge.set_visible(false);
            showed_image_preview = true;
        }
    }

    if !showed_image_preview {
        row.document_preview.set_paintable(None::<&gtk4::gdk::Paintable>);
        row.document_preview.set_visible(false);
        row.document_badge_icon
            .set_icon_name(Some(file_icon_name(&doc.file_name, &doc.mime_type)));
        row.document_badge_label
            .set_text(&file_badge_label(&doc.file_name, &doc.mime_type));
        row.document_badge.set_visible(true);
    }

    let state_label = if local_exists || doc.is_downloading_completed {
        gettext("Downloaded")
    } else if doc.file_id > 0 {
        gettext("Document")
    } else {
        gettext("Document")
    };

    let meta_text = if doc.mime_type.is_empty() {
        state_label
    } else {
        format!("{} · {}", doc.mime_type, state_label)
    };
    row.document_meta.set_text(&meta_text);
    row.document_container.set_visible(true);
}