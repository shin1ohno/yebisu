use super::*;

fn bad(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Bad(why) if why.contains(says)),
        "{found:?}, not {says}"
    );
}
fn open(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Open(why) if why.contains(says)),
        "{found:?}, not {says}"
    );
}

const CELL: f32 = 8.0;

/// The row as a right terminal paints it, from `column` on.
fn columns(column: u16) -> Vec<(char, u16)> {
    let mut next = column;
    let letters = WIDE.chars();
    letters
        .map(|letter| {
            let at = next;
            next += if letter == ' ' { 1 } else { 2 };
            (letter, at)
        })
        .collect()
}

fn glyphs(change: impl Fn(&mut Glyph)) -> Vec<(char, Option<Glyph>)> {
    let letters = WIDE.chars().filter(|letter| *letter != ' ');
    let mut all: Vec<_> = letters
        .map(|letter| {
            let glyph = Glyph {
                advance: 14.0,
                left: 0.5,
                right: 13.5,
            };
            (letter, Some(glyph))
        })
        .collect();
    if let Some((_, Some(last))) = all.last_mut() {
        change(last);
    }
    all
}

#[test]
fn each_wide_character_has_two_cells() {
    let right = widths(&columns(3), &glyphs(|_| {}), CELL);
    assert!(
        right.is_good() && right.text().contains("9 characters"),
        "{right:?}"
    );
    let mut shifted = columns(3);
    shifted[2].1 += 1;
    bad(
        &widths(&shifted, &glyphs(|_| {}), CELL),
        "in column 8, not 7",
    );
    let narrow: Vec<_> = (3..)
        .zip(WIDE.chars())
        .map(|(at, letter)| (letter, at))
        .collect();
    bad(
        &widths(&narrow, &glyphs(|_| {}), CELL),
        "in column 4, not 5",
    );
    for (change, says) in [
        (
            (|glyph| glyph.advance = 7.9) as fn(&mut Glyph),
            "0.99 cells",
        ),
        (|glyph| glyph.advance = 17.0, "2.12 cells"),
        (|glyph| glyph.right = 17.0, "out of its two cells"),
        (|glyph| glyph.left = -2.0, "out of its two cells"),
    ] {
        bad(&widths(&columns(3), &glyphs(change), CELL), says);
    }
    let mut missing = glyphs(|_| {});
    missing[0].1 = None;
    bad(&widths(&columns(3), &missing, CELL), "no font draws");
}

#[test]
fn memory_is_measured_by_ipados_alone() {
    assert!(
        footprint(Some(90_000_000))
            .text()
            .starts_with("phys_footprint, 90000000")
    );
    bad(&footprint(Some(0)), "is 0");
    open(&footprint(None), "only iPadOS");
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert!(tool(sha).is_good());
    bad(&tool("unknown"), "unknown");
    bad(&tool(&format!("{sha}-dirty")), "-dirty");
}

/// The sizes are those of the arm64 build on the iPad, not of this machine.
#[test]
fn a_cells_size_counts_on_the_ipad_only() {
    for (name, model) in MODEL {
        let found = layout(name, Environment::Device, "aarch64");
        assert!(
            found.is_good() && found.text().contains(&format!("has {model}")),
            "{found:?}"
        );
        open(&layout(name, Environment::Simulator, "aarch64"), "no iPad");
        open(&layout(name, Environment::HostTest, "x86_64"), "no iPad");
        open(&layout(name, Environment::Mac, "aarch64"), "no iPad");
    }
}

/// The host has printed it, so a terminal that shows nothing of it is wrong.
#[gpui::test]
fn a_row_that_is_not_painted_is_a_failure(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let found = view.update(cx, |this, cx| cells(this, cx));
    bad(&found, "no row reads");
}
