//! A split, focused on either side: the neighbour is never drawn on or hit.
use super::*;

const LONG: &str = "となりのペインには出ない長い文章";

fn cells(text: &'static str) -> Vec<(&'static str, usize)> {
    text.char_indices()
        .map(|(at, c)| (&text[at..at + c.len_utf8()], 2))
        .collect()
}

/// What is drawn outside the pane that takes input.
fn outside(stage: &mut Stage<'_>) -> Vec<String> {
    let area = stage.area().map(f32::from);
    let mut drawn: Vec<_> = stage.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .map(|quad| {
                let shown = quad
                    .bounds
                    .intersect(&quad.content_mask.bounds)
                    .map(|value| value.0 / scale);
                (shown, format!("{shown:?} {:?}", quad.background))
            })
            .filter(|(b, _)| {
                b.origin.x < area.origin.x - 0.6
                    || b.origin.y < area.origin.y - 0.6
                    || b.origin.x + b.size.width > area.origin.x + area.size.width + 0.6
                    || b.origin.y + b.size.height > area.origin.y + area.size.height + 0.6
            })
            .map(|(_, text)| text)
            .collect()
    });
    drawn.sort();
    drawn
}

#[gpui::test]
fn a_split_keeps_the_composition_in_its_pane(cx: &mut TestAppContext) {
    for stacked in [false, true] {
        for second in [false, true] {
            Stage::both(cx, Layout::Split { stacked, second }, |stage| {
                let long = LONG.repeat(6);
                let long: &'static str = Box::leak(long.into_boxed_str());
                let end = long.encode_utf16().count();
                for (x, y) in [(3, 1), (-1, 1), (-2, -1), (0, -1)] {
                    stage.show("ab 日本", x, y);
                    let before = outside(stage);
                    for (text, selected) in [
                        ("にほんご", 4..4),
                        ("にほんご", 0..2),
                        (long, end..end),
                        (long, 0..end),
                        (long, 0..3),
                        (long, end - 60..end - 1),
                    ] {
                        stage.mark(text, Some(selected));
                        stage.check(&cells(text), x, y);
                        let after = outside(stage);
                        let new: Vec<_> = after.iter().filter(|q| !before.contains(q)).collect();
                        assert!(new.is_empty(), "{text:.12} ({x}, {y}): {new:?}");
                    }
                    stage.mark("", None);
                }
            });
        }
    }
}

/// Herdr 1 keeps the last column of a pane with scrollback for its bar.
#[gpui::test]
fn the_scrollbar_column_is_not_part_of_the_line(cx: &mut TestAppContext) {
    let gutter = |surface: &mut PaneSurfaceFrame| {
        for pane in &mut surface.panes {
            pane.inner_rect.width -= 1;
            pane.scrollbar_rect = Some(SurfaceRect {
                x: pane.inner_rect.x + pane.inner_rect.width,
                width: 1,
                ..pane.inner_rect
            });
        }
    };
    for layout in [
        Layout::Single,
        Layout::Split {
            stacked: false,
            second: true,
        },
    ] {
        let mut stage = Stage::new(cx, false, layout);
        stage.show_with("", -3, 1, gutter);
        stage.pane.width -= 1;
        let before = outside(&mut stage);
        for (text, selected) in [("にほんご", 4..4), ("に", 1..1), ("にほ", 0..2)] {
            stage.mark(text, Some(selected));
            stage.check(&cells(text), -2, 1);
            let after = outside(&mut stage);
            let new: Vec<_> = after.iter().filter(|q| !before.contains(q)).collect();
            assert!(new.is_empty(), "{text}: {new:?}");
        }
    }
}

/// The focus moves to the other pane while text is marked there.
#[gpui::test]
fn a_focus_change_ends_the_composition_and_its_late_commit(cx: &mut TestAppContext) {
    for core in [false, true] {
        let split = |second| Layout::Split {
            stacked: false,
            second,
        };
        let mut stage = Stage::new(cx, core, split(false));
        stage.show("ab", 3, 1);
        stage.mark("にほんご", None);
        stage.check(&cells("にほんご"), 3, 1);
        stage.focus_pane("other");
        stage.layout = split(true);
        stage.show("ab", 3, 1);
        stage.view.read_with(stage.cx, |this, _| {
            assert_eq!(this.terminal.input.composition.text, "");
        });
        stage.commit("日本語");
        stage.nothing_sent();
        // A tap starts new input, in the pane that has the focus now.
        stage.act(|this, _, _| this.terminal.input.fresh_gesture());
        stage.mark("かな", None);
        stage.check(&cells("かな"), 3, 1);
        stage.nothing_sent();
    }
}
