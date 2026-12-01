use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, DrawingArea, InputPurpose, Label, Orientation};
use libadwaita::prelude::*;
use libadwaita::{
    Banner, Clamp, EntryRow, HeaderBar, NavigationPage, NavigationView, PasswordEntryRow,
    PreferencesGroup, StatusPage, Toast, ToastOverlay, ToolbarView, WindowTitle,
};
use qrcode::{Color, QrCode};
use serde_json::{json, Value};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::client::Client;

type QrMatrix = Rc<RefCell<Option<(usize, Vec<bool>)>>>;

const COUNTRY_CALLING_CODES: &[(&str, &str)] = &[
    ("🇮🇹", "+39"),
    ("🇦🇷", "+54"),
    ("🇦🇺", "+61"),
    ("🇦🇹", "+43"),
    ("🇦🇿", "+994"),
    ("🇧🇭", "+973"),
    ("🇧🇩", "+880"),
    ("🇧🇾", "+375"),
    ("🇧🇪", "+32"),
    ("🇧🇴", "+591"),
    ("🇧🇦", "+387"),
    ("🇧🇷", "+55"),
    ("🇧🇬", "+359"),
    ("🇰🇭", "+855"),
    ("🇨🇲", "+237"),
    ("🇨🇦", "+1"),
    ("🇨🇱", "+56"),
    ("🇨🇳", "+86"),
    ("🇨🇴", "+57"),
    ("🇭🇷", "+385"),
    ("🇨🇾", "+357"),
    ("🇨🇿", "+420"),
    ("🇩🇰", "+45"),
    ("🇪🇨", "+593"),
    ("🇪🇬", "+20"),
    ("🇪🇪", "+372"),
    ("🇫🇮", "+358"),
    ("🇫🇷", "+33"),
    ("🇬🇪", "+995"),
    ("🇩🇪", "+49"),
    ("🇬🇭", "+233"),
    ("🇬🇷", "+30"),
    ("🇭🇰", "+852"),
    ("🇭🇺", "+36"),
    ("🇮🇸", "+354"),
    ("🇮🇳", "+91"),
    ("🇮🇩", "+62"),
    ("🇮🇷", "+98"),
    ("🇮🇶", "+964"),
    ("🇮🇪", "+353"),
    ("🇮🇱", "+972"),
    ("🇯🇵", "+81"),
    ("🇯🇴", "+962"),
    ("🇰🇿", "+7"),
    ("🇰🇪", "+254"),
    ("🇰🇼", "+965"),
    ("🇱🇻", "+371"),
    ("🇱🇧", "+961"),
    ("🇱🇹", "+370"),
    ("🇱🇺", "+352"),
    ("🇲🇾", "+60"),
    ("🇲🇽", "+52"),
    ("🇲🇦", "+212"),
    ("🇳🇵", "+977"),
    ("🇳🇱", "+31"),
    ("🇳🇿", "+64"),
    ("🇳🇬", "+234"),
    ("🇳🇴", "+47"),
    ("🇴🇲", "+968"),
    ("🇵🇰", "+92"),
    ("🇵🇦", "+507"),
    ("🇵🇾", "+595"),
    ("🇵🇪", "+51"),
    ("🇵🇭", "+63"),
    ("🇵🇱", "+48"),
    ("🇵🇹", "+351"),
    ("🇶🇦", "+974"),
    ("🇷🇴", "+40"),
    ("🇷🇺", "+7"),
    ("🇸🇦", "+966"),
    ("🇷🇸", "+381"),
    ("🇸🇬", "+65"),
    ("🇸🇰", "+421"),
    ("🇸🇮", "+386"),
    ("🇿🇦", "+27"),
    ("🇰🇷", "+82"),
    ("🇪🇸", "+34"),
    ("🇱🇰", "+94"),
    ("🇸🇪", "+46"),
    ("🇨🇭", "+41"),
    ("🇹🇼", "+886"),
    ("🇹🇭", "+66"),
    ("🇹🇳", "+216"),
    ("🇹🇷", "+90"),
    ("🇺🇦", "+380"),
    ("🇦🇪", "+971"),
    ("🇬🇧", "+44"),
    ("🇺🇸", "+1"),
    ("🇺🇿", "+998"),
    ("🇻🇪", "+58"),
    ("🇻🇳", "+84"),
];

