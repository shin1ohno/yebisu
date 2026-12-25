//! Compositions typed through the callbacks UIKit makes, in a drawn window.
//! Each case compares the characters painted, the caret or clause mark, the
//! bounds and indexes the IME is given at both candidate anchors, and what
//! the peer received, with a position worked out from cells alone.
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
};
use gpui::{
    Bounds, Context, Entity, EntityInputHandler, Pixels, Point, Quad, TestAppContext,
    VisualTestContext, Window, point, px, rgb, size,
};
use sheprd_client::protocol::{
    CellData, ClientShellPopupSurface, CursorState, FrameData, PaneSurfaceFrame, PaneSurfacePane,
    SurfaceRect,
};
use std::{
    cell::RefCell,
    ops::Range,
    sync::{Arc, Mutex},
};
use unicode_width::UnicodeWidthChar;

#[path = "composition_window_tests/cases.rs"]
mod cases;
#[path = "composition_window_tests/changes.rs"]
mod changes;
#[path = "composition_window_tests/panes.rs"]
mod panes;

thread_local! {
    /// The characters the composition painted last: left top corner, width.
    static PAINTED: RefCell<Vec<(Point<Pixels>, Pixels)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn note(at: Point<Pixels>, width: Pixels) {
    PAINTED.with_borrow_mut(|painted| painted.push((at, width)));
}

/// The ground of the program text whose place a case checks.
const TEXT: u32 = 0x02_11_22_33;

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Single,
    /// Two panes; `second` has the focus.
    Split {
        stacked: bool,
        second: bool,
    },
    Popup,
}

/// A terminal whose screen the case draws itself, at the size asked for.
struct Stage<'a> {
    view: Entity<Smoke>,
    cx: &'a mut VisualTestContext,
    wire: Wire,
    core: bool,
    layout: Layout,
    /// The pane that takes input, in the frame's cells.
    pane: SurfaceRect,
}

fn cell(symbol: &str, bg: u32) -> CellData {
    CellData {
        symbol: symbol.into(),
        fg: 0,
        bg,
        modifier: 0,
        skip: false,
        hyperlink: None,
    }
}

/// Writes `text` from (`x`, `y`) of `frame`; all but spaces on `TEXT`.
fn write(frame: &mut FrameData, x: u16, y: u16, text: &str) {
    let mut at = usize::from(y) * usize::from(frame.width) + usize::from(x);
    let end = (usize::from(y) + 1) * usize::from(frame.width);
    for c in text.chars() {
        let bg = if c == ' ' { 0 } else { TEXT };
        let mut cells = vec![cell(&c.to_string(), bg)];
        if c.width() == Some(2) {
            cells.push(cell("", bg));
        }
        for cell in cells {
            if at < end {
                frame.cells[at] = cell;
                at += 1;
            }
        }
    }
}

impl<'a> Stage<'a> {
    fn new(cx: &'a mut TestAppContext, core: bool, layout: Layout) -> Self {
        let (view, cx, wire) = connected(cx, core);
        // The peer writes on into the mailbox it has; the case fills this one.
        view.update(cx, |this, _| {
            let live = match this.terminal.link.inbox.lock() {
                Ok(mut live) => std::mem::take(&mut *live),
                Err(_) => panic!("inbox"),
            };
            this.terminal.link.inbox = Arc::new(Mutex::new(live));
        });
        let mut stage = Self {
            view,
            cx,
            wire,
            core,
            layout,
            pane: SurfaceRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
        };
        stage.show("", 4, 1);
        stage
    }

