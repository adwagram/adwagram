use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, DropDown, Image, Orientation, StringList};
use libadwaita::prelude::*;
use libadwaita::{
    ActionRow, Avatar, ColorScheme, PreferencesGroup, PreferencesPage, PreferencesWindow,
    StyleManager, SwitchRow,
};

use crate::app::accounts::load_avatar_texture;
use crate::app::settings::SharedSettings;
use crate::i18n::gettext;
use crate::telegram::accounts::AccountManager;
use crate::ui::chat_view::MessageActionMenuLayout;

pub type DisconnectHandler = Rc<dyn Fn(String, Rc<dyn Fn()>) -> bool>;
pub type LogoutPendingHandler = Rc<dyn Fn(&str) -> bool>;

pub struct AccountActions {
    pub activate: Rc<dyn Fn(String)>,
    pub add: Rc<dyn Fn()>,
    pub disconnect: DisconnectHandler,
    pub logout_pending: LogoutPendingHandler,
}

pub fn present(
    application: &impl IsA<gtk4::Application>,
    parent: &impl IsA<gtk4::Window>,
    manager: Rc<RefCell<AccountManager>>,
    actions: AccountActions,
    send_on_enter: Rc<Cell<bool>>,
    hide_notification_content: Rc<Cell<bool>>,
    message_action_layout: Rc<Cell<MessageActionMenuLayout>>,
    settings: SharedSettings,
    on_action_menu_layout_changed: Option<Rc<dyn Fn(MessageActionMenuLayout)>>,
) {
    let AccountActions {
        activate: on_activate,
        add: on_add,
        disconnect: on_disconnect,
        logout_pending,
    } = actions;
    let window = PreferencesWindow::builder()
        .application(application)
        .transient_for(parent)
        .title(gettext("Preferences"))
        .default_width(620)
        .default_height(540)
        .build();

    let account_page = PreferencesPage::builder()
        .name("accounts")
        .title(gettext("Accounts"))
        .icon_name("avatar-default-symbolic")
        .build();
    let accounts_group = PreferencesGroup::new();
    let account_rows = Rc::new(RefCell::new(Vec::<gtk4::Widget>::new()));
    populate_accounts(
        &accounts_group,
        &account_rows,
        &manager,
        &on_activate,
        &on_add,
        &on_disconnect,
        &logout_pending,
    );
    account_page.add(&accounts_group);
    window.add(&account_page);

    let appearance_page = PreferencesPage::builder()
        .name("appearance")
        .title(gettext("Appearance and Behavior"))
        .icon_name("applications-graphics-symbolic")
        .build();
    let appearance_group = PreferencesGroup::new();

    let theme_row = ActionRow::builder().title(gettext("Theme")).build();
    let follow_system = gettext("Follow system");
    let light = gettext("Light");
    let dark = gettext("Dark");
    let theme_model = StringList::new(&[&follow_system, &light, &dark]);
    let theme_selector = DropDown::new(Some(theme_model), None::<gtk4::Expression>);
    theme_selector.set_valign(gtk4::Align::Center);
    theme_selector.set_selected(match StyleManager::default().color_scheme() {
        ColorScheme::ForceLight | ColorScheme::PreferLight => 1,
        ColorScheme::ForceDark | ColorScheme::PreferDark => 2,
        _ => 0,
    });
    theme_row.add_suffix(&theme_selector);
    theme_row.set_activatable_widget(Some(&theme_selector));
    theme_selector.connect_selected_notify(|selector| {
        let scheme = match selector.selected() {
            1 => ColorScheme::ForceLight,
            2 => ColorScheme::ForceDark,
            _ => ColorScheme::Default,
        };
        StyleManager::default().set_color_scheme(scheme);
    });
    appearance_group.add(&theme_row);

    let action_menu_row = ActionRow::builder()
        .title(gettext("Message action menu layout"))
        .subtitle(gettext(
            "Choose between a vertical list or compact horizontal icons.",
        ))
        .build();
    let vertical_label = gettext("Vertical");
    let horizontal_icons_label = gettext("Horizontal icons");
    let action_menu_model = StringList::new(&[&vertical_label, &horizontal_icons_label]);
    let action_menu_selector = DropDown::new(Some(action_menu_model), None::<gtk4::Expression>);
    action_menu_selector.set_valign(gtk4::Align::Center);
    action_menu_selector.set_selected(match message_action_layout.get() {
        MessageActionMenuLayout::Vertical => 0,
        MessageActionMenuLayout::HorizontalIcons => 1,
    });
    action_menu_row.add_suffix(&action_menu_selector);
    action_menu_row.set_activatable_widget(Some(&action_menu_selector));
    let layout_for_row = message_action_layout;
    let settings_for_layout = settings.clone();
    action_menu_selector.connect_selected_notify(move |selector| {
        let next_layout = match selector.selected() {
            1 => MessageActionMenuLayout::HorizontalIcons,
            _ => MessageActionMenuLayout::Vertical,
        };
        layout_for_row.set(next_layout);
        settings_for_layout.borrow().set_message_action_layout(next_layout);
        if let Some(on_changed) = &on_action_menu_layout_changed {
            on_changed(next_layout);
        }
    });
    appearance_group.add(&action_menu_row);

    let enter_row = SwitchRow::builder()
        .title(gettext("Send messages by pressing Enter"))
        .subtitle(gettext(
            "Press Enter to send a message instead of inserting a new line.",
        ))
        .active(send_on_enter.get())
        .build();
    let send_on_enter_for_row = send_on_enter;
    let settings_for_enter = settings.clone();
    enter_row.connect_active_notify(move |row| {
        let active = row.is_active();
        send_on_enter_for_row.set(active);
        settings_for_enter.borrow().set_send_on_enter(active);
    });
    appearance_group.add(&enter_row);

    let privacy_row = SwitchRow::builder()
        .title(gettext("Hide message content in desktop notifications"))
        .subtitle(gettext(
            "Show a generic notification instead of the message text.",
        ))
        .active(hide_notification_content.get())
        .build();
    privacy_row.connect_active_notify(move |row| {
        let active = row.is_active();
        hide_notification_content.set(active);
        settings.borrow().set_hide_notification_content(active);
    });
    appearance_group.add(&privacy_row);

    appearance_page.add(&appearance_group);
    window.add(&appearance_page);
    window.present();
}

