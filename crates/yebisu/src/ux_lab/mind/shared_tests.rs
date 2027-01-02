use super::taken_for;

/// The rows are read from the answers upwards, so the last one comes first.
#[test]
fn an_overlooked_row_is_taken_for_the_one_read_before_it() {
    assert_eq!(taken_for(&[false, false, false]), [0, 1, 2]);
    assert_eq!(taken_for(&[false, true, false]), [0, 2, 2]);
    assert_eq!(taken_for(&[true, true, false]), [2, 2, 2]);
    assert_eq!(taken_for(&[true, false, true]), [1, 1, 2]);
    assert!(taken_for(&[]).is_empty());
}
