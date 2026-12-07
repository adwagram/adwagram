use crate::i18n::{format_placeholders, GETTEXT_PACKAGE};

#[test]
fn named_placeholders_are_substituted_without_requiring_format_literals() {
    assert_eq!(
        format_placeholders("Hello, {name}!", &[("name", "Ada")]),
        "Hello, Ada!"
    );
    assert_eq!(GETTEXT_PACKAGE, "adwagram");
}
