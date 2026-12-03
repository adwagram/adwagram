use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
    SearchEntry, SelectionMode,
};

use crate::i18n::gettext;
use crate::telegram::models::ChatItem;

#[allow(deprecated)]
pub(super) fn show_forward_dialog(
    parent: Option<gtk4::Window>,
    chats: Vec<ChatItem>,
    on_select: impl Fn(i64) + 'static,
) {
    let dialog = gtk4::Dialog::builder()
        .title(gettext("Forward to"))
        .modal(true)
        .default_width(360)
        .default_height(480)
        .build();
    if let Some(parent) = parent.as_ref() {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_button(&gettext("Cancel"), gtk4::ResponseType::Cancel);
    let forward_button = dialog.add_button(&gettext("Forward"), gtk4::ResponseType::Accept);
    forward_button.set_sensitive(false);
    let content = dialog.content_area();
    let search = SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search conversations...")));
    search.set_margin_top(8);
    search.set_margin_start(8);
    search.set_margin_end(8);
    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::Single);
    let empty_label = Label::new(Some(&gettext("No conversations found.")));
    empty_label.add_css_class("dim-label");
    list.set_placeholder(Some(&empty_label));
    let scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let body = GtkBox::new(Orientation::Vertical, 8);
    body.append(&search);
    body.append(&scroll);
    content.append(&body);

    let chats = Rc::new(chats);
    let refresh = {
        let chats = chats.clone();
        let list = list.clone();
        Rc::new(move |query: &str| {
            while let Some(row) = list.first_child() {
                list.remove(&row);
            }
            let query = query.trim().trim_start_matches('@').to_lowercase();
            for chat in chats
                .iter()
                .filter(|chat| query.is_empty() || chat.matches_search(&query))
            {
                let label_text = if chat.username.is_empty() {
                    chat.title.clone()
                } else {
                    format!(
                        "{} · @{}",
                        chat.title,
                        chat.username.trim_start_matches('@')
                    )
                };
                let label = Label::new(Some(&label_text));
                label.set_xalign(0.0);
                label.set_margin_top(8);
                label.set_margin_bottom(8);
                label.set_margin_start(12);
                label.set_margin_end(12);
                let row = ListBoxRow::new();
                row.set_widget_name(&chat.id.to_string());
                row.set_child(Some(&label));
                list.append(&row);
            }
        })
    };
    refresh("");
    let refresh_for_search = refresh.clone();
    search.connect_search_changed(move |entry| {
        refresh_for_search(&entry.text());
    });

    let on_select = Rc::new(on_select);
    let forward_button_for_selection = forward_button.clone();
    list.connect_row_selected(move |_, row| {
        forward_button_for_selection.set_sensitive(row.is_some());
    });
    let dialog_for_activate = dialog.clone();
    let on_select_for_activate = on_select.clone();
    list.connect_row_activated(move |_, row| {
        if let Ok(chat_id) = row.widget_name().parse::<i64>() {
            on_select_for_activate(chat_id);
            dialog_for_activate.close();
        }
    });
    let list_for_response = list.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk4::ResponseType::Accept {
            if let Some(row) = list_for_response.selected_row() {
                if let Ok(chat_id) = row.widget_name().parse::<i64>() {
                    on_select(chat_id);
                }
            }
        }
        dialog.close();
    });
    dialog.present();
}

#[allow(deprecated)]
pub(super) fn show_delete_dialog(parent: Option<gtk4::Window>, on_select: impl Fn(bool) + 'static) {
    let dialog = gtk4::Dialog::builder()
        .title(gettext("Delete message"))
        .modal(true)
        .default_width(360)
        .build();
    if let Some(parent) = parent.as_ref() {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_button(&gettext("Cancel"), gtk4::ResponseType::Cancel);
    dialog.connect_response(|dialog, _| dialog.close());

    let content = dialog.content_area();
    let description = Label::new(Some(&gettext(
        "Choose whether to delete this message only for you or for everyone.",
    )));
    description.set_wrap(true);
    description.set_margin_top(12);
    description.set_margin_start(12);
    description.set_margin_end(12);
    let actions = GtkBox::new(Orientation::Vertical, 8);
    actions.set_margin_top(12);
    actions.set_margin_bottom(12);
    actions.set_margin_start(12);
    actions.set_margin_end(12);
    let delete_for_me = Button::with_label(&gettext("Only for me"));
    let delete_for_everyone = Button::with_label(&gettext("For everyone"));
    delete_for_me.add_css_class("destructive-action");
    delete_for_everyone.add_css_class("destructive-action");
    actions.append(&delete_for_me);
    actions.append(&delete_for_everyone);
    content.append(&description);
    content.append(&actions);

    let dialog_for_me = dialog.clone();
    let dialog_for_everyone = dialog.clone();
    let on_select_for_me = Rc::new(on_select);
    let on_select_for_everyone = on_select_for_me.clone();
    delete_for_me.connect_clicked(move |_| {
        on_select_for_me(false);
        dialog_for_me.close();
    });
    delete_for_everyone.connect_clicked(move |_| {
        on_select_for_everyone(true);
        dialog_for_everyone.close();
    });
    dialog.present();
}