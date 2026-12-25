//! Where a composition stands: text, position and clause.
use super::*;

/// The characters of `text`, each with the columns it takes.
fn wide(text: &str) -> Vec<(&str, usize)> {
    let mut cells = Vec::new();
    let mut from = 0;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        cells.push((&text[from..end], c.width().unwrap_or(1)));
        from = end;
    }
    cells
}

/// The characters each kind of text is cut into, and their columns.
fn kinds() -> Vec<Vec<(&'static str, usize)>> {
    vec![
        wide("にほんご"),
        wide("日本語とabc"),
        vec![("ｶ", 1), ("ﾞ", 1), ("ｷ", 1)],
        vec![("か\u{3099}", 2), ("は\u{309a}", 2), ("な", 2)],
        vec![("👍", 2), ("👍🏽", 2), ("字", 2)],
        vec![("👩\u{200d}💻", 2), ("a", 1), ("🇯🇵", 2)],
        vec![("😀", 2), ("ー", 2), ("Ａ", 2)],
        vec![("e\u{301}", 1), ("ñ", 1)],
        vec![("①", 1), ("…", 1), ("α", 1), ("○", 1)],
        vec![("\u{3000}", 2), ("、", 2)],
        vec![("a", 1), ("\t", 1), ("\u{1b}", 1), ("b", 1)],
        vec![("一", 2), ("\n", 1), ("二", 2), ("\u{2028}", 1), ("三", 2)],
        vec![("𠮷", 2), ("野", 2)],
    ]
}

fn length(cells: &[(&str, usize)]) -> usize {
    cells.iter().map(|(c, _)| c.encode_utf16().count()).sum()
}

fn text(cells: &[(&str, usize)]) -> String {
    cells.iter().map(|(c, _)| *c).collect()
}

/// The caret at each character and at the end, each clause of one and two
/// characters, and the whole text.
fn selections(cells: &[(&str, usize)]) -> Vec<Range<usize>> {
    let mut edges = vec![0];
    for (symbol, _) in cells {
        edges.push(edges.last().unwrap_or(&0) + symbol.encode_utf16().count());
    }
    let mut found: Vec<_> = edges.iter().map(|&at| at..at).collect();
    found.extend(edges.windows(2).map(|w| w[0]..w[1]));
    found.extend(edges.windows(3).map(|w| w[0]..w[2]));
    found.push(0..length(cells));
    found
}

#[gpui::test]
fn every_kind_of_text_stands_on_its_cells_with_every_clause(cx: &mut TestAppContext) {
    Stage::both(cx, Layout::Single, |stage| {
        for cells in kinds() {
            for selected in selections(&cells) {
                stage.mark(&text(&cells), Some(selected));
                stage.check(&cells, 4, 1);
            }
        }
    });
}

/// Settings › Fonts: a cell wider or narrower than the font's own, and the
/// narrow margin.
#[gpui::test]
fn a_composition_stands_on_cells_of_every_width_and_margin(cx: &mut TestAppContext) {
    use crate::input_geometry::TerminalMargin;
    for layout in [Layout::Single, Layout::Popup] {
        for margin in [TerminalMargin::Standard, TerminalMargin::Narrow] {
            Stage::both(cx, layout, |stage| {
                for percent in [90, 120] {
                    stage.view.update(stage.cx, |this, _| {
                        this.terminal.font.cell_width = percent;
                        this.terminal.font.bold_weight = Some(700);
                        this.terminal.margin = margin;
                    });
                    for (x, y) in [(4, 1), (-3, 1)] {
                        stage.show("ab 日本", x, y);
                        for cells in [wide("にほんご"), wide("日本語とabc")] {
                            for selected in selections(&cells) {
                                stage.mark(&text(&cells), Some(selected));
                                stage.check(&cells, x, y);
                            }
                        }
                        stage.mark("", None);
                    }
                }
            });
        }
    }
}