fn populate_accounts(
    group: &PreferencesGroup,
    rows: &Rc<RefCell<Vec<gtk4::Widget>>>,
    manager: &Rc<RefCell<AccountManager>>,
    on_activate: &Rc<dyn Fn(String)>,
    on_add: &Rc<dyn Fn()>,
    on_disconnect: &DisconnectHandler,
    logout_pending: &LogoutPendingHandler,
) {
    for child in std::mem::take(&mut *rows.borrow_mut()) {
        group.remove(&child);
    }

    let accounts = manager.borrow().profiles().to_vec();
    let active_id = manager.borrow().active_id().map(str::to_owned);
    if accounts.is_empty() {
        let empty_row = ActionRow::builder()
            .title(gettext("No accounts configured"))
            .subtitle(gettext("Add a Telegram account to get started."))
            .build();
        add_group_row(group, rows, &empty_row);
    }

    for account in accounts {
        let is_active = active_id.as_deref() == Some(account.id.as_str());
        let is_logging_out = logout_pending(&account.id);
        let account_status = if is_active {
            gettext("Active account")
        } else {
            gettext("Configured account")
        };
        let mut account_details = vec![account_status];
        if let Some(username) = account.username.as_deref() {
            account_details.push(format!("@{username}"));
        }
        if let Some(phone_number) = account.phone_number.as_deref() {
            account_details.push(phone_number.to_owned());
        }
        let subtitle = account_details.join(" · ");
        let account_row = ActionRow::builder()
            .title(&account.display_name)
            .subtitle(&subtitle)
            .build();
        let avatar = Avatar::new(36, Some(&account.display_name), true);
        if let Some(texture) = load_avatar_texture(account.avatar_path.as_deref()) {
            avatar.set_custom_image(Some(&texture));
        }
        account_row.add_prefix(&avatar);

        let actions = GtkBox::new(Orientation::Horizontal, 6);
        let activate_label = if is_active {
            gettext("Active")
        } else {
            gettext("Activate")
        };
        let activate_button = Button::with_label(&activate_label);
        activate_button.set_sensitive(!is_active && !is_logging_out);
        activate_button.add_css_class("flat");
        let manager_for_activate = manager.clone();
        let group_for_activate = group.clone();
        let rows_for_activate = rows.clone();
        let on_activate_for_activate = on_activate.clone();
        let on_add_for_activate = on_add.clone();
        let on_disconnect_for_activate = on_disconnect.clone();
        let logout_pending_for_activate = logout_pending.clone();
        let account_id = account.id.clone();
        activate_button.connect_clicked(move |_| {
            let result = manager_for_activate.borrow_mut().set_active(&account_id);
            match result {
                Ok(()) => {
                    on_activate_for_activate(account_id.clone());
                    populate_accounts(
                        &group_for_activate,
                        &rows_for_activate,
                        &manager_for_activate,
                        &on_activate_for_activate,
                        &on_add_for_activate,
                        &on_disconnect_for_activate,
                        &logout_pending_for_activate,
                    );
                }
                Err(error) => eprintln!("Could not activate account: {error}"),
            }
        });
        actions.append(&activate_button);

        let disconnect_label = if is_logging_out {
            gettext("Disconnecting…")
        } else {
            gettext("Disconnect")
        };
        let disconnect_button = Button::with_label(&disconnect_label);
        disconnect_button.set_sensitive(!is_logging_out);
        disconnect_button.add_css_class("flat");
        disconnect_button.add_css_class("destructive-action");
        let manager_for_disconnect = manager.clone();
        let group_for_disconnect = group.clone();
        let rows_for_disconnect = rows.clone();
        let on_activate_for_disconnect = on_activate.clone();
        let on_add_for_disconnect = on_add.clone();
        let on_disconnect_for_disconnect = on_disconnect.clone();
        let logout_pending_for_disconnect = logout_pending.clone();
        let account_id = account.id.clone();
        disconnect_button.connect_clicked(move |button| {
            let manager_for_refresh = manager_for_disconnect.clone();
            let group_for_refresh = group_for_disconnect.clone();
            let rows_for_refresh = rows_for_disconnect.clone();
            let on_activate_for_refresh = on_activate_for_disconnect.clone();
            let on_add_for_refresh = on_add_for_disconnect.clone();
            let on_disconnect_for_refresh = on_disconnect_for_disconnect.clone();
            let logout_pending_for_refresh = logout_pending_for_disconnect.clone();
            let refresh_accounts: Rc<dyn Fn()> = Rc::new(move || {
                populate_accounts(
                    &group_for_refresh,
                    &rows_for_refresh,
                    &manager_for_refresh,
                    &on_activate_for_refresh,
                    &on_add_for_refresh,
                    &on_disconnect_for_refresh,
                    &logout_pending_for_refresh,
                );
            });
            if on_disconnect_for_disconnect(account_id.clone(), refresh_accounts) {
                button.set_label(&gettext("Disconnecting…"));
                button.set_sensitive(false);
            }
        });
        actions.append(&disconnect_button);
        account_row.add_suffix(&actions);
        add_group_row(group, rows, &account_row);
    }

    let add_row = ActionRow::builder()
        .title(gettext("Add another account"))
        .subtitle(gettext("Sign in to another Telegram account."))
        .activatable(true)
        .build();
    add_row.add_prefix(&Image::from_icon_name("list-add-symbolic"));
    let add_button = Button::with_label(&gettext("Add account"));
    add_button.add_css_class("suggested-action");
    let manager_for_add = manager.clone();
    let group_for_add = group.clone();
    let rows_for_add = rows.clone();
    let on_activate_for_add = on_activate.clone();
    let on_add_for_add = on_add.clone();
    let on_disconnect_for_add = on_disconnect.clone();
    let logout_pending_for_add = logout_pending.clone();
    add_button.connect_clicked(move |_| {
        on_add_for_add();
        populate_accounts(
            &group_for_add,
            &rows_for_add,
            &manager_for_add,
            &on_activate_for_add,
            &on_add_for_add,
            &on_disconnect_for_add,
            &logout_pending_for_add,
        );
    });
    add_row.add_suffix(&add_button);
    add_row.set_activatable_widget(Some(&add_button));
    add_group_row(group, rows, &add_row);
}

fn add_group_row(
    group: &PreferencesGroup,
    rows: &Rc<RefCell<Vec<gtk4::Widget>>>,
    row: &impl IsA<gtk4::Widget>,
) {
    group.add(row);
    rows.borrow_mut().push(row.clone().upcast());
}