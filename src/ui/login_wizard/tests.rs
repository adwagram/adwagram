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
