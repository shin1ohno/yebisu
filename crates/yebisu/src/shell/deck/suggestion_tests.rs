//! A reason that does not fit says so.
use super::whole_lines;

#[test]
fn a_cut_reason_ends_in_a_whole_line() {
    assert_eq!(whole_lines(2, 75., 24.), (2, false));
    assert_eq!(whole_lines(3, 75., 24.), (3, false));
    assert_eq!(whole_lines(4, 75., 24.), (3, true));
    assert_eq!(whole_lines(4, 20., 24.), (0, true));
}
