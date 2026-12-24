//! The count beside the entry point.
use super::*;

#[test]
fn the_badge_stays_short() {
    assert_eq!(badge(1), "1");
    assert_eq!(badge(99), "99");
    assert_eq!(badge(100), "99+");
}