/// A Herdr 2 tab that keeps the computer's size is drawn smaller: everything
/// follows the drawn cells, and the size asked for stays this iPad's own.
#[gpui::test]
fn a_composition_follows_a_tab_drawn_smaller_than_its_size(cx: &mut TestAppContext) {
    use crate::input_geometry::TerminalMargin;
    for margin in [TerminalMargin::Standard, TerminalMargin::Narrow] {
        let mut stage = Stage::new(cx, true, Layout::Single);
        stage.view.update(stage.cx, |this, _| {
            this.terminal.margin = margin;
            this.terminal.font.cell_width = 120;
        });
        stage.show("ab", 4, 1);
        let own = |stage: &mut Stage<'_>| {
            stage.view.read_with(stage.cx, |this, _| {
                this.terminal.size.map(|s| s.surface_size)
            })
        };
        let (asked, cell) = (own(&mut stage), stage.cell_size());
        let whole = asked.unwrap_or_else(|| panic!("no size"));
        let larger = SurfaceRect {
            x: 0,
            y: 0,
            width: whole.cols * 2,
            height: whole.rows * 2,
        };
        stage.view.update(stage.cx, |this, cx| {
            let shown = this.terminal.live.surface.as_deref().cloned();
            let mut surface = shown.unwrap_or_else(|| panic!("surface"));
            surface.frame = blank(larger.width, larger.height);
            surface.frame.cursor = Some(CursorState {
                x: 4,
                y: 1,
                visible: true,
                shape: 1,
            });
            for pane in &mut surface.panes {
                (pane.rect, pane.inner_rect) = (larger, larger);
            }
            this.terminal.live.watching = true;
            install(this, surface);
            this.terminal.input.ready = true;
            cx.notify();
        });
        stage.pane = larger;
        stage.cx.run_until_parked();
        assert!(stage.cell_size().0 < cell.0 * 0.6, "fixture: not smaller");
        assert_eq!(own(&mut stage), asked, "{margin:?}: another size asked for");
        for cells in [wide("にほんご"), wide("日本語とabc")] {
            for selected in selections(&cells) {
                stage.mark(&text(&cells), Some(selected));
                stage.check(&cells, 4, 1);
            }
        }
    }
}

/// The columns the text is drawn at are those Herdr 2's terminal then gives
/// it. Emoji of several code points are the exception: that terminal keeps a
/// skin tone, and each part of a joined emoji, in cells of its own.
#[test]
fn a_commit_moves_no_text_on_herdr_2() {
    let joined = |c: char| c == '\u{200d}' || ('\u{1f3fb}'..='\u{1f3ff}').contains(&c);
    for cells in kinds() {
        let text = text(&cells);
        if text.contains(|c: char| c.is_control() || c == '\u{2028}' || joined(c)) {
            continue;
        }
        let size = sheprd_terminal::Size::new(80, 4).unwrap_or_else(|e| panic!("{e}"));
        let mut emulator = sheprd_terminal::Emulator::new(size, 0);
        emulator.feed(text.as_bytes());
        let frame = emulator.frame();
        let mut column = 0;
        for (symbol, span) in &cells {
            assert_eq!(&frame.cells[column].symbol, symbol, "{text}");
            column += span;
        }
        assert_eq!(
            frame.cursor.map(|cursor| usize::from(cursor.x)),
            Some(column),
            "{text}"
        );
    }
}

/// (column, row): the line's end and the last row, a wide character that
/// does not fit in the last cell, and the last cell of the pane.
#[gpui::test]
fn a_composition_at_an_edge_stays_on_cells_inside_the_pane(cx: &mut TestAppContext) {
    for layout in [Layout::Single, Layout::Popup] {
        Stage::both(cx, layout, |stage| {
            for (x, y) in [
                (-9, 2),
                (-8, 2),
                (-7, 2),
                (-3, 1),
                (-2, 1),
                (-1, 1),
                (0, -1),
                (-1, -1),
                (0, 0),
            ] {
                stage.show("", x, y);
                for cells in kinds() {
                    let end = length(&cells);
                    let first = cells[0].0.encode_utf16().count();
                    for selected in [end..end, 0..0, 0..first, first..end] {
                        stage.mark(&text(&cells), Some(selected));
                        stage.check(&cells, x, y);
                    }
                }
            }
        });
    }
}

/// A host that names no pane: the terminal's room is not whole cells.
#[gpui::test]
fn text_moved_back_stays_on_cells_without_a_pane(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx, false, Layout::Single);
    for x in [-1, -3] {
        stage.show_with("", x, 1, |surface| surface.panes.clear());
        stage.mark("にほんご", Some(0..2));
        stage.check(&wide("にほんご"), x, 1);
    }
}

