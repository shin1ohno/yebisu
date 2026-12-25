use super::*;
use crate::index::{
    tests::{line, ok},
    unit::{Folded, MOST, Unit},
};

fn cuts(lines: &[Line]) -> Vec<Cut> {
    let mut cutter = Cutter::default();
    let mut cuts = Vec::new();
    for line in lines {
        cutter.push(line, |cut| cuts.push(cut));
    }
    cuts.extend(cutter.finish());
    assert!(cutter.finish().is_none());
    cuts
}

fn folded(text: &str) -> String {
    let mut out = String::new();
    fold(text, &mut out);
    out
}

#[test]
fn a_unit_ends_when_it_is_full_or_old() {
    let words = "sixteen letters. ".repeat(6);
    let full: Vec<Line> = (0..300).map(|at| line(1, at, at, &words, true)).collect();
    let lines: Vec<u32> = cuts(&full).iter().map(|cut| cut.lines).collect();
    assert_eq!(lines, [92, 92, 92, 24]);
    // A line every ten minutes, of a hundred bytes each: an hour does not make
    // a unit worth its frame, a day ends any.
    let slow = |step: u64, text: &str| -> Vec<u32> {
        let lines = (0..200).map(|at| line(1, at * step, at, text, false));
        cuts(&lines.collect::<Vec<_>>())
            .iter()
            .map(|cut| cut.lines)
            .collect()
    };
    assert_eq!(slow(600_000, &words)[..2], [12, 12]);
    assert_eq!(slow(600_000, "tick"), [145, 55]);
    // Text that folds to nothing, and lines without text, end one too.
    let frame: Vec<Line> = (0..5_000)
        .map(|at| line(1, at, at, "─────", true))
        .collect();
    assert_eq!(cuts(&frame)[0].lines, 2_048);
    let wide = "─".repeat(2_000);
    let frame: Vec<Line> = (0..20).map(|at| line(1, at, at, &wide, true)).collect();
    assert_eq!(cuts(&frame)[0].lines, 6);
}

#[test]
fn a_unit_covers_the_moments_of_what_runs_into_it() {
    let words = "x".repeat(8_200);
    let late = [
        line(1, 5_000, 1, &words, true),
        line(1, 3_000, 2, "b", true),
    ];
    let spans: Vec<(u64, u64)> = cuts(&late)
        .iter()
        .map(|cut| (cut.first.0, cut.last.0))
        .collect();
    assert_eq!(spans, [(5_000, 5_000), (3_000, 5_000)]);
    let apart = [
        line(1, 5_000, 1, &words, false),
        line(1, 3_000, 2, "b", true),
    ];
    let second = cuts(&apart).pop().map(|cut| (cut.first.0, cut.last.0));
    assert_eq!(second, Some((3_000, 3_000)));
}

#[test]
fn a_long_line_is_cut_where_folding_does_not_notice() {
    let texts = [
        "か\u{3099}".repeat(5_000),
        "e\u{301}\u{302} > ".repeat(3_000),
        "한\u{11a8}ﾊﾟ|".repeat(3_000),
        format!("a{}", "\u{301}".repeat(20_000)),
        "\u{301}".repeat(20_000),
        "─".repeat(9_000),
        "ab ".repeat(9_000),
    ];
    for (number, text) in texts.iter().enumerate() {
        let mut rest = text.as_str();
        let mut parts = String::new();
        while !rest.is_empty() {
            let (part, after) = rest.split_at(cut_at(rest, PIECE));
            assert!(!part.is_empty() && part.len() <= PIECE);
            fold(part, &mut parts);
            rest = after;
        }
        assert!(parts == folded(text), "{number}");
    }
}

/// Rows that hold nothing but signs hand on two of them, not all.
#[test]
fn rows_of_signs_do_not_pile_up() {
    let mut rows = vec![line(1, 0, 0, "a letter", true)];
    rows.extend((1..30_000).map(|at| line(1, at, at, "| > |", true)));
    let largest = cuts(&rows).iter().map(|cut| cut.content.len()).max();
    assert!(largest < Some(40_000), "{largest:?}");
}

/// U+FDFA is three bytes and folds to thirty.
#[test]
fn text_that_grows_makes_no_larger_units() {
    let mut largest = 0;
    let mut text = String::new();
    for c in '\0'..=char::MAX {
        text.clear();
        text.push(c);
        largest = largest.max(folded(&text).len() / c.len_utf8());
    }
    assert!((10..GROWS).contains(&largest), "{largest}");
    let long = "\u{fdfa}".repeat(6_000);
    let mut lines = vec![line(1, 0, 0, &long, true)];
    lines.extend((0..90).map(|at| line(1, at, at, &long[..at as usize * 9], true)));
    let mut text = String::new();
    for cut in cuts(&lines) {
        let unit = ok(Unit::read(cut.content, cut.lines as usize, cut.first));
        let mut folded = Folded::default();
        ok(unit.fold(&mut folded));
        text.push_str(&folded.text[folded.own..]);
    }
    let whole: String = lines.iter().map(|line| folded(&line.text)).collect();
    assert!(text == whole);
}

/// The most that a unit can take: long steps in every column, and a long line
/// at its end.
#[test]
fn no_unit_is_too_large_to_be_read() {
    let far = |at: usize| [0, u64::MAX / 2][at % 2];
    let mut lines: Vec<Line> = (0..LINES)
        .map(|at| line(1, 1 << 40, far(at), "─────", true))
        .collect();
    for (at, line) in lines.iter_mut().enumerate() {
        line.until = Moment(far(at + 1));
    }
    lines[LINES - 1].text = "─ ".repeat(PIECE / 4);
    let cuts = cuts(&lines);
    assert!(cuts.len() == 1 && cuts[0].content.len() < MOST);
    assert!(cuts[0].content.len() > 80 << 10);
    let cut = &cuts[0];
    ok(Unit::read(
        cut.content.clone(),
        cut.lines as usize,
        cut.first,
    ));
}
