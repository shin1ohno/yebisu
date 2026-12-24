use super::*;
use crate::Style;
use unicode_width::UnicodeWidthChar;

/// Glyphs of `text`, a newline as its own glyph of no width.
pub(crate) fn glyphs(text: &str) -> Vec<Glyph> {
    text.chars()
        .map(|c| {
            let mut glyph = Glyph::new(&c.to_string(), Style::default(), false);
            glyph.width = u8::try_from(c.width().unwrap_or(0)).unwrap_or(0);
            glyph
        })
        .collect()
}

/// `width TAB text TAB row starts TAB caret places`, as another
/// implementation of the same rule wrote them.
#[test]
#[ignore = "needs a file of expected places"]
fn breaks_like_the_reference() {
    let path = std::env::var("BREAKS_TSV").unwrap_or_default();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let (mut seen, mut wrong, mut silent) = (0, 0, 0);
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let [width, text, starts, places] = parts[..] else {
            continue;
        };
        let text = text.replace("\\n", "\n").replace("\\\\", "\\");
        let expected: Vec<(u16, u16)> = places
            .split_whitespace()
            .filter_map(|place| place.split_once(','))
            .filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
            .collect();
        seen += 1;
        let got = rows(&glyphs(&text), Rule::Breaks, width.parse().unwrap_or(0));
        let Some(got) = got else {
            silent += 1;
            continue;
        };
        if got.carets != expected {
            wrong += 1;
            if wrong < 12 {
                let at = got.carets.iter().zip(&expected).position(|(a, b)| a != b);
                let marks: Vec<usize> = (0..got.count)
                    .filter_map(|row| got.carets.iter().position(|c| c.1 == row))
                    .collect();
                println!("mine {marks:?} units {:?}", units(&glyphs(&text)));
                println!(
                    "{width} {text:?} rows at bytes {starts}\n  differs at {at:?}: {:?} for {:?}",
                    at.and_then(|at| got.carets.get(at)),
                    at.and_then(|at| expected.get(at))
                );
            }
        }
    }
    println!("{seen} texts, {silent} silent, {wrong} differ");
    assert!(seen > 0 && wrong == 0);
}
