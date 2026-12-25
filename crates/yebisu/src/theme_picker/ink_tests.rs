use super::*;
use crate::{shell::style::tint::SELECTION, terminal::HIDDEN, theme_picker::Palette};

const DIM: u16 = 1 << 1;

fn cell(fg: u32, modifier: u16) -> CellData {
    CellData {
        symbol: "a".into(),
        fg,
        bg: 0,
        modifier,
        skip: false,
        hyperlink: None,
    }
}

/// What the painter puts under a selected cell with the background `ground`.
fn selected_ground(theme: &Theme, ground: u32) -> u32 {
    let tinted = mix(ground, theme.primary(), SELECTION.alpha);
    theme.selected.background.unwrap_or(tinted)
}

fn ink(theme: &Theme, cell: &CellData, selected: bool) -> u32 {
    let ground = selected_ground(theme, cell_colors(cell, theme).1);
    let under = Highlighted {
        ground,
        selected: true,
    };
    theme.ink(cell, selected.then_some(under))
}

/// Herdr issue 357: selected comments (palette 8) all but vanished.
#[test]
fn selected_text_stays_readable_on_the_selection_and_unselected_text_is_untouched() {
    for palette in crate::theme_picker::SUPPORTED {
        let theme = Theme::from_palette(*palette);
        let ground = selected_ground(&theme, theme.background);
        for fg in std::iter::once(0).chain((0..16).map(|index| 0x0100_0000 | index)) {
            for modifier in [0, DIM] {
                let cell = cell(fg, modifier);
                assert_eq!(ink(&theme, &cell, false), cell_colors(&cell, &theme).0);
                let ratio = ratio(ink(&theme, &cell, true), ground);
                assert!(ratio >= 3., "{palette:?} {fg:#x} {modifier}: {ratio}");
            }
        }
    }
}

#[test]
fn text_that_reads_on_the_selection_keeps_its_own_colour() {
    let theme = Theme::from_palette(Palette::OwnerDefault);
    let yellow = cell(0x0100_0003, 0);
    assert_eq!(ink(&theme, &yellow, true), theme.palette[3]);
}

#[test]
fn hidden_text_stays_hidden_when_selected() {
    let theme = Theme::default();
    assert_eq!(
        ink(&theme, &cell(0, HIDDEN), true),
        selected_ground(&theme, theme.background)
    );
}

#[test]
fn a_themes_own_selection_pair_is_used_as_chosen() {
    let theme = Theme {
        selected: Selected {
            background: Some(0x222222),
            foreground: Some(0x333333),
        },
        ..Theme::default()
    };
    assert_eq!(selected_ground(&theme, 0xabcdef), 0x222222);
    assert_eq!(ink(&theme, &cell(0x0100_0001, 0), true), 0x333333);
    // Text alone, unreadable on the app's tint, gives way.
    let theme = Theme {
        selected: Selected {
            background: None,
            foreground: Some(0x3e555f),
        },
        ..Theme::default()
    };
    let ground = selected_ground(&theme, theme.background);
    assert!(ratio(ink(&theme, &cell(0, 0), true), ground) >= 3.);
}
