use super::*;

fn at(ms: u64) -> Moment {
    Moment(ms)
}

#[test]
fn a_single_loss_is_said_at_once_and_only_then() {
    let mut open = None;
    let gaps = follow(&mut open, Some((at(100), at(350))), at(350));
    assert_eq!(gaps, [gap(GapCause::FellBehind, at(100), at(350))]);
    assert_eq!(follow(&mut open, None, at(600)), []);
    assert_eq!(end(&mut open), None, "nothing is left to say");
}

#[test]
fn losses_in_a_row_are_said_now_and_then_without_a_hole() {
    let mut open = None;
    let mut gaps = Vec::new();
    for turn in 0..100 {
        let (from, to) = (at(turn * 250), at((turn + 1) * 250));
        gaps.extend(follow(&mut open, Some((from, to)), to));
    }
    gaps.extend(end(&mut open));
    assert_eq!(gaps.len(), 4);
    assert_eq!((gaps[0].from, gaps[3].to), (at(0), at(25_000)));
    assert!(gaps.windows(2).all(|two| two[0].to == two[1].from));
}

#[test]
fn a_quiet_time_ends_a_stretch() {
    let mut open = None;
    let _ = follow(&mut open, Some((at(0), at(250))), at(250));
    let _ = follow(&mut open, Some((at(250), at(500))), at(500));
    assert_eq!(follow(&mut open, None, at(1_000)), []);
    let rest = follow(&mut open, None, at(3_000));
    assert_eq!(rest, [gap(GapCause::FellBehind, at(250), at(500))]);
    // The next one is another stretch.
    let next = follow(&mut open, Some((at(9_000), at(9_250))), at(9_250));
    assert_eq!(next, [gap(GapCause::FellBehind, at(9_000), at(9_250))]);
}