#[gpui::test]
fn a_conversion_longer_than_the_row_keeps_its_end_and_its_clause_in_view(cx: &mut TestAppContext) {
    let long = "変換した長い文章です。".repeat(40);
    Stage::both(cx, Layout::Single, |stage| {
        let end = long.encode_utf16().count();
        for (x, y) in [(4, 1), (-1, -1)] {
            stage.show("tail", x, y);
            for selected in [
                end..end,
                0..0,
                end - 4..end,
                0..4,
                0..end,
                end - 90..end - 2,
            ] {
                stage.mark(&long, Some(selected));
                stage.check(&wide(&long), x, y);
            }
        }
        stage.mark("", None);
    });
}

/// UTF-16 offsets no character starts at, empty ones and ones past the end.
#[gpui::test]
fn odd_ranges_answer_inside_the_text(cx: &mut TestAppContext) {
    Stage::both(cx, Layout::Single, |stage| {
        let cells = [("𠮷", 2), ("👩\u{200d}💻", 2), ("か\u{3099}", 2)];
        for (selected, kept) in [
            (1..1, 2..2),
            (0..1, 0..2),
            (3..3, 4..4),
            (90..99, 9..9),
            (0..99, 0..9),
            (Range { start: 2, end: 1 }, 2..2),
        ] {
            stage.mark(&text(&cells), Some(selected.clone()));
            let got = stage.view.read_with(stage.cx, |this, _| {
                this.terminal.input.composition.selected.clone()
            });
            assert_eq!(got, kept, "{selected:?}");
        }
        let area = stage.area();
        let ends = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 500, usize::MAX];
        for start in ends {
            for end in ends {
                let told = stage.told(start..end, false);
                inside(area, told, &format!("{start}..{end}"));
                assert!(told.size.width > px(0.), "{start}..{end}");
            }
        }
        stage.mark("", None);
    });
}

/// (after the cursor, cells composed, where the program's text then is).
/// A gap keeps one blank; without one that wide the row moves to the edge.
#[gpui::test]
fn the_text_after_the_cursor_moves_aside_and_comes_back(cx: &mut TestAppContext) {
    #[allow(clippy::type_complexity)]
    let table: &[(&str, &str, &[(i32, i32)])] = &[
        ("abc", "日本", &[(4, 7)]),
        ("日本語", "に", &[(2, 8)]),
        ("a日b  |", "かな", &[(4, 8), (10, 11)]),
        ("ab      |", "かな", &[(4, 6), (8, 9)]),
        ("ab     |", "かな", &[(4, 6), (7, 8)]),
        ("ab    |", "かな", &[(4, 6), (10, 11)]),
        ("     ab", "かな", &[(5, 7)]),
        ("", "かな", &[]),
    ];
    Stage::both(cx, Layout::Single, |stage| {
        for (row, composed, moved) in table {
            stage.show(row, 4, 1);
            let (width, _) = stage.cell_size();
            let from = f32::from(stage.area().left()) + 4. * width;
            let before = runs(stage, from, width, None);
            stage.mark(composed, None);
            let covered = 2 * composed.chars().count() as i32;
            assert_eq!(
                &runs(stage, from, width, Some(covered)),
                moved,
                "{row:?} with {composed}"
            );
            stage.mark("", None);
            assert_eq!(runs(stage, from, width, None), before, "{row:?} came back");
        }
    });
}

/// The columns after the cursor that show the program's text ground: the
/// last quad over a column shows, and the composition covers `covered`.
fn runs(stage: &mut Stage<'_>, from: f32, width: f32, covered: Option<i32>) -> Vec<(i32, i32)> {
    let top = {
        let (_, height) = stage.cell_size();
        f32::from(stage.area().top()) + 1.5 * height
    };
    let shown: Vec<bool> = stage.cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        (0..40)
            .map(|column| {
                let at = from + (column as f32 + 0.5) * width;
                quads
                    .iter()
                    .rfind(|quad| {
                        let b = quad.bounds.map(|value| value.0 / scale);
                        b.origin.x <= at
                            && at < b.origin.x + b.size.width
                            && b.origin.y <= top
                            && top < b.origin.y + b.size.height
                            && quad.background != rgb(0xff00ff).into()
                    })
                    .is_some_and(|quad| quad.background == rgb(TEXT & 0xff_ff_ff).into())
            })
            .collect()
    });
    let mut found = Vec::new();
    let mut start = None;
    for (column, &is) in shown.iter().chain([&false]).enumerate() {
        let column = column as i32;
        let is = is && covered.is_none_or(|covered| column >= covered);
        match (is, start) {
            (true, None) => start = Some(column),
            (false, Some(from)) => {
                found.push((from, column));
                start = None;
            }
            _ => {}
        }
    }
    found
}
