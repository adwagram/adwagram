use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gdk::Texture;
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Label, ListBox, ListBoxRow, MenuButton, Orientation, Popover,
    SelectionMode,
};
use libadwaita::Avatar;

use crate::i18n::gettext;

type AccountSelectHandler = Rc<dyn Fn(String)>;
type AddAccountHandler = Rc<dyn Fn()>;

#[derive(Clone, Debug, PartialEq)]
pub struct AccountMenuItem {
    pub id: String,
    pub full_name: String,
    pub username: Option<String>,
    pub phone_number: Option<String>,
    pub avatar: Option<Texture>,
    pub is_active: bool,
    pub is_logging_out: bool,
}

#[derive(Clone)]
pub(super) struct AccountSwitcher {
    pub(super) widget: MenuButton,
    button_avatar: Avatar,
    popover: Popover,
    list_box: ListBox,
    items: Rc<RefCell<Vec<AccountMenuItem>>>,
    on_select: Rc<RefCell<Option<AccountSelectHandler>>>,
    on_add_account: Rc<RefCell<Option<AddAccountHandler>>>,
}

pub(super) fn build_account_switcher() -> AccountSwitcher {
    let list_box = ListBox::new();
    list_box.set_selection_mode(SelectionMode::None);
    list_box.add_css_class("boxed-list");

    let add_button = Button::builder()
        .label(gettext("Add account"))
        .action_name("app.add-account")
        .margin_top(6)
        .build();

    let content = GtkBox::new(Orientation::Vertical, 6);
    content.set_margin_top(8);
    content.set_margin_bottom(8);
    content.set_margin_start(8);
    content.set_margin_end(8);
    content.append(&list_box);
    content.append(&add_button);

    let popover = Popover::builder().child(&content).build();

    let button_avatar = Avatar::new(28, None, true);
    let button = MenuButton::builder()
        .child(&button_avatar)
        .tooltip_text(gettext("Switch account"))
        .popover(&popover)
        .build();
    button.add_css_class("circular");

    let items: Rc<RefCell<Vec<AccountMenuItem>>> = Rc::new(RefCell::new(Vec::new()));
    let on_select: Rc<RefCell<Option<AccountSelectHandler>>> = Rc::new(RefCell::new(None));
    let on_add_account: Rc<RefCell<Option<AddAccountHandler>>> = Rc::new(RefCell::new(None));

    let items_for_activate = items.clone();
    let on_select_for_activate = on_select.clone();
    let popover_for_activate = popover.clone();
    list_box.connect_row_activated(move |_, row| {
        let idx = row.index();
        if idx < 0 {
            return;
        }
        let selected_id = items_for_activate
            .borrow()
            .get(idx as usize)
            .filter(|item| !item.is_logging_out && !item.is_active)
            .map(|item| item.id.clone());
        if let Some(account_id) = selected_id {
            popover_for_activate.popdown();
            if let Some(cb) = on_select_for_activate.borrow().as_ref() {
                cb(account_id.clone());
            }
            if let Some(action_group) = popover_for_activate
                .activate_action("app.switch-account", Some(&account_id.to_variant()))
                .ok()
            {
                let _ = action_group;
            }
        }
    });

    let on_add_for_click = on_add_account.clone();
    let popover_for_add = popover.clone();
    add_button.connect_clicked(move |_| {
        popover_for_add.popdown();
        if let Some(cb) = on_add_for_click.borrow().as_ref() {
            cb();
        }
    });

    AccountSwitcher {
        widget: button,
        button_avatar,
        popover,
        list_box,
        items,
        on_select,
        on_add_account,
    }
}

fn account_display_text(item: &AccountMenuItem) -> String {
    let full_name = item.full_name.trim();
    if !full_name.is_empty() {
        return full_name.to_owned();
    }
    if let Some(username) = item
        .username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        return username.trim_start_matches('@').to_owned();
    }
    if let Some(phone) = item
        .phone_number
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        return phone.to_owned();
    }
    item.id.clone()
}

