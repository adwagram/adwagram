mod code_step;
mod phone_step;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, DrawingArea, Label, Orientation};
use libadwaita::{Banner, NavigationView, StatusPage, ToastOverlay};
use qrcode::{Color, QrCode};
use serde_json::{json, Value};

use crate::i18n::{gettext, gettext_format};
use crate::telegram::client::Client;

use self::code_step::{
    build_code_pages, format_password_hint, primary_button, send_request, show_toast, toolbar_page,
};
use self::phone_step::build_phone_page;

type QrMatrix = Rc<RefCell<Option<(usize, Vec<bool>)>>>;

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

        let phone_page = build_phone_page(client.clone(), &toast_overlay, &controls);
        let (code_page, password_page, registration_page) =
            build_code_pages(client.clone(), &toast_overlay, &controls, &password_hint);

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
                client.as_ref(),
                json!({"@type": "requestQrCodeAuthentication", "other_user_ids": []}),
                button,
                &toast_for_qr,
                &controls_for_qr,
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
                    self.password_hint.set_text(&format_password_hint(hint));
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

#[cfg(test)]
mod tests {
    use super::phone_step::format_international_phone_number;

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