    fn both(cx: &mut TestAppContext, layout: Layout, mut check: impl FnMut(&mut Stage<'_>)) {
        for core in [false, true] {
            let mut stage = Stage::new(cx, core, layout);
            check(&mut stage);
            stage.nothing_sent();
        }
    }

    /// Draws a screen of the size the terminal asks for, with `text` from
    /// the cursor on, at (`x`, `y`) of the pane that takes input; negative
    /// ones count from its last column and row.
    fn show(&mut self, text: &str, x: i32, y: i32) {
        self.show_with(text, x, y, |_| ());
    }

    fn show_with(&mut self, text: &str, x: i32, y: i32, edit: impl Fn(&mut PaneSurfaceFrame)) {
        // A split changes the size asked for, which the next screen has.
        for _ in 0..4 {
            self.draw_screen(text, x, y, &edit);
        }
        assert!(
            self.view
                .read_with(self.cx, |this, _| this.terminal.input.ready),
            "fixture: the screen has not the size asked for"
        );
    }

    fn draw_screen(&mut self, text: &str, x: i32, y: i32, edit: &impl Fn(&mut PaneSurfaceFrame)) {
        let (layout, core) = (self.layout, self.core);
        let pane = self.view.update(self.cx, |this, cx| {
            let asked = this.terminal.size.map(|options| options.surface_size);
            let Some(shown) = this.terminal.live.surface.as_ref() else {
                panic!("surface")
            };
            let mut surface = (**shown).clone();
            let (width, height) = asked.map_or((80, 24), |size| (size.cols, size.rows));
            surface.frame = blank(width, height);
            let focused = this
                .terminal
                .live
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.focused_pane_id.clone())
                .unwrap_or_else(|| panic!("no pane"));
            surface.panes = laid_out(width, height, layout, core, &focused);
            surface.popup = (layout == Layout::Popup).then(|| popup(width, height));
            let pane = match &surface.popup {
                Some(popup) => whole(&popup.frame),
                None => surface
                    .panes
                    .iter()
                    .find(|pane| pane.focused)
                    .map_or_else(|| panic!("no focus"), |pane| pane.inner_rect),
            };
            let at = |value: i32, start: u16, len: u16| {
                let value = if value < 0 {
                    i32::from(len) + value
                } else {
                    value
                };
                start + u16::try_from(value).unwrap_or_else(|e| panic!("{e}"))
            };
            let (x, y) = (at(x, pane.x, pane.width), at(y, pane.y, pane.height));
            let frame = match &mut surface.popup {
                Some(popup) => &mut popup.frame,
                None => &mut surface.frame,
            };
            write(frame, x, y, text);
            frame.cursor = Some(CursorState {
                x,
                y,
                visible: true,
                shape: 1,
            });
            edit(&mut surface);
            install(this, surface);
            cx.notify();
            pane
        });
        self.pane = pane;
        self.cx.run_until_parked();
    }

    /// Runs UIKit callbacks in one turn on the focused terminal.
    fn act<R>(
        &mut self,
        callbacks: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> R,
    ) -> R {
        PAINTED.with_borrow_mut(Vec::clear);
        let done = self.view.update_in(self.cx, |this, window, cx| {
            this.terminal_focus.focus(window, cx);
            hold_screen(this);
            let done = callbacks(this, window, cx);
            cx.notify();
            done
        });
        self.cx.run_until_parked();
        done
    }

    /// The host names another pane as the one with the focus.
    fn focus_pane(&mut self, id: &str) {
        self.view.update(self.cx, |this, _| {
            let mut snapshot = this
                .terminal
                .live
                .snapshot
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            snapshot.focused_pane_id = Some(id.into());
            this.terminal.live.snapshot = Some(Arc::new(snapshot));
        });
    }