pub struct LoginWizard {
    pub widget: ToastOverlay,
    navigation: NavigationView,
    controls: Rc<RefCell<Vec<Button>>>,
    phone_flow_started: Rc<Cell<bool>>,
    qr_area: DrawingArea,
    qr_link: Label,
    qr_status: Label,
    qr_matrix: QrMatrix,
    password_hint: Label,
}

impl LoginWizard {
    pub fn new(client: Option<Rc<Client>>, on_cancel: Rc<dyn Fn()>) -> Self {
        let navigation = NavigationView::new();
        let toast_overlay = ToastOverlay::new();
        let controls = Rc::new(RefCell::new(Vec::new()));
        let phone_flow_started = Rc::new(Cell::new(false));
        let qr_matrix = Rc::new(RefCell::new(None::<(usize, Vec<bool>)>));
        let qr_area = DrawingArea::builder()
            .content_width(240)
            .content_height(240)
            .halign(Align::Center)
            .build();
        qr_area.set_size_request(240, 240);
        qr_area.add_css_class("card");
        let qr_link = Label::builder()
            .wrap(true)
            .selectable(true)
            .justify(gtk4::Justification::Center)
            .build();
        qr_link.set_visible(false);
        let password_hint = Label::builder().wrap(true).xalign(0.0).build();
        password_hint.set_visible(false);

        let matrix_for_draw = qr_matrix.clone();
        qr_area.set_draw_func(move |_, context, width, height| {
            let matrix = matrix_for_draw.borrow();
            let Some((size, modules)) = matrix.as_ref() else {
                return;
            };
            let side = f64::from(width.min(height));
            let module_size = side / (*size as f64 + 8.0);
            let offset_x = (f64::from(width) - side) / 2.0;
            let offset_y = (f64::from(height) - side) / 2.0;

            context.set_source_rgb(1.0, 1.0, 1.0);
            if let Err(error) = context.paint() {
                eprintln!("Impossibile disegnare lo sfondo del QR: {error}");
                return;
            }
            context.set_source_rgb(0.0, 0.0, 0.0);
            for y in 0..*size {
                for x in 0..*size {
                    if modules[y * size + x] {
                        context.rectangle(
                            offset_x + (x as f64 + 4.0) * module_size,
                            offset_y + (y as f64 + 4.0) * module_size,
                            module_size.ceil(),
                            module_size.ceil(),
                        );
                    }
                }
            }
            if let Err(error) = context.fill() {
                eprintln!("Impossibile disegnare il QR: {error}");
            }
        });

        let phone_button = primary_button(gettext("Sign in with phone number"));
        let qr_button = Button::with_label(&gettext("Sign in with QR code"));
        qr_button.set_halign(Align::Fill);
        let welcome_body = GtkBox::new(Orientation::Vertical, 16);
        let welcome_status = StatusPage::builder()
            .icon_name("mail-send-symbolic")
            .title(gettext("Welcome to AdwaGram"))
            .description(gettext("Sign in to Telegram to continue."))
            .build();
        welcome_body.append(&welcome_status);
        let account_note = Banner::new(&gettext(
            "To create a new account, enter a phone number that is not registered yet.",
        ));
        account_note.set_revealed(true);
        welcome_body.append(&account_note);
        welcome_body.append(&phone_button);
        welcome_body.append(&qr_button);
        let cancel_button = Button::with_label(&gettext("Back to chats"));
        cancel_button.add_css_class("flat");
        cancel_button.set_halign(Align::Fill);
        cancel_button.connect_clicked(move |_| on_cancel());
        welcome_body.append(&cancel_button);
        let welcome_page = toolbar_page("welcome", gettext("Welcome"), &welcome_body);

        let phone_prefix_options: Vec<String> = COUNTRY_CALLING_CODES
            .iter()
            .map(|(flag, prefix)| format!("{flag} {prefix}"))
            .collect();
        let phone_prefix_option_refs: Vec<&str> =
            phone_prefix_options.iter().map(String::as_str).collect();
        let phone_prefix_dropdown = gtk4::DropDown::from_strings(&phone_prefix_option_refs);
        phone_prefix_dropdown.set_enable_search(true);
        phone_prefix_dropdown.set_size_request(108, -1);
        phone_prefix_dropdown.set_tooltip_text(Some(&gettext("Select a country calling code.")));

        let phone_row = EntryRow::builder()
            .title(gettext("Phone number"))
            .input_purpose(InputPurpose::Phone)
            .build();
        phone_row.add_prefix(&phone_prefix_dropdown);
        phone_row.set_tooltip_text(Some(&gettext("Enter the number without the country code.")));
        let phone_submit = primary_button(gettext("Continue"));
        let phone_body = form_body(
            gettext("Telegram will send you a verification code."),
            &[phone_row.clone().upcast()],
            &phone_submit,
            None,
        );
        let phone_page = toolbar_page("phone", gettext("Phone number"), &phone_body);

        let code_row = EntryRow::builder()
            .title(gettext("Verification code"))
            .input_purpose(InputPurpose::Digits)
            .build();
        let code_submit = primary_button(gettext("Verify"));
        let code_body = form_body(
            gettext("Enter the code you received from Telegram or by SMS."),
            &[code_row.clone().upcast()],
            &code_submit,
            None,
        );
        let code_page = toolbar_page("code", gettext("Verification code"), &code_body);

        let password_row = PasswordEntryRow::builder()
            .title(gettext("Password"))
            .build();
        let password_submit = primary_button(gettext("Unlock"));
        let password_body = form_body(
            gettext("This account is protected by two-step verification."),
            &[password_row.clone().upcast()],
            &password_submit,
            Some(&password_hint),
        );
        let password_page =
            toolbar_page("password", gettext("Two-step verification"), &password_body);

        let first_name_row = EntryRow::builder().title(gettext("First name")).build();
        let last_name_row = EntryRow::builder().title(gettext("Last name")).build();
        let registration_submit = primary_button(gettext("Create account"));
        let registration_body = form_body(
            gettext("Complete registration for your new Telegram account."),
            &[
                first_name_row.clone().upcast(),
                last_name_row.clone().upcast(),
            ],
            &registration_submit,
            None,
        );
        let registration_page = toolbar_page(
            "registration",
            gettext("Create account"),
            &registration_body,
        );

        let qr_status = Label::builder()
            .label(gettext(
                "The QR code will appear here after connecting to Telegram.",
            ))
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .build();
        let qr_body = GtkBox::new(Orientation::Vertical, 16);
        qr_body.set_valign(Align::Center);
        qr_body.set_margin_top(24);
        qr_body.set_margin_bottom(24);
        qr_body.append(&qr_status);
        qr_body.append(&qr_area);
        qr_body.append(&qr_link);
        let qr_page = toolbar_page("qr", gettext("Sign in with QR code"), &qr_body);

        for page in [
            &welcome_page,
            &phone_page,
            &code_page,
            &password_page,
            &registration_page,
            &qr_page,
        ] {
            navigation.add(page);
        }

        let phone_navigation = navigation.clone();
        let phone_flow_for_button = phone_flow_started.clone();
        phone_button.connect_clicked(move |_| {
            phone_flow_for_button.set(true);
            phone_navigation.replace_with_tags(&["welcome", "phone"]);
        });

        let client_for_qr = client.clone();
        let toast_for_qr = toast_overlay.clone();
        let controls_for_qr = controls.clone();
        controls.borrow_mut().push(qr_button.clone());
        let qr_navigation = navigation.clone();
        let phone_flow_for_qr = phone_flow_started.clone();
        let qr_status_for_request = qr_status.clone();
        let qr_area_for_request = qr_area.clone();
        let qr_link_for_request = qr_link.clone();
        qr_button.connect_clicked(move |button| {
            phone_flow_for_qr.set(false);
            qr_navigation.replace_with_tags(&["welcome", "qr"]);
            qr_status_for_request.set_text(&gettext("Requesting a QR code from Telegram..."));
            qr_link_for_request.set_visible(false);
            qr_area_for_request.set_visible(false);
            send_request(
                client_for_qr.as_ref(),
                json!({"@type": "requestQrCodeAuthentication", "other_user_ids": []}),
                button,
                &toast_for_qr,
                &controls_for_qr,
            );
        });

        controls.borrow_mut().push(phone_submit.clone());
        let client_for_phone = client.clone();
        let toast_for_phone = toast_overlay.clone();
        let controls_for_phone = controls.clone();
        let phone_row_for_submit = phone_row.clone();
        let prefix_for_phone_submit = phone_prefix_dropdown.clone();
        phone_submit.connect_clicked(move |button| {
            let Some((_, calling_code)) =
                COUNTRY_CALLING_CODES.get(prefix_for_phone_submit.selected() as usize)
            else {
                show_toast(&toast_for_phone, &gettext("Select a country calling code."));
                return;
            };
            let Some(number) =
                format_international_phone_number(calling_code, &phone_row_for_submit.text())
            else {
                show_toast(&toast_for_phone, &gettext("Enter a valid phone number."));
                return;
            };
            send_request(
                client_for_phone.as_ref(),
                json!({
                    "@type": "setAuthenticationPhoneNumber",
                    "phone_number": number
                }),
                button,
                &toast_for_phone,
                &controls_for_phone,
            );
        });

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

        controls.borrow_mut().push(password_submit.clone());
        let client_for_password = client.clone();
        let toast_for_password = toast_overlay.clone();
        let controls_for_password = controls.clone();
        password_submit.connect_clicked(move |button| {
            let password = password_row.text().to_string();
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

        controls.borrow_mut().push(registration_submit.clone());
        let client_for_registration = client.clone();
        let toast_for_registration = toast_overlay.clone();
        let controls_for_registration = controls.clone();
        registration_submit.connect_clicked(move |button| {
            let first_name = first_name_row.text().trim().to_owned();
            let last_name = last_name_row.text().trim().to_owned();
            if first_name.is_empty() || last_name.is_empty() {
                show_toast(
                    &toast_for_registration,
                    &gettext("Enter your first and last name."),
                );
                return;
            }
            send_request(
                client_for_registration.as_ref(),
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

        toast_overlay.set_child(Some(&navigation));

        Self {
            widget: toast_overlay,
            navigation,
            controls,
            phone_flow_started,
            qr_area,
            qr_link,
            qr_status,
            qr_matrix,
            password_hint,
        }
    }

    pub fn show_error(&self, message: &str) {
        self.set_controls_enabled(true);
        show_toast(&self.widget, message);
    }

    pub fn handle_authorization_state(&self, update: &Value) -> bool {
        let Some(state) = update
            .pointer("/authorization_state/@type")
            .and_then(Value::as_str)
        else {
            return false;
        };
        self.set_controls_enabled(true);

        match state {
            "authorizationStateWaitPhoneNumber" if self.phone_flow_started.get() => {
                self.navigation.replace_with_tags(&["welcome", "phone"]);
            }
            "authorizationStateWaitCode" => {
                self.navigation
                    .replace_with_tags(&["welcome", "phone", "code"]);
            }
            "authorizationStateWaitPassword" => {
                let hint = update
                    .pointer("/authorization_state/password_hint")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if hint.is_empty() {
                    self.password_hint.set_visible(false);
                } else {
                    self.password_hint
                        .set_text(&gettext_format("Hint: {hint}", &[("hint", hint)]));
                    self.password_hint.set_visible(true);
                }
                self.navigation
                    .replace_with_tags(&["welcome", "phone", "code", "password"]);
            }
            "authorizationStateWaitRegistration" => {
                self.navigation
                    .replace_with_tags(&["welcome", "phone", "registration"]);
            }
            "authorizationStateWaitOtherDeviceConfirmation" => {
                self.navigation.replace_with_tags(&["welcome", "qr"]);
                if let Some(link) = update
                    .pointer("/authorization_state/link")
                    .and_then(Value::as_str)
                {
                    self.show_qr_link(link);
                } else {
                    self.qr_status
                        .set_text(&gettext("TDLib did not provide a QR sign-in link."));
                    self.qr_area.set_visible(false);
                    self.show_error(&gettext("TDLib did not provide a QR sign-in link."));
                }
            }
            "authorizationStateReady" => return true,
            _ => {}
        }
        false
    }

    fn show_qr_link(&self, link: &str) {
        match QrCode::new(link.as_bytes()) {
            Ok(code) => {
                let size = code.width();
                let modules = code
                    .to_colors()
                    .iter()
                    .map(|color| *color == Color::Dark)
                    .collect();
                self.qr_matrix.replace(Some((size, modules)));
                self.qr_status
                    .set_text(&gettext("Scan this code with Telegram on your phone."));
                self.qr_area.set_visible(true);
                self.qr_link.set_text(link);
                self.qr_link.set_visible(true);
                self.qr_area.queue_draw();
            }
            Err(error) => {
                self.qr_status
                    .set_text(&gettext("Could not generate the QR code."));
                self.qr_area.set_visible(false);
                self.qr_link
                    .set_text(&gettext("Could not generate the QR code."));
                self.qr_link.set_visible(true);
                self.show_error(&gettext_format(
                    "Could not generate the QR code: {error}",
                    &[("error", &error.to_string())],
                ));
            }
        }
    }

    fn set_controls_enabled(&self, enabled: bool) {
        for control in self.controls.borrow().iter() {
            control.set_sensitive(enabled);
        }
    }
}

fn toolbar_page(tag: &str, title: String, body: &impl IsA<gtk4::Widget>) -> NavigationPage {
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

fn form_body(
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

fn primary_button(label: String) -> Button {
    let button = Button::with_label(&label);
    button.add_css_class("suggested-action");
    button.set_halign(Align::Fill);
    button
}

fn send_request(
    client: Option<&Rc<Client>>,
    request: Value,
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

fn show_toast(toast_overlay: &ToastOverlay, message: &str) {
    toast_overlay.add_toast(Toast::new(message));
}

fn format_international_phone_number(calling_code: &str, input: &str) -> Option<String> {
    let mut digits = String::new();
    for character in input.trim().chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if !matches!(character, ' ' | '-' | '.' | '(' | ')') {
            return None;
        }
    }

    if digits.is_empty() {
        return None;
    }

    Some(format!("{calling_code}{digits}"))
}

#[cfg(test)]
mod tests {
    use super::format_international_phone_number;

    #[test]
    fn combines_selected_prefix_and_normalizes_phone_number() {
        assert_eq!(
            format_international_phone_number("+39", "333 123-4567"),
            Some("+393331234567".to_owned())
        );
    }

    #[test]
    fn rejects_empty_or_non_numeric_phone_numbers() {
        assert_eq!(format_international_phone_number("+39", " - ( ) "), None);
        assert_eq!(format_international_phone_number("+39", "abc123"), None);
    }
}
