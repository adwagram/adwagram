use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::i18n::gettext_format;

pub(crate) fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn non_empty_trimmed_string(value: Option<&Value>) -> Option<String> {
    non_empty_str(value).map(str::to_owned)
}

pub(crate) fn non_empty_string(value: Option<&Value>, fallback: String) -> String {
    non_empty_trimmed_string(value).unwrap_or(fallback)
}

pub(crate) fn existing_file_path(path: Option<&str>) -> Option<String> {
    path.map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).is_file())
        .map(str::to_owned)
}

pub(crate) fn existing_path(path: Option<&str>) -> Option<String> {
    path.map(str::trim)
        .filter(|p| !p.is_empty() && Path::new(p).exists())
        .map(str::to_owned)
}

pub(crate) fn find_existing_file_by_pointers(value: &Value, pointers: &[&str]) -> Option<String> {
    pointers
        .iter()
        .find_map(|ptr| existing_file_path(non_empty_str(value.pointer(ptr))))
}

pub(crate) fn extract_emoji(content: &Value) -> Option<String> {
    [
        content.get("emoji"),
        content.pointer("/animated_emoji/sticker/emoji"),
        content.pointer("/sticker/emoji"),
    ]
    .into_iter()
    .flatten()
    .find_map(|v| non_empty_trimmed_string(Some(v)))
}

pub(crate) fn ensure_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|error| {
        let path_str = path.display().to_string();
        gettext_format(
            "Could not create {path}: {error}",
            &[("path", &path_str), ("error", &error.to_string())],
        )
    })
}