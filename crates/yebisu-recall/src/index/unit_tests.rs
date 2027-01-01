use super::*;
use crate::index::tests::{Dice, ok};

fn spot(at: u64, seq: u64, until: u64) -> Spot {
    Spot {
        at: Moment(at),
        seq,
        until: Moment(until),
    }
}

fn sample() -> (Vec<(usize, Goes, Spot)>, &'static str) {
    let lines = vec![
        (4, Goes::Joins, spot(1_000, 7, 2_000)),
        (0, Goes::On, spot(400, 9, 400)),
        (9, Goes::Ends, spot(u64::MAX, u64::MAX, 0)),
        (3, Goes::Joins, spot(0, 0, u64::MAX)),
    ];
    (lines, "a > 検索のend")
}

#[test]
fn a_unit_comes_back() {
    let (lines, text) = sample();
    let content = write(">で", &lines, text, Moment(900));
    let unit = ok(Unit::read(content.clone(), 4, Moment(900)));
    let spots: Vec<Spot> = lines.iter().map(|line| line.2).collect();
    assert_eq!(ok(unit.spots()), spots);
    assert_eq!(
        (0..4).map(|line| unit.line(line)).collect::<Vec<_>>(),
        ["a > ", "", "検索の", "end"]
    );
    assert_eq!((unit.line(4), unit.goes(4)), ("", Goes::Ends));
    let mut folded = Folded::default();
    ok(unit.fold(&mut folded));
    assert_eq!((folded.text.as_str(), folded.own), ("でa検索の\nend", 3));
    let parts: Vec<&str> = folded
        .lines
        .iter()
        .map(|line| &folded.text[line.clone()])
        .collect();
    assert_eq!(parts, ["a", "", "検索の", "end"]);
    let mut marked = String::new();
    unit.mark(&mut marked);
    assert_eq!(marked, ">でa>検索の\nend");
    assert!(Unit::read(content, 3, Moment(900)).is_err());
}

#[test]
fn damage_is_an_error_or_another_text() {
    let (lines, text) = sample();
    let good = write("で", &lines, text, Moment(900));
    let mut dice = Dice(3);
    for _ in 0..40_000 {
        let mut content = good.clone();
        content.truncate(good.len() - dice.below(3) * dice.below(8));
        for _ in 0..dice.below(4) {
            let at = dice.below(content.len());
            content[at] = dice.below(256) as u8;
        }
        if let Ok(unit) = Unit::read(content, 4, Moment(900)) {
            let mut folded = Folded::default();
            ok(unit.fold(&mut folded));
            assert_eq!(folded.lines.len(), 4);
            assert!(
                folded
                    .lines
                    .iter()
                    .all(|line| folded.text.get(line.clone()).is_some())
            );
            assert!(unit.spots().is_err() || unit.len() == 4);
        }
    }
}
