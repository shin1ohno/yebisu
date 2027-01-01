use super::*;

fn gap(cause: GapCause, from: u64, to: u64, lines: Option<u64>) -> Gap {
    Gap {
        cause,
        from: Moment(from),
        to: Moment(to),
        lines,
    }
}

#[test]
fn a_loss_that_goes_on_is_one_loss() {
    use GapCause::{RecorderDown, ScreensOnly, Unexplained};
    let looks = |from, to| gap(ScreensOnly, from, to, None);
    let night: Vec<Gap> = (0..50).map(|n| looks(n * 600, (n + 1) * 600)).collect();
    assert_eq!(Gap::joined(night), [looks(0, 30_000)]);
    // In any order, with another cause in between, and not where there was a break.
    let found = Gap::joined(vec![
        looks(200, 300),
        gap(RecorderDown, 100, 250, None),
        looks(0, 200),
        looks(301, 400),
    ]);
    let expected = [
        looks(0, 300),
        gap(RecorderDown, 100, 250, None),
        looks(301, 400),
    ];
    assert_eq!(found, expected);
    // What certainly nobody printed is not put to what may be lost.
    let certain = [
        gap(RecorderDown, 0, 5, Some(0)),
        gap(RecorderDown, 5, 9, None),
    ];
    assert_eq!(Gap::joined(certain.to_vec()), certain);
    let counted = vec![
        gap(Unexplained, 0, 5, Some(2)),
        gap(Unexplained, 3, 4, Some(1)),
    ];
    assert_eq!(Gap::joined(counted), [gap(Unexplained, 0, 5, Some(3))]);
}