fn build_account_avatar(item: &AccountMenuItem) -> Avatar {
    let display_text = account_display_text(item);
    let avatar = Avatar::new(32, Some(&display_text), true);
    avatar.set_custom_image(item.avatar.as_ref());
    avatar
}

fn format_secondary_line(item: &AccountMenuItem) -> String {
    let username = item
        .username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| {
            if u.starts_with('@') {
                u.to_string()
            } else {
                format!("@{u}")
            }
        });

    let phone = item
        .phone_number
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p.starts_with('+') {
                p.to_string()
            } else {
                format!("+{p}")
            }
        });

    match (username, phone) {
        (Some(u), Some(p)) => format!("{u} · {p}"),
        (Some(u), None) => u,
        (None, Some(p)) => p,
        (None, None) => item.id.clone(),
    }
}

impl AccountSwitcher {
    pub(super) fn set_accounts(&self, accounts: &[AccountMenuItem]) {
        *self.items.borrow_mut() = accounts.to_vec();

        if let Some(active) = accounts
            .iter()
            .find(|item| item.is_active)
            .or_else(|| accounts.first())
        {
            let text = account_display_text(active);
            self.button_avatar.set_text(Some(&text));
            self.button_avatar.set_custom_image(active.avatar.as_ref());
        } else {
            self.button_avatar.set_text(None);
            self.button_avatar.set_custom_image(None::<&Texture>);
        }

        while let Some(row) = self.list_box.row_at_index(0) {
            self.list_box.remove(&row);
        }

        for item in accounts {
            let row_box = GtkBox::new(Orientation::Horizontal, 10);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(10);
            row_box.set_margin_end(10);
            row_box.set_valign(gtk4::Align::Center);

            row_box.append(&build_account_avatar(item));

            let text_col = GtkBox::new(Orientation::Vertical, 2);
            text_col.set_hexpand(true);
            text_col.set_valign(gtk4::Align::Center);

            // Riga 1: Nome e Cognome + eventuale stato attivo/disconnessione
            let top_row = GtkBox::new(Orientation::Horizontal, 6);
            let name_label = Label::builder()
                .label(&item.full_name)
                .halign(gtk4::Align::Start)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();

            if item.is_active {
                name_label.add_css_class("heading");
            }
            top_row.append(&name_label);

            if item.is_logging_out {
                let status_label = Label::builder()
                    .label(&gettext("Disconnecting…"))
                    .css_classes(["dim-label", "caption"])
                    .build();
                top_row.append(&status_label);
            } else if item.is_active {
                let active_badge = Label::builder()
                    .label("✓")
                    .css_classes(["accent", "heading"])
                    .build();
                top_row.append(&active_badge);
            }
            text_col.append(&top_row);

            // Riga 2: username e numero di telefono (più piccoli e meno accesi)
            let details_text = format_secondary_line(item);
            let details_label = Label::builder()
                .label(&details_text)
                .halign(gtk4::Align::Start)
                .css_classes(["caption", "dim-label"])
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            text_col.append(&details_label);

            row_box.append(&text_col);

            let row = ListBoxRow::builder()
                .child(&row_box)
                .activatable(!item.is_logging_out)
                .sensitive(!item.is_logging_out)
                .build();

            if item.is_active {
                row.add_css_class("selected");
            }

            self.list_box.append(&row);
        }
    }

    #[allow(dead_code)]
    pub(super) fn set_on_account_selected<F>(&self, handler: F)
    where
        F: Fn(String) + 'static,
    {
        *self.on_select.borrow_mut() = Some(Rc::new(handler));
    }

    #[allow(dead_code)]
    pub(super) fn set_on_add_account<F>(&self, handler: F)
    where
        F: Fn() + 'static,
    {
        *self.on_add_account.borrow_mut() = Some(Rc::new(handler));
    }

    #[allow(dead_code)]
    pub(super) fn close(&self) {
        self.popover.popdown();
    }
}