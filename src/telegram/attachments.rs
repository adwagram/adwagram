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

pub fn prepare_photo_as_jpeg(source_path: &Path, output_path: &Path) -> Result<(), String> {
    if !source_path.exists() {
        return Err(gettext("Selected image file does not exist"));
    }

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("{}: {err}", gettext("Cache directory error")))?;
    }

    // Verifica che il file sia leggibile come immagine prima di copiarlo
    let _texture = gtk4::gdk::Texture::from_filename(source_path)
        .map_err(|err| format!("{}: {err}", gettext("Unsupported or invalid image")))?;

    fs::copy(source_path, output_path)
        .map_err(|err| format!("{}: {err}", gettext("Failed to prepare photo")))?;
    Ok(())
}