    fn mark(&mut self, text: &str, selected: Option<Range<usize>>) {
        self.act(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, selected, window, cx);
            assert_eq!(this.terminal.input.composition.text, text);
        });
    }

    fn commit(&mut self, text: &str) {
        self.act(|this, window, cx| {
            this.replace_text_in_range(None, text, window, cx);
            assert_eq!(this.terminal.input.composition.text, "", "after {text}");
        });
    }

    fn sent(&mut self) -> String {
        self.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut sent = String::new();
        self.wire.drain_text(&mut sent);
        sent
    }

    fn nothing_sent(&mut self) {
        assert_eq!(self.sent(), "", "text left before its commit");
    }

    /// The pane's cells in window points; panes of a split are framed.
    fn area(&mut self) -> Bounds<Pixels> {
        let pane = self.pane;
        self.view.read_with(self.cx, |this, _| {
            let g = this.terminal.geometry;
            let area = g.area(this.terminal.live.surface.as_deref());
            Bounds::new(
                area.origin,
                size(
                    px(f32::from(pane.width) * g.cell_width),
                    px(f32::from(pane.height) * g.cell_height),
                ),
            )
        })
    }

    fn cell_size(&mut self) -> (f32, f32) {
        self.view.read_with(self.cx, |this, _| {
            let g = this.terminal.geometry;
            (g.cell_width, g.cell_height)
        })
    }

    fn told(&mut self, range: Range<usize>, at_caret: bool) -> Bounds<Pixels> {
        self.view.update_in(self.cx, |this, window, cx| {
            hold_screen(this);
            this.terminal.input.options.caret_anchor = at_caret;
            let told = this.bounds_for_range(range, Bounds::default(), window, cx);
            this.terminal.input.options.caret_anchor = false;
            told.unwrap_or_else(|| panic!("no bounds"))
        })
    }

    fn hit(&mut self, at: Point<Pixels>) -> Option<usize> {
        self.view.update_in(self.cx, |this, window, cx| {
            this.character_index_for_point(at, window, cx)
        })
    }

    /// Everything drawn, for a comparison of two frames.
    fn drawn(&mut self) -> Vec<String> {
        self.cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .map(|quad| format!("{:?} {:?}", quad.bounds, quad.background))
                .collect()
        })
    }

    /// The quads of `color` drawn, cut to what shows of them.
    fn quads(&mut self, color: u32) -> Vec<Bounds<f32>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .iter()
                .filter(|quad: &&Quad| quad.background == rgb(color).into())
                .map(|quad| {
                    quad.bounds
                        .intersect(&quad.content_mask.bounds)
                        .map(|value| value.0 / scale)
                })
                .collect()
        })
    }

    /// Before the host answers a new size no cell is certain, but the mark
    /// drawn is where the IME is told, inside the terminal's own room.
    fn agrees(&mut self, context: &str) {
        let (selected, color, room) = self.view.read_with(self.cx, |this, _| {
            (
                this.terminal.input.composition.selected.clone(),
                this.terminal_theme().cursor,
                this.terminal.geometry.grid,
            )
        });
        let told = self.told(selected, false);
        inside(room, told, context);
        let drawn = self.quads(color).into_iter().any(|mark| {
            (mark.origin.x - f32::from(told.left())).abs() < 1.
                && (mark.origin.y + mark.size.height - f32::from(told.bottom())).abs() < 1.
                && (mark.size.width - f32::from(told.size.width)).abs() < 1.
        });
        assert!(drawn, "{context}: no mark at {told:?}");
        assert!(
            PAINTED.with_borrow(|painted| !painted.is_empty()),
            "{context}: not painted"
        );
    }

    /// Checks everything about the composition against `cells`, its
    /// characters with the columns each takes, for a cursor at (`x`, `y`) of
    /// the pane.
    fn check(&mut self, cells: &[(&str, usize)], x: i32, y: i32) {
        let text: String = cells.iter().map(|(symbol, _)| *symbol).collect();
        let (selected, cursor_color) = self.view.read_with(self.cx, |this, _| {
            let composition = &this.terminal.input.composition;
            assert_eq!(composition.text, text);
            (composition.selected.clone(), this.terminal_theme().cursor)
        });
        let context = format!("{text:.40} {selected:?} at ({x}, {y}) core {}", self.core);
        let (width, height) = self.cell_size();
        let area = self.area();
        let columns = i32::from(self.pane.width);
        let at = |value: i32, len: i32| if value < 0 { len + value } else { value };
        let total: usize = cells.iter().map(|(_, cells)| cells).sum();
        let total = total as i32;
        // Wider than the pane, the text keeps its end in view, or the
        // clause or caret when that is further left.
        let selected_column: usize = cells
            .iter()
            .scan(0, |utf16, (symbol, span)| {
                *utf16 += symbol.encode_utf16().count();
                Some((*utf16, *span))
            })
            .take_while(|(end, _)| *end <= selected.start)
            .map(|(_, span)| span)
            .sum();
        let mut first = at(x, columns).min(columns - total);
        if first < 0 {
            first = first.max(-(selected_column as i32));
        }
        let row = at(y, i32::from(self.pane.height));
        let top = f32::from(area.top()) + row as f32 * height;
        let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() < 0.05;
        let left = |column: i32| f32::from(area.left()) + column as f32 * width;

        let painted = PAINTED.with_borrow(|painted| {
            assert!(painted.len() >= cells.len(), "{context}: not painted");
            painted[painted.len() - cells.len()..].to_vec()
        });
        // Every UTF-16 offset to the column of the character it starts.
        let mut starts = Vec::new();
        let mut column = first;
        let mut utf16 = 0;
        for ((symbol, span), (origin, painted_width)) in cells.iter().zip(painted) {
            let span = *span as i32;
            let long = symbol.encode_utf16().count();
            assert!(
                near(origin.x, left(column))
                    && near(origin.y, top)
                    && near(painted_width, span as f32 * width),
                "{context}: {symbol} painted at {origin:?} for {painted_width:?}, not column {column}"
            );
            let shown = column.max(0)..(column + span).min(columns);
            let told = self.told(utf16..utf16 + long, false);
            inside(area, told, &context);
            if shown.start < shown.end {
                assert!(
                    near(told.left(), left(shown.start))
                        && near(told.right(), left(shown.end))
                        && near(told.top(), top)
                        && near(told.size.height, height),
                    "{context}: {symbol} told {told:?}, drawn at column {column}"
                );
                if shown.start == column {
                    let at = point(px(left(column) + span as f32 * width / 4.), px(top + 1.));
                    assert_eq!(self.hit(at), Some(utf16), "{context}: {symbol} hit");
                }
            }
            starts.push((utf16, column));
            utf16 += long;
            column += span;
        }
        starts.push((utf16, column));
        let column_of = |index: usize| {
            starts
                .iter()
                .find(|(start, _)| *start >= index)
                .map_or(column, |(_, column)| *column)
        };

        let whole = self.told(0..utf16, false);
        inside(area, whole, &context);
        assert!(
            near(whole.left(), left(first.max(0)))
                && near(whole.right(), left((first + total).min(columns))),
            "{context}: whole {whole:?}"
        );
        // The mark: a caret, or a line under the clause.
        let clause = column_of(selected.start)..column_of(selected.end).min(columns);
        let anchor = self.told(selected.clone(), false);
        let caret = self.told(selected.clone(), true);
        inside(area, anchor, &context);
        inside(area, caret, &context);
        assert!(
            near(anchor.left(), f32::from(caret.left())) && anchor.top() == caret.top(),
            "{context}: anchors {anchor:?} and {caret:?}"
        );
        let marks: Vec<_> = self
            .quads(cursor_color)
            .into_iter()
            .filter(|quad| {
                (quad.size.width - 2.).abs() < 0.6 || (quad.size.height - 2.).abs() < 0.6
            })
            .filter(|quad| (quad.origin.y - top).abs() < height)
            .collect();
        let [mark] = marks.as_slice() else {
            panic!("{context}: one mark expected, {marks:?}")
        };
        let mark = mark.map(px);
        inside(area, mark, &context);
        assert!(
            (mark.left() - anchor.left()).abs() < px(1.),
            "{context}: mark {mark:?}, told {anchor:?}"
        );
        if clause.is_empty() {
            assert!(
                (f32::from(mark.left()) - left(clause.start)).abs() < 2.6
                    && (f32::from(mark.size.width) - 2.).abs() < 0.6,
                "{context}: caret {mark:?}, not column {}",
                clause.start
            );
        } else {
            assert!(
                (f32::from(mark.left()) - left(clause.start)).abs() < 1.
                    && (f32::from(mark.right()) - left(clause.end)).abs() < 1.,
                "{context}: clause {mark:?}, not columns {clause:?}"
            );
        }
        // Tapping outside the pane, or on another row, never reads it.
        for outside in [
            point(area.left() + px(1.), px(top - 1.)),
            point(area.left() + px(1.), px(top + height + 1.)),
            point(area.left() - px(3.), px(top + 1.)),
            point(area.right() + px(width), px(top + 1.)),
        ] {
            assert_eq!(self.hit(outside), None, "{context}: hit outside");
        }
    }
}

