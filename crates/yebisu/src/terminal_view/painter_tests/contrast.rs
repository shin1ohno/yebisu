//! Issue 173: terminal text is readable in every theme.
use super::*;
use crate::{
    terminal_contrast::{MINIMUM, ratio},
    theme_picker::SUPPORTED,
};

fn colored(fg: u32, bg: u32, modifier: u16) -> CellData {
    CellData {
        fg,
        bg,
        modifier,
        ..cell("a")
    }
}

/// ANSI colour `n` as a cell holds it, and colour `n` of 256.
fn ansi(n: u32) -> u32 {
    n + 1
}
fn indexed(n: u32) -> u32 {
    (1 << 24) | n
}

#[test]
fn issue_173_every_theme_draws_coloured_text_readably() {
    for palette in SUPPORTED {
        let theme = Theme::from_palette(*palette);
        for (cell, background) in [
            (colored(ansi(4), ansi(2), 0), theme.palette[2]),
            (colored(ansi(4), ansi(2), REVERSED), theme.palette[4]),
            (colored(ansi(8), 0, 0), theme.background),
            (colored(ansi(8), 0, DIM), theme.background),
            (colored(indexed(16), 0, 0), theme.background),
            (colored(indexed(17), 0, 0), theme.background),
            (colored(0, indexed(231), 0), theme.palette[231]),
            (colored(0, indexed(244), 0), theme.palette[244]),
        ] {
            let (fg, bg) = cell_colors(&cell, &theme);
            assert_eq!(bg, background, "the background moved: {cell:?}");
            assert_eq!(cell_background(&cell, &theme), bg);
            assert!(
                ratio(fg, bg) >= MINIMUM,
                "{} on {bg:06x}: {fg:06x} is {:.2} to 1",
                palette.key(),
                ratio(fg, bg)
            );
        }
        // Readable already: exactly the colour the program chose.
        let red = colored(ansi(1), 0, 0);
        assert!(ratio(theme.palette[1], theme.background) > MINIMUM);
        assert_eq!(cell_colors(&red, &theme).0, theme.palette[1]);
        // Concealed on purpose, by the attribute or by the same colour twice.
        for hidden in [
            colored(ansi(4), ansi(2), HIDDEN),
            colored(ansi(4), ansi(4), 0),
            colored(ansi(0), ansi(0), 0),
            colored(ansi(4), ansi(4), DIM),
            colored(ansi(4), ansi(4), REVERSED),
            colored((2 << 24) | theme.background, 0, 0),
        ] {
            let (fg, bg) = cell_colors(&hidden, &theme);
            // Dimming rounds each channel down by one at most.
            let close = [16, 8, 0]
                .into_iter()
                .all(|shift| ((fg >> shift) & 0xff).abs_diff((bg >> shift) & 0xff) <= 1);
            assert!(close, "{hidden:?} is revealed: {fg:06x} on {bg:06x}");
        }
        // Drawing meets the colours beside it, so it keeps its own.
        for symbol in ["│", "█", "░", "⣿", "◢", "\u{e0b0}", "\u{1fb15}"] {
            let drawing = CellData {
                symbol: symbol.into(),
                ..colored(ansi(4), ansi(2), 0)
            };
            assert_eq!(
                cell_colors(&drawing, &theme),
                (theme.palette[4], theme.palette[2]),
                "{symbol}"
            );
        }
    }
}

#[test]
fn issue_173_text_keeps_its_side_of_the_background() {
    use crate::terminal_contrast::readable;
    // Darker than its light background stays darker, and the reverse.
    let blue = readable(0x81a1c1, 0xa3be8c);
    assert!(blue & 0xff < 0xc1 && blue != 0, "{blue:06x} lost its hue");
    let grey = readable(0x4c566a, 0x101419);
    assert!(grey & 0xff > 0x6a && grey != 0xffffff, "{grey:06x}");
    // Even where the other side has room as well.
    let (above, below) = (readable(0x909090, 0x808080), readable(0x707070, 0x808080));
    assert!(
        above & 0xff > 0x90 && below & 0xff < 0x70,
        "{above:06x}, {below:06x}"
    );
    for bg in (0..=0xff).map(|level| level * 0x010101) {
        for fg in (0..=0xff).step_by(5).map(|level| level * 0x010101) {
            let shown = readable(fg, bg);
            assert!(ratio(shown, bg) >= MINIMUM, "{fg:06x} on {bg:06x}");
        }
    }
}
