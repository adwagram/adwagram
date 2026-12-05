use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Label, Orientation, Picture};

use crate::i18n::gettext;
use crate::telegram::messages::MessageItem;

use super::message_list::MessageRow;

pub(super) struct PhotoWidgets {
    pub(super) container: GtkBox,
    pub(super) picture: Picture,
    pub(super) placeholder: Label,
    pub(super) path: Rc<RefCell<Option<String>>>,
}

pub(super) fn build_photo_widgets() -> PhotoWidgets {
    let container = GtkBox::new(Orientation::Vertical, 0);
    container.set_halign(Align::Start);
    container.set_valign(Align::Start);
    container.set_hexpand(false);
    container.set_vexpand(false);

    let picture = Picture::new();
    picture.set_can_shrink(true);
    picture.set_halign(Align::Start);
    picture.set_valign(Align::Start);
    picture.set_hexpand(false);
    picture.set_vexpand(false);
    picture.set_content_fit(gtk4::ContentFit::Fill);
    picture.add_css_class("message-photo");

    let placeholder = Label::new(Some(&gettext("Loading photo...")));
    placeholder.set_halign(Align::Start);
    placeholder.set_margin_top(4);
    placeholder.add_css_class("dim-label");
    placeholder.add_css_class("caption");

    container.append(&picture);
    container.append(&placeholder);

    PhotoWidgets {
        container,
        picture,
        placeholder,
        path: Rc::new(RefCell::new(None)),
    }
}

fn show_placeholder(row: &MessageRow, label: &str) {
    row.photo.set_size_request(-1, -1);
    row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
    row.photo.set_visible(false);
    row.photo_placeholder.set_text(label);
    row.photo_placeholder.set_visible(true);
    *row.photo_path.borrow_mut() = None;
}

fn keep_existing_photo_if_valid(row: &MessageRow) -> bool {
    let has_valid_row_photo = row
        .photo_path
        .borrow()
        .as_deref()
        .is_some_and(|existing| !existing.trim().is_empty() && Path::new(existing).exists())
        && row.photo.paintable().is_some();
    if has_valid_row_photo {
        row.photo.set_visible(true);
        row.photo_placeholder.set_visible(false);
        true
    } else {
        false
    }
}

pub(super) fn update_photo_display(row: &MessageRow, message: &MessageItem) {
    let Some(photo) = message.photo.as_ref() else {
        row.photo.set_size_request(-1, -1);
        row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
        row.photo_placeholder.set_visible(false);
        row.photo_container.set_visible(false);
        *row.photo_path.borrow_mut() = None;
        return;
    };

    row.photo_container.set_visible(true);

    let Some(path) = photo.local_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) else {
        if !keep_existing_photo_if_valid(row) {
            show_placeholder(row, &gettext("Loading photo..."));
        }
        return;
    };

    if !photo.is_downloading_completed || !Path::new(path).exists() {
        if !keep_existing_photo_if_valid(row) {
            show_placeholder(row, &gettext("Loading photo..."));
        }
        return;
    }

    if row.photo_path.borrow().as_deref() == Some(path) && row.photo.paintable().is_some() {
        row.photo.set_visible(true);
        row.photo_placeholder.set_visible(false);
        return;
    }

    match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => {
            let w = texture.intrinsic_width().max(1) as f64;
            let h = texture.intrinsic_height().max(1) as f64;
            let scale = 1.0_f64.min(340.0 / w).min(360.0 / h);
            row.photo.set_size_request(
                (w * scale).round().max(1.0) as i32,
                (h * scale).round().max(1.0) as i32,
            );
            row.photo.set_paintable(Some(&texture));
            row.photo.set_visible(true);
            row.photo_placeholder.set_visible(false);
            *row.photo_path.borrow_mut() = Some(path.to_owned());
            row.photo.queue_resize();
            row.photo_container.queue_resize();
            row.widget.queue_resize();
        }
        Err(error) => {
            show_placeholder(row, &gettext("Could not load photo"));
            eprintln!("Could not decode a downloaded Telegram photo ({path}): {error}");
        }
    }
}