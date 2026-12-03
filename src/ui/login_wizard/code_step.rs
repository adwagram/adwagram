use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, InputPurpose, Label, Orientation};
use libadwaita::prelude::*;
use libadwaita::{
    Clamp, EntryRow, HeaderBar, NavigationPage, PasswordEntryRow, PreferencesGroup, Toast,
    ToastOverlay, ToolbarView, WindowTitle,
};
use serde_json::json;

use crate::i18n::{gettext, gettext_format};
use crate::telegram::client::Client;

pub(super) fn build_code_pages(
    client: Option<Rc<Client>>,
    toast_overlay: &ToastOverlay,
    controls: &Rc<RefCell<Vec<Button>>>,
    password_hint: &Label,
) -> (NavigationPage, NavigationPage, NavigationPage) {
    let code_row = EntryRow::builder()
        .title(gettext("Verification code"))
        .input_purpose(InputPurpose::Digits)
        .build();
    let code_submit = primary_button(gettext("Verify"));
    controls.borrow_mut().push(code_submit.clone());

    let client_for_code = client.clone();
    let toast_for_code = toast_overlay.clone();
    let controls_for_code = controls.clone();
    let code_row_for_submit = code_row.clone();
    code_submit.connect_clicked(move |button| {
        let code = code_row_for_submit.text().trim().to_owned();
        if code.is_empty() {
            show_toast(&toast_for_code, &gettext("Enter the verification code."));
            return;
        }
        send_request(
            client_for_code.as_ref(),
            json!({"@type": "checkAuthenticationCode", "code": code}),
            button,
            &toast_for_code,
            &controls_for_code,
        );
    });

    let code_body = form_body(
        gettext("Enter the code you received from Telegram or by SMS."),
        &[code_row.upcast()],
        &code_submit,
        None,
    );
    let code_page = toolbar_page("code", gettext("Verification code"), &code_body);

    let password_row = PasswordEntryRow::builder()
        .title(gettext("Password"))
        .build();
    let password_submit = primary_button(gettext("Unlock"));
    controls.borrow_mut().push(password_submit.clone());

    let client_for_password = client.clone();
    let toast_for_password = toast_overlay.clone();
    let controls_for_password = controls.clone();
    let password_row_for_submit = password_row.clone();
    password_submit.connect_clicked(move |button| {
        let password = password_row_for_submit.text().to_string();
        if password.is_empty() {
            show_toast(&toast_for_password, &gettext("Enter your password."));
            return;
        }
        send_request(
            client_for_password.as_ref(),
            json!({"@type": "checkAuthenticationPassword", "password": password}),
            button,
            &toast_for_password,
            &controls_for_password,
        );
    });

    let password_body = form_body(
        gettext("This account is protected by two-step verification."),
        &[password_row.upcast()],
        &password_submit,
        Some(password_hint),
    );
    let password_page =
        toolbar_page("password", gettext("Two-step verification"), &password_body);

    let first_name_row = EntryRow::builder().title(gettext("First name")).build();
    let last_name_row = EntryRow::builder().title(gettext("Last name")).build();
    let registration_submit = primary_button(gettext("Create account"));
    controls.borrow_mut().push(registration_submit.clone());

    let toast_for_registration = toast_overlay.clone();
    let controls_for_registration = controls.clone();
    let first_name_row_for_submit = first_name_row.clone();
    let last_name_row_for_submit = last_name_row.clone();
    registration_submit.connect_clicked(move |button| {
        let first_name = first_name_row_for_submit.text().trim().to_owned();
        let last_name = last_name_row_for_submit.text().trim().to_owned();
        if first_name.is_empty() || last_name.is_empty() {
            show_toast(
                &toast_for_registration,
                &gettext("Enter your first and last name."),
            );
            return;
        }
        send_request(
            client.as_ref(),
            json!({
                "@type": "registerUser",
                "first_name": first_name,
                "last_name": last_name
            }),
            button,
            &toast_for_registration,
            &controls_for_registration,
        );
    });

    let registration_body = form_body(
        gettext("Complete registration for your new Telegram account."),
        &[first_name_row.upcast(), last_name_row.upcast()],
        &registration_submit,
        None,
    );
    let registration_page = toolbar_page(
        "registration",
        gettext("Create account"),
        &registration_body,
    );

    (code_page, password_page, registration_page)
}

pub(super) fn toolbar_page(
    tag: &str,
    title: String,
    body: &impl IsA<gtk4::Widget>,
) -> NavigationPage {
    let header = HeaderBar::new();
    header.set_title_widget(Some(&WindowTitle::new(&title, "")));
    let toolbar = ToolbarView::new();
    toolbar.add_top_bar(&header);
    let clamp = Clamp::builder().maximum_size(560).child(body).build();
    toolbar.set_content(Some(&clamp));
    NavigationPage::builder()
        .tag(tag)
        .title(title)
        .child(&toolbar)
        .build()
}

pub(super) fn form_body(
    description: String,
    rows: &[gtk4::Widget],
    button: &Button,
    extra: Option<&Label>,
) -> GtkBox {
    let group = PreferencesGroup::new();
    for row in rows {
        group.add(row);
    }
    let body = GtkBox::new(Orientation::Vertical, 16);
    body.set_valign(Align::Center);
    body.set_margin_top(24);
    body.set_margin_bottom(24);
    let description = Label::builder()
        .label(description)
        .wrap(true)
        .xalign(0.0)
        .build();
    body.append(&description);
    if let Some(extra) = extra {
        body.append(extra);
    }
    body.append(&group);
    body.append(button);
    body
}

pub(super) fn primary_button(label: String) -> Button {
    let button = Button::with_label(&label);
    button.add_css_class("suggested-action");
    button.set_halign(Align::Fill);
    button
}

pub(super) fn send_request(
    client: Option<&Rc<Client>>,
    request: serde_json::Value,
    button: &Button,
    toast_overlay: &ToastOverlay,
    controls: &Rc<RefCell<Vec<Button>>>,
) {
    match client {
        Some(client) => match client.send(request) {
            Ok(()) => {
                for control in controls.borrow().iter() {
                    control.set_sensitive(false);
                }
                button.set_sensitive(false);
            }
            Err(error) => {
                for control in controls.borrow().iter() {
                    control.set_sensitive(true);
                }
                show_toast(toast_overlay, &error);
            }
        },
        None => show_toast(
            toast_overlay,
            &gettext(
                "TDLib is unavailable. Check TG_API_ID and TG_API_HASH, then restart the app.",
            ),
        ),
    }
}

pub(super) fn show_toast(toast_overlay: &ToastOverlay, message: &str) {
    toast_overlay.add_toast(Toast::new(message));
}

pub(super) fn format_password_hint(hint: &str) -> String {
    gettext_format("Hint: {hint}", &[("hint", hint)])
}