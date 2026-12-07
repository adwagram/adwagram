use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Label, Orientation};
use libadwaita::Avatar;

use crate::app::accounts::load_avatar_texture;
use crate::telegram::models::ChatItem;

pub struct ChatRowWidgets {
    pub container: GtkBox,
    avatar: Avatar,
    title: Label,
    preview: Label,
    username: Label,
    unread_badge: Label,
}

pub fn build_chat_row_widgets() -> ChatRowWidgets {
    let container = GtkBox::new(Orientation::Horizontal, 12);
    container.set_margin_top(8);
    container.set_margin_bottom(8);
    container.set_margin_start(12);
    container.set_margin_end(12);

    let avatar = Avatar::new(40, None, true);

    let text_box = GtkBox::new(Orientation::Vertical, 2);
    text_box.set_hexpand(true);
    text_box.set_valign(Align::Center);

    let title = Label::new(None);
    title.set_xalign(0.0);
    title.add_css_class("heading");
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let preview = Label::new(None);
    preview.set_xalign(0.0);
    preview.add_css_class("dim-label");
    preview.add_css_class("caption");
    preview.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let username = Label::new(None);
    username.set_xalign(0.0);
    username.add_css_class("dim-label");
    username.add_css_class("caption");
    username.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    username.set_visible(false);

    text_box.append(&title);
    text_box.append(&preview);
    text_box.append(&username);

    let unread_badge = Label::new(None);
    unread_badge.add_css_class("unread-badge");
    unread_badge.add_css_class("numeric");
    unread_badge.add_css_class("caption");
    unread_badge.set_valign(Align::Center);

    container.append(&avatar);
    container.append(&text_box);
    container.append(&unread_badge);

    ChatRowWidgets {
        container,
        avatar,
        title,
        preview,
        username,
        unread_badge,
    }
}

impl ChatRowWidgets {
    pub fn from_container(container: &GtkBox) -> Option<Self> {
        let avatar = container.first_child()?.downcast::<Avatar>().ok()?;
        let text_box = avatar.next_sibling()?.downcast::<GtkBox>().ok()?;
        let unread_badge = text_box.next_sibling()?.downcast::<Label>().ok()?;
        let title = text_box.first_child()?.downcast::<Label>().ok()?;
        let preview = title.next_sibling()?.downcast::<Label>().ok()?;
        let username = preview.next_sibling()?.downcast::<Label>().ok()?;
        Some(Self {
            container: container.clone(),
            avatar,
            title,
            preview,
            username,
            unread_badge,
        })
    }

    pub fn update(&self, chat: &ChatItem) {
        self.avatar.set_text(Some(&chat.title));
        let avatar_texture = load_avatar_texture(chat.avatar_path.as_deref());
        self.avatar.set_custom_image(avatar_texture.as_ref());
        self.title.set_text(&chat.title);
        self.preview.set_text(&chat.last_message_preview);
        self.username
            .set_text(&format!("@{}", chat.username.trim_start_matches('@')));

        let unread_count = chat.unread_count.max(0);
        self.unread_badge
            .set_text(&format_unread_count(unread_count));
        self.unread_badge.set_visible(unread_count > 0);

        if chat.is_muted {
            self.unread_badge.add_css_class("muted");
        } else {
            self.unread_badge.remove_css_class("muted");
        }
    }

    pub fn set_username_match(&self, matches: bool) {
        self.username.set_visible(matches);
    }
}

pub struct ChatRow {
    pub id: i64,
    pub widget: gtk4::ListBoxRow,
    avatar: Avatar,
    title: Label,
    preview: Label,
    username: Label,
    unread_badge: Label,
}

pub fn install_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(include_str!("chat_row.css"));
    let display = gtk4::gdk::Display::default().expect("GTK display available during startup");
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub fn build_chat_row(chat: &ChatItem) -> ChatRow {
    let container = GtkBox::new(Orientation::Horizontal, 12);
    container.set_margin_top(8);
    container.set_margin_bottom(8);
    container.set_margin_start(12);
    container.set_margin_end(12);

    let avatar = Avatar::new(40, Some(&chat.title), true);

    let text_box = GtkBox::new(Orientation::Vertical, 2);
    text_box.set_hexpand(true);
    text_box.set_valign(Align::Center);

    let title = Label::new(Some(&chat.title));
    title.set_xalign(0.0);
    title.add_css_class("heading");
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let preview = Label::new(Some(&chat.last_message_preview));
    preview.set_xalign(0.0);
    preview.add_css_class("dim-label");
    preview.add_css_class("caption");
    preview.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let username = Label::new(None);
    username.set_xalign(0.0);
    username.add_css_class("dim-label");
    username.add_css_class("caption");
    username.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    username.set_visible(false);

    text_box.append(&title);
    text_box.append(&preview);
    text_box.append(&username);

    let unread_badge = Label::new(None);
    unread_badge.add_css_class("unread-badge");
    unread_badge.add_css_class("numeric");
    unread_badge.add_css_class("caption");
    unread_badge.set_valign(Align::Center);

    container.append(&avatar);
    container.append(&text_box);
    container.append(&unread_badge);

    let widget = gtk4::ListBoxRow::new();
    widget.set_child(Some(&container));

    let chat_row = ChatRow {
        id: chat.id,
        widget,
        avatar,
        title,
        preview,
        username,
        unread_badge,
    };
    chat_row.update(chat);
    chat_row
}

impl ChatRow {
    pub fn update(&self, chat: &ChatItem) {
        self.avatar.set_text(Some(&chat.title));
        let avatar_texture = load_avatar_texture(chat.avatar_path.as_deref());
        self.avatar.set_custom_image(avatar_texture.as_ref());
        self.title.set_text(&chat.title);
        self.preview.set_text(&chat.last_message_preview);
        self.username
            .set_text(&format!("@{}", chat.username.trim_start_matches('@')));

        let unread_count = chat.unread_count.max(0);
        self.unread_badge
            .set_text(&format_unread_count(unread_count));
        self.unread_badge.set_visible(unread_count > 0);

        if chat.is_muted {
            self.unread_badge.add_css_class("muted");
        } else {
            self.unread_badge.remove_css_class("muted");
        }
    }

    pub fn set_username_match(&self, matches: bool) {
        self.username.set_visible(matches);
    }

    pub fn title(&self) -> String {
        self.title.text().to_string()
    }
}

pub(super) fn format_unread_count(count: i32) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

