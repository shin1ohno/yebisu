use super::*;

/// Looks for the edge of a pane `cols` wide; the questions and the refusals.
fn find(cols: u16, likely: &[u16]) -> (u16, usize, usize) {
    let (mut asked, mut refused) = (0, 0);
    let found = edge(likely, |col| {
        asked += 1;
        refused += usize::from(col >= cols);
        Ok(col < cols)
    });
    (found.unwrap_or_else(|e| panic!("{e}")), asked, refused)
}

#[test]
fn every_width_is_found() {
    for cols in (1..700).chain([MAX_COLS - 1, MAX_COLS]) {
        for likely in [&[][..], &[119], &[80, 119], &[300, 2, 119], &[0, 1]] {
            assert_eq!(find(cols, likely).0, cols, "{likely:?}");
        }
    }
}

#[test]
fn a_likely_width_takes_two_questions_and_one_refusal() {
    assert_eq!(find(119, &[119]), (119, 2, 1));
    let (_, asked, refused) = find(133, &[]);
    assert!(asked < 14 && refused < 9, "{asked} {refused}");
}

#[test]
fn a_pane_without_an_edge_or_without_columns_is_an_error() {
    assert!(edge(&[], |_| Ok(true)).is_err());
    assert!(edge(&[], |_| Ok(false)).is_err());
    assert!(edge(&[80], |_| Err(Error::Gone)).is_err());
}
