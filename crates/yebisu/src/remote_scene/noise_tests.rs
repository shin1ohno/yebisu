use super::*;

#[test]
fn an_icon_shows_numbers_only() {
    for (text, count) in [
        ("", 0),
        ("  ", 0),
        ("0", 0),
        ("7", 7),
        ("99+", 99),
        ("123456789012", MAX_BADGE),
        ("•", 1),
        ("+", 1),
        ("new", 1),
        ("-3", 1),
    ] {
        assert_eq!(badge_count(text), count, "{text:?}");
    }
}