fn inside(area: Bounds<Pixels>, at: Bounds<Pixels>, context: &str) {
    let slack = px(0.6);
    assert!(
        at.left() >= area.left() - slack
            && at.right() <= area.right() + slack
            && at.top() >= area.top() - slack
            && at.bottom() <= area.bottom() + slack,
        "{context}: {at:?} leaves the pane {area:?}"
    );
}

fn blank(width: u16, height: u16) -> FrameData {
    FrameData {
        width,
        height,
        cells: vec![cell(" ", 0); usize::from(width) * usize::from(height)],
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

fn whole(frame: &FrameData) -> SurfaceRect {
    SurfaceRect {
        x: 0,
        y: 0,
        width: frame.width,
        height: frame.height,
    }
}

fn popup(width: u16, height: u16) -> Box<ClientShellPopupSurface> {
    Box::new(ClientShellPopupSurface {
        terminal_id: "popup".into(),
        title: "popup".into(),
        width: None,
        height: None,
        frame: blank(width / 2, height / 2),
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    })
}

/// The panes as Herdr 1 (borders inside each) or Herdr 2 (a line between
/// them) lays them out. The one with focus is named as the snapshot has it.
fn laid_out(
    width: u16,
    height: u16,
    layout: Layout,
    core: bool,
    focused: &str,
) -> Vec<PaneSurfacePane> {
    let pane = |rect: SurfaceRect, inner_rect: SurfaceRect, has_focus: bool| PaneSurfacePane {
        pane_id: if has_focus { focused } else { "other" }.into(),
        content_revision: 1,
        rect,
        inner_rect,
        scrollbar_rect: None,
        scroll: None,
        focused: has_focus,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        alternate_screen_active: false,
        pixel_width: 0,
        pixel_height: 0,
    };
    let Layout::Split { stacked, second } = layout else {
        let all = SurfaceRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        return vec![pane(all, all, true)];
    };
    let extent = if stacked { height } else { width };
    let half = extent / 2;
    let (first, rest) = if core { (half, half + 1) } else { (half, half) };
    [(0, first, !second), (rest, extent - rest, second)]
        .into_iter()
        .map(|(start, len, has_focus)| {
            let rect = if stacked {
                SurfaceRect {
                    x: 0,
                    y: start,
                    width,
                    height: len,
                }
            } else {
                SurfaceRect {
                    x: start,
                    y: 0,
                    width: len,
                    height,
                }
            };
            let border = u16::from(!core);
            let inner = SurfaceRect {
                x: rect.x + border,
                y: rect.y + border,
                width: rect.width - 2 * border,
                height: rect.height - 2 * border,
            };
            pane(rect, inner, has_focus)
        })
        .collect()
}

/// Puts `surface` on the screen.
fn install(this: &mut Smoke, surface: PaneSurfaceFrame) {
    this.terminal.live.surface = Some(Arc::new(surface));
    hold_screen(this);
}

/// The mailbox holds what the terminal shows.
fn hold_screen(this: &mut Smoke) {
    match this.terminal.link.inbox.lock() {
        Ok(mut live) => {
            live.surface = this.terminal.live.surface.clone();
            live.snapshot = this.terminal.live.snapshot.clone();
        }
        Err(_) => panic!("inbox"),
    }
    this.refresh_terminal_input();
}
