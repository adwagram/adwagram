use super::message_list::is_emoji_only;
use super::video::{classify_video_download_state, format_video_duration, VideoDownloadUiState};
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

#[test]
fn recognizes_emoji_only_strings_but_not_emoji_surrounded_by_words() {
    assert!(is_emoji_only("👨‍👩‍👧‍👦❤️‍🔥🫶"));
    assert!(is_emoji_only("1️⃣"));
    assert!(!is_emoji_only("hello 😀"));
}
