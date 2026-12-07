use super::chat_row::format_unread_count;

#[test]
fn formats_large_unread_counts_compactly() {
    assert_eq!(format_unread_count(0), "0");
    assert_eq!(format_unread_count(99), "99");
    assert_eq!(format_unread_count(100), "99+");
}
