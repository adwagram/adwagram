use std::cell::RefCell;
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
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.set_halign(Align::Start);

    let picture = Picture::new();
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk4::ContentFit::Contain);
    picture.add_css_class("message-photo");

    let placeholder = Label::new(Some(&gettext("Loading photo...")));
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

pub(super) fn update_photo_display(row: &MessageRow, message: &MessageItem) {
    let Some(photo) = message.photo.as_ref() else {
        row.photo_container.set_visible(false);
        row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
        *row.photo_path.borrow_mut() = None;
        return;
    };
    row.photo_container.set_visible(true);

    let width = photo.width.max(1) as f64;
    let height = photo.height.max(1) as f64;
    let scale = 1.0_f64.min(340.0 / width).min(360.0 / height);
    row.photo.set_size_request(
        (width * scale).round() as i32,
        (height * scale).round() as i32,
    );

    let Some(path) = photo.local_path.as_deref().filter(|p| !p.is_empty()) else {
        row.photo.set_visible(false);
        row.photo_placeholder.set_text(&gettext("Loading photo..."));
        row.photo_placeholder.set_visible(true);
        *row.photo_path.borrow_mut() = None;
        return;
    };
    if row.photo_path.borrow().as_deref() == Some(path) {
        return;
    }

    match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => {
            row.photo.set_paintable(Some(&texture));
            row.photo.set_visible(true);
            row.photo_placeholder.set_visible(false);
            *row.photo_path.borrow_mut() = Some(path.to_owned());
        }
        Err(_) => {
            row.photo.set_paintable(None::<&gtk4::gdk::Paintable>);
            row.photo.set_visible(false);
            row.photo_placeholder
                .set_text(&gettext("Could not load photo"));
            row.photo_placeholder.set_visible(true);
            *row.photo_path.borrow_mut() = None;
            eprintln!("Could not decode a downloaded Telegram photo");
        }
    }
}