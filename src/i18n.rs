use std::env;
use std::io;
use std::path::PathBuf;

use gettextrs::{
    bind_textdomain_codeset, bindtextdomain, gettext as gettext_impl, ngettext as ngettext_impl,
    setlocale, textdomain, LocaleCategory,
};

pub const GETTEXT_PACKAGE: &str = "adwagram";

pub fn init() -> Result<(), Box<dyn std::error::Error>> {
    setlocale(LocaleCategory::LcAll, "")
        .ok_or_else(|| io::Error::other("could not set locale from the process environment"))?;

    let locale_dir = env::var_os("LOCALEDIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("ADWAGRAM_LOCALEDIR")));

    bindtextdomain(GETTEXT_PACKAGE, locale_dir)?;
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8")?;
    textdomain(GETTEXT_PACKAGE)?;
    Ok(())
}

pub fn gettext(message: &str) -> String {
    gettext_impl(message)
}

pub fn ngettext(singular: &str, plural: &str, count: u32) -> String {
    ngettext_impl(singular, plural, count)
}

pub fn gettext_format(message: &str, values: &[(&str, &str)]) -> String {
    let translated = gettext(message);
    format_placeholders(&translated, values)
}

fn format_placeholders(template: &str, values: &[(&str, &str)]) -> String {
    let mut formatted = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(open) = rest.find('{') {
        formatted.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            formatted.push('{');
            formatted.push_str(after_open);
            return formatted;
        };
        let key = &after_open[..close];
        if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
            formatted.push_str(value);
        } else {
            formatted.push('{');
            formatted.push_str(key);
            formatted.push('}');
        }
        rest = &after_open[close + 1..];
    }

    formatted.push_str(rest);
    formatted
}

#[cfg(test)]
mod tests {
    use super::{format_placeholders, GETTEXT_PACKAGE};

    #[test]
    fn named_placeholders_are_substituted_without_requiring_format_literals() {
        assert_eq!(
            format_placeholders("Hello, {name}!", &[("name", "Ada")]),
            "Hello, Ada!"
        );
        assert_eq!(GETTEXT_PACKAGE, "adwagram");
    }
}
