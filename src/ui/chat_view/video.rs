use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    gio, Align, Box as GtkBox, Button, FileLauncher, Label, ListBoxRow, Orientation, Picture, Window,
};

use crate::i18n::gettext;
use crate::telegram::messages::{MessageItem, VideoAttachment};

use super::message_list::MessageRow;
use super::{MessageAction, MessageActionHandler};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum VideoDownloadUiState {
    ReadyToOpen,
    Downloading,
    NeedsDownload,
}

pub(super) fn classify_video_download_state(
    is_downloading_completed: bool,
    is_downloading_active: bool,
    local_path: Option<&str>,
    file_id: i64,
    active_downloads: &HashSet<i64>,
) -> VideoDownloadUiState {
    let is_active = file_id > 0
        && !is_downloading_completed
        && (active_downloads.contains(&file_id) || is_downloading_active);
    let has_path = local_path.map(str::trim).is_some_and(|path| !path.is_empty());

    if is_downloading_completed && has_path {
        VideoDownloadUiState::ReadyToOpen
    } else if is_active {
        VideoDownloadUiState::Downloading
    } else {
        VideoDownloadUiState::NeedsDownload
    }
}

pub(super) struct VideoWidgets {
    pub(super) container: GtkBox,
    pub(super) thumbnail: Picture,
    pub(super) thumbnail_path: Rc<RefCell<Option<String>>>,
    pub(super) meta: Label,
    pub(super) open_button: Button,
    pub(super) cancel_button: Button,
    pub(super) path: Rc<RefCell<Option<String>>>,
}

pub(super) fn build_video_widgets(
    row_widget: &ListBoxRow,
    current_message: &Rc<RefCell<MessageItem>>,
    action_handler: Option<MessageActionHandler>,
    active_video_downloads: &Rc<RefCell<HashSet<i64>>>,
) -> VideoWidgets {
    let container = GtkBox::new(Orientation::Vertical, 4);
    container.set_halign(Align::Start);
    container.add_css_class("message-video");

    let thumbnail = Picture::new();
    thumbnail.set_can_shrink(true);
    thumbnail.set_content_fit(gtk4::ContentFit::Contain);
    thumbnail.set_visible(false);

    let meta = Label::new(None);
    meta.set_xalign(0.0);
    meta.add_css_class("dim-label");
    meta.add_css_class("caption");

    let controls = GtkBox::new(Orientation::Horizontal, 6);
    controls.set_halign(Align::Start);

    let open_button = Button::with_label(&gettext("Download video"));
    open_button.set_halign(Align::Start);
    open_button.set_sensitive(false);

    let cancel_button = Button::with_label(&gettext("Cancel download"));
    cancel_button.set_halign(Align::Start);
    cancel_button.set_visible(false);

    let action_handler_cell: Rc<RefCell<Option<MessageActionHandler>>> =
        Rc::new(RefCell::new(action_handler));
    let video_path: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let video_path_for_click = video_path.clone();
    let row_for_launcher = row_widget.clone();
    let current_message_for_click = current_message.clone();
    let action_handler_for_click = action_handler_cell.clone();
    let active_downloads_for_click = active_video_downloads.clone();
    let button_for_click = open_button.clone();
    let cancel_button_for_click = cancel_button.clone();
    open_button.connect_clicked(move |_| {
        let path = video_path_for_click.borrow().clone();
        if let Some(path) = path {
            let file = gio::File::for_path(Path::new(&path));
            let launcher = FileLauncher::new(Some(&file));
            let parent_window = row_for_launcher
                .root()
                .and_then(|root| root.downcast::<Window>().ok());
            launcher.launch(parent_window.as_ref(), gio::Cancellable::NONE, |res| {
                if let Err(err) = res {
                    eprintln!("Could not open video file: {err}");
                }
            });
            return;
        }

        let msg = current_message_for_click.borrow().clone();
        let Some(video) = msg.video.as_ref() else {
            return;
        };
        if video.file_id <= 0 {
            return;
        }
        active_downloads_for_click.borrow_mut().insert(video.file_id);
        button_for_click.set_label(&gettext("Downloading…"));
        button_for_click.set_sensitive(false);
        cancel_button_for_click.set_visible(true);
        cancel_button_for_click.set_sensitive(true);
        if let Some(handler) = action_handler_for_click.borrow().as_ref() {
            handler(MessageAction::DownloadVideo, msg);
        }
    });

    let current_message_for_cancel = current_message.clone();
    let action_handler_for_cancel = action_handler_cell;
    let active_downloads_for_cancel = active_video_downloads.clone();
    let open_button_for_cancel = open_button.clone();
    let cancel_button_for_cancel = cancel_button.clone();
    cancel_button.connect_clicked(move |_| {
        let msg = current_message_for_cancel.borrow().clone();
        let Some(video) = msg.video.as_ref() else {
            return;
        };
        if video.file_id > 0 {
            active_downloads_for_cancel.borrow_mut().remove(&video.file_id);
            open_button_for_cancel.set_label(&gettext("Download video"));
            open_button_for_cancel.set_sensitive(true);
        }
        cancel_button_for_cancel.set_visible(false);
        cancel_button_for_cancel.set_sensitive(false);
        if let Some(handler) = action_handler_for_cancel.borrow().as_ref() {
            handler(MessageAction::CancelVideoDownload, msg);
        }
    });

    controls.append(&open_button);
    controls.append(&cancel_button);

    container.append(&thumbnail);
    container.append(&meta);
    container.append(&controls);

    VideoWidgets {
        container,
        thumbnail,
        thumbnail_path: Rc::new(RefCell::new(None)),
        meta,
        open_button,
        cancel_button,
        path: video_path,
    }
}

