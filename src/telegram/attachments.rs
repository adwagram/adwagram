use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::i18n::gettext;

pub fn photo_output_path(account_id: &str) -> Result<PathBuf, String> {
    let base_dir = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .ok_or_else(|| gettext("Could not determine cache directory"))?;

    let sanitized_account: String = account_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let dir = base_dir.join("adwagram").join("outgoing").join(sanitized_account);
    Ok(dir.join(format!("photo_{nanos}.jpg")))
}

pub fn prepare_photo(source_path: &Path, output_path: &Path) -> Result<PathBuf, String> {
    if !source_path.exists() {
        return Err(gettext("Selected image file does not exist"));
    }

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("{}: {err}", gettext("Cache directory error")))?;
    }

    let _texture = gtk4::gdk::Texture::from_filename(source_path)
        .map_err(|err| format!("{}: {err}", gettext("Unsupported or invalid image")))?;

    let target_path = match source_path.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.trim().is_empty() => output_path.with_extension(ext.to_ascii_lowercase()),
        _ => output_path.to_path_buf(),
    };

    fs::copy(source_path, &target_path)
        .map_err(|err| format!("{}: {err}", gettext("Failed to prepare photo")))?;

    Ok(target_path)
}