use gtk4::prelude::*;
use gtk4::{gio, MenuButton};

use crate::i18n::gettext;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountMenuItem {
    pub id: String,
    pub label: String,
    pub is_active: bool,
}

#[derive(Clone)]
pub(super) struct AccountSwitcher {
    pub(super) widget: MenuButton,
    accounts_section: gio::Menu,
}

pub(super) fn build_account_switcher() -> AccountSwitcher {
    let root_menu = gio::Menu::new();
    let accounts_section = gio::Menu::new();
    root_menu.append_section(None, &accounts_section);

    let app_section = gio::Menu::new();
    let preferences_label = gettext("Preferences");
    let add_account_label = gettext("Add account");
    let about_label = gettext("About AdwaGram");
    app_section.append(Some(&preferences_label), Some("app.preferences"));
    app_section.append(Some(&add_account_label), Some("app.add-account"));
    app_section.append(Some(&about_label), Some("app.about"));
    root_menu.append_section(None, &app_section);

    let button = MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&root_menu)
        .tooltip_text(gettext("Main menu"))
        .build();

    AccountSwitcher {
        widget: button,
        accounts_section,
    }
}

impl AccountSwitcher {
    pub(super) fn set_accounts(&self, accounts: &[AccountMenuItem]) {
        self.accounts_section.remove_all();
        for account in accounts {
            let item_label = if account.is_active {
                format!("✓ {}", account.label)
            } else {
                account.label.clone()
            };
            let item = gio::MenuItem::new(Some(&item_label), None);
            item.set_action_and_target_value(
                Some("app.switch-account"),
                Some(&account.id.to_variant()),
            );
            self.accounts_section.append_item(&item);
        }
    }
}