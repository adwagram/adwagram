use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Button, DropDown, InputPurpose};
use libadwaita::prelude::*;
use libadwaita::{EntryRow, NavigationPage, ToastOverlay};
use serde_json::json;

use crate::i18n::gettext;
use crate::telegram::client::Client;

use super::code_step::{form_body, primary_button, send_request, show_toast, toolbar_page};

pub(super) const COUNTRY_CALLING_CODES: &[(&str, &str)] = &[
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

pub(super) fn build_phone_page(
    client: Option<Rc<Client>>,
    toast_overlay: &ToastOverlay,
    controls: &Rc<RefCell<Vec<Button>>>,
) -> NavigationPage {
    let phone_prefix_options: Vec<String> = COUNTRY_CALLING_CODES
        .iter()
        .map(|(flag, prefix)| format!("{flag} {prefix}"))
        .collect();
    let phone_prefix_option_refs: Vec<&str> =
        phone_prefix_options.iter().map(String::as_str).collect();
    let phone_prefix_dropdown = DropDown::from_strings(&phone_prefix_option_refs);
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
    controls.borrow_mut().push(phone_submit.clone());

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
            client.as_ref(),
            json!({
                "@type": "setAuthenticationPhoneNumber",
                "phone_number": number
            }),
            button,
            &toast_for_phone,
            &controls_for_phone,
        );
    });

    let phone_body = form_body(
        gettext("Telegram will send you a verification code."),
        &[phone_row.upcast()],
        &phone_submit,
        None,
    );
    toolbar_page("phone", gettext("Phone number"), &phone_body)
}

pub(super) fn format_international_phone_number(calling_code: &str, input: &str) -> Option<String> {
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