use super::*;
use crate::{index::tests::line, normal::fold};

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
    ];
    for (number, text) in texts.iter().enumerate() {
        let mut rest = text.as_str();
        let mut parts = String::new();
        while !rest.is_empty() {
            let (part, after) = rest.split_at(cut_at(rest));
            assert!(!part.is_empty() && part.len() <= PIECE);
            fold(part, &mut parts);
            rest = after;
        }
        assert!(parts == folded(text), "{number}");
    }
}