pub(super) fn format_video_duration(seconds: i32) -> String {
    let total = seconds.max(0);
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

pub(super) fn update_video_display(
    row: &MessageRow,
    message: &MessageItem,
    active_video_downloads: &Rc<RefCell<HashSet<i64>>>,
) {
    let Some(video): Option<&VideoAttachment> = message.video.as_ref() else {
        row.video_container.set_visible(false);
        row.video_thumbnail
            .set_paintable(None::<&gtk4::gdk::Paintable>);
        row.video_thumbnail.set_visible(false);
        row.video_open_button.set_sensitive(false);
        row.video_cancel_button.set_visible(false);
        row.video_cancel_button.set_sensitive(false);
        *row.video_thumbnail_path.borrow_mut() = None;
        *row.video_path.borrow_mut() = None;
        return;
    };

    row.video_container.set_visible(true);

    if video.is_downloading_completed {
        active_video_downloads.borrow_mut().remove(&video.file_id);
    } else if video.is_downloading_active && video.file_id > 0 {
        active_video_downloads.borrow_mut().insert(video.file_id);
    }

    let state = {
        let active = active_video_downloads.borrow();
        classify_video_download_state(
            video.is_downloading_completed,
            video.is_downloading_active,
            video.local_path.as_deref(),
            video.file_id,
            &active,
        )
    };

    let state_label = match state {
        VideoDownloadUiState::ReadyToOpen => gettext("Downloaded"),
        VideoDownloadUiState::Downloading => gettext("Downloading…"),
        VideoDownloadUiState::NeedsDownload => gettext("Not downloaded"),
    };
    let duration_str = format_video_duration(video.duration);
    let meta_text = if video.width > 0 && video.height > 0 {
        format!(
            "{} · {} · {}×{} · {}",
            gettext("Video"),
            duration_str,
            video.width,
            video.height,
            state_label
        )
    } else {
        format!("{} · {} · {}", gettext("Video"), duration_str, state_label)
    };
    row.video_meta.set_text(&meta_text);

    if let Some(thumb_path) = video.thumbnail_path.as_deref().filter(|p| !p.is_empty()) {
        if row.video_thumbnail_path.borrow().as_deref() != Some(thumb_path) {
            match gtk4::gdk::Texture::from_filename(thumb_path) {
                Ok(texture) => {
                    let w = video.width.max(1) as f64;
                    let h = video.height.max(1) as f64;
                    let scale = 1.0_f64.min(340.0 / w).min(240.0 / h);
                    row.video_thumbnail.set_size_request(
                        (w * scale).round() as i32,
                        (h * scale).round() as i32,
                    );
                    row.video_thumbnail.set_paintable(Some(&texture));
                    row.video_thumbnail.set_visible(true);
                    *row.video_thumbnail_path.borrow_mut() = Some(thumb_path.to_owned());
                }
                Err(_) => {
                    row.video_thumbnail
                        .set_paintable(None::<&gtk4::gdk::Paintable>);
                    row.video_thumbnail.set_visible(false);
                    *row.video_thumbnail_path.borrow_mut() = None;
                }
            }
        }
    } else {
        row.video_thumbnail
            .set_paintable(None::<&gtk4::gdk::Paintable>);
        row.video_thumbnail.set_visible(false);
        *row.video_thumbnail_path.borrow_mut() = None;
    }

    match state {
        VideoDownloadUiState::ReadyToOpen => {
            let path = video.local_path.as_deref().unwrap_or_default().to_owned();
            *row.video_path.borrow_mut() = Some(path);
            row.video_open_button.set_label(&gettext("Open video"));
            row.video_open_button.set_sensitive(true);
            row.video_cancel_button.set_visible(false);
            row.video_cancel_button.set_sensitive(false);
        }
        VideoDownloadUiState::Downloading => {
            *row.video_path.borrow_mut() = None;
            row.video_open_button.set_label(&gettext("Downloading…"));
            row.video_open_button.set_sensitive(false);
            row.video_cancel_button.set_visible(true);
            row.video_cancel_button.set_sensitive(true);
        }
        VideoDownloadUiState::NeedsDownload => {
            *row.video_path.borrow_mut() = None;
            row.video_open_button.set_label(&gettext("Download video"));
            row.video_open_button.set_sensitive(video.file_id > 0);
            row.video_cancel_button.set_visible(false);
            row.video_cancel_button.set_sensitive(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_video_download_state, format_video_duration, VideoDownloadUiState};
    use std::collections::HashSet;

    #[test]
    fn formats_video_duration_cleanly() {
        assert_eq!(format_video_duration(0), "00:00");
        assert_eq!(format_video_duration(84), "01:24");
        assert_eq!(format_video_duration(3665), "1:01:05");
    }

    #[test]
    fn classifies_video_download_states_accurately() {
        let mut active = HashSet::new();
        active.insert(101);

        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::Downloading
        );
        assert_eq!(
            classify_video_download_state(false, true, None, 202, &active),
            VideoDownloadUiState::Downloading
        );
        assert_eq!(
            classify_video_download_state(false, false, None, 202, &active),
            VideoDownloadUiState::NeedsDownload
        );
        assert_eq!(
            classify_video_download_state(true, false, Some("/tmp/clip.mp4"), 101, &active),
            VideoDownloadUiState::ReadyToOpen
        );
    }

    #[test]
    fn removing_stopped_file_id_reverts_state_to_needs_download() {
        let mut active = HashSet::new();
        active.insert(101);
        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::Downloading
        );

        active.remove(&101);
        assert_eq!(
            classify_video_download_state(false, false, None, 101, &active),
            VideoDownloadUiState::NeedsDownload
        );
    }
}