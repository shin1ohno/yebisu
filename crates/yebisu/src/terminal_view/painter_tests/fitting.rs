//! Every symbol stays in its cells, unscaled when it fits, on one baseline.
use super::{stub_text::paint_row, *};

const CELL: f32 = 8.4;

#[track_caller]
fn close(a: Pixels, b: f32) {
    assert!((f32::from(a) - b).abs() < 0.01, "{a:?} is not {b}");
}

#[test]
fn issue_468_a_one_cell_emoji_leaves_the_next_character_visible() {
    let painter = paint_row(
        &[Some("🕹"), Some("a"), Some("漢"), None, Some("🕹")],
        font("SauceCodePro Nerd Font Mono"),
    );
    let [emoji, letter, kanji, last] = painter.painted_glyphs[..] else {
        panic!("{:?}", painter.painted_glyphs);
    };
    close(emoji.baseline.x, 0.);
    close(emoji.width, CELL);
    assert!(emoji.font_size < px(14.), "drawn smaller, not cropped");
    close(letter.baseline.x, CELL);
    assert_eq!(letter.font_size, px(14.));
    close(kanji.baseline.x, 2. * CELL);
    assert_eq!((kanji.font_size, kanji.width), (px(14.), px(14.)));
    // Nothing follows the last column to spill into.
    close(last.width, CELL);

    // A blank after it is room no character needs: the emoji stays legible.
    let painter = paint_row(
        &[Some("🕹"), Some(" "), Some("a"), Some("🚀"), None],
        font("SauceCodePro Nerd Font Mono"),
    );
    let [emoji, letter, wide] = painter.painted_glyphs[..] else {
        panic!("{:?}", painter.painted_glyphs);
    };
    close(emoji.width, 2. * CELL);
    close(letter.baseline.x, 2. * CELL);
    close(wide.width, 2. * CELL);
}

#[test]
fn issue_271_icons_keep_the_terminal_fonts_size_and_columns() {
    let chosen = font("JetBrainsMono Nerd Font Mono");
    let painter = paint_row(
        &[
            Some("\u{f1c0}"),
            Some("\u{f0e7}"),
            Some("\u{f0e4}"),
            Some(" "),
        ],
        chosen.clone(),
    );
    assert_eq!(painter.config, Some(chosen));
    let shaped = painter.glyphs.iter().collect::<Vec<_>>();
    assert_eq!(shaped.len(), 3);
    for (_, symbol, line) in shaped {
        assert_eq!(line.font_size, px(14.), "{symbol:?}");
    }
    assert_eq!(painter.painted_glyphs.len(), 3);
    for (column, icon) in painter.painted_glyphs.iter().enumerate() {
        assert_eq!(icon.font_size, px(14.), "icon {column} is rescaled");
        close(icon.baseline.x, column as f32 * CELL);
    }
}

#[test]
fn issue_132_kanji_from_a_fallback_font_share_the_latin_baseline() {
    let mut row = vec![Some("A"), Some("B"), Some("C")];
    for symbol in ["日", "本", "語"] {
        row.extend([Some(symbol), None]);
    }
    row.extend([Some("D"), Some("E"), Some("F")]);
    let painter = paint_row(&row, font("SauceCodePro Nerd Font Mono"));
    let origins = painter
        .painted_glyphs
        .iter()
        .map(|glyph| glyph.baseline)
        .collect::<Vec<_>>();
    assert_eq!(origins.len(), 9);
    // The terminal face's 0.984 and 0.273 em, centred in the 20 pt row.
    close(
        origins[0].y,
        (20. - 14. * (0.984 + 0.273)) / 2. + 14. * 0.984,
    );
    for origin in &origins {
        assert_eq!(origin.y, origins[0].y, "{origins:?}");
    }
}

/// Where a painted glyph's ink starts and ends, given its ink at 14 pt.
fn ink(glyph: fit::Fitted, left: f32, right: f32) -> (f32, f32) {
    let scale = glyph.font_size / px(14.);
    let x = f32::from(glyph.baseline.x);
    (x + left * scale, x + right * scale)
}

#[test]
fn issue_138_circled_numerals_from_a_fallback_font_stay_in_their_cells() {
    let painter = paint_row(
        &[
            Some("①"),
            Some("A"),
            Some("②"),
            Some("A"),
            Some("⏺"),
            Some("A"),
        ],
        font("SauceCodePro Nerd Font Mono"),
    );
    let glyphs = &painter.painted_glyphs;
    assert_eq!(glyphs.len(), 6);
    // The last is wide in ink alone: its advance fits the cell.
    for (column, (left, right)) in [(0, (0.5, 13.5)), (2, (0.5, 13.5)), (4, (0., 13.))] {
        let (start, end) = ink(glyphs[column], left, right);
        let cell = column as f32 * CELL;
        assert!(
            start >= cell - 0.01 && end <= cell + CELL + 0.01,
            "column {column}: ink from {start} to {end}"
        );
        // As large as the cell allows, not shrunk by its empty margins.
        assert!(end - start > CELL - 0.01, "column {column} is too small");
        let letter = glyphs[column + 1];
        close(letter.baseline.x, cell + CELL);
        assert_eq!(letter.font_size, px(14.));
    }
}

#[test]
fn issue_851_a_symbol_the_font_draws_two_cells_wide_keeps_to_its_own() {
    let painter = paint_row(
        &[
            Some("●"),
            Some("a"),
            Some("↑"),
            Some("1"),
            Some("●"),
            None,
            Some("b"),
        ],
        font("Iosevka"),
    );
    let [dot, _, arrow, one, wide, _] = painter.painted_glyphs[..] else {
        panic!("{:?}", painter.painted_glyphs);
    };
    let (start, end) = ink(dot, 1., 13.);
    assert!(start.abs() < 0.01 && (end - CELL).abs() < 0.01, "{dot:?}");
    // Narrow ink in a wide advance moves to the middle at its full size.
    assert_eq!(arrow.font_size, px(14.));
    let (start, end) = ink(arrow, 5., 11.);
    assert!((start + end - 5. * CELL).abs() < 0.01, "{arrow:?}");
    close(one.baseline.x, 3. * CELL);
    // The host gave this one both cells.
    assert_eq!(wide.font_size, px(14.));
    close(wide.baseline.x, 4. * CELL);
}

/// The fit leaves alone what only seems too wide.
#[test]
fn issue_851_accents_and_joining_lines_keep_their_size() {
    let painter = paint_row(
        &[Some("é"), Some("é"), Some("╭"), Some("a")],
        font("Iosevka"),
    );
    for (column, glyph) in painter.painted_glyphs.iter().enumerate() {
        assert_eq!(glyph.font_size, px(14.), "column {column}");
        close(glyph.baseline.x, column as f32 * CELL);
    }
}
