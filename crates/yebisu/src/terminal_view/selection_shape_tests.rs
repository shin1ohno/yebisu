//! Double, triple and Option presses through GPUI's real mouse dispatch, the
//! menu's Select All, and what each puts on the clipboard.
use super::block_text;
use crate::{
    app::Smoke,
    edit_menu::{Availability, EditAction, MenuPresenter, MenuToken},
    handoff::Selection,
    handoff_view::touch_selection_fixture::{
        PANE, Wire, cell, clipboard, connected, range, ready, received, selected, touch, writes,
    },
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point, TestAppContext, TouchPhase, VisualTestContext, px, size,
};
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame, SurfaceRect};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(super) const PLAIN: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
pub(super) const OPTION: Modifiers = Modifiers { alt: true, ..PLAIN };

pub(super) fn show(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(view, cx);
}

/// Writes `text` over row `row` from `column` on, up to the frame's edge.
pub(super) fn write(surface: &mut PaneSurfaceFrame, (column, row): (u16, u16), text: &str) {
    let width = usize::from(surface.frame.width);
    let start = usize::from(row) * width;
    let cells = &mut surface.frame.cells[start + usize::from(column)..start + width];
    for (cell, c) in cells.iter_mut().zip(text.chars()) {
        (cell.symbol, cell.skip, cell.hyperlink) = (c.to_string(), false, None);
    }
}

pub(super) fn blank(surface: &mut PaneSurfaceFrame) {
    for cell in &mut surface.frame.cells {
        (cell.symbol, cell.skip, cell.hyperlink) = (" ".into(), false, None);
    }
}

/// A connected terminal showing `rows` from column 0, blank elsewhere.
pub(super) fn showing<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    rows: &[(u16, &str)],
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, host);
    show(&view, cx, |surface| {
        blank(surface);
        for (row, text) in rows {
            write(surface, (0, *row), text);
        }
    });
    (view, cx, wire)
}

fn down(cx: &mut VisualTestContext, at: Point<Pixels>, clicks: usize) {
    cx.simulate_mouse_move(at, None, PLAIN);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: PLAIN,
        click_count: clicks,
        first_mouse: false,
    });
}

fn up(cx: &mut VisualTestContext, at: Point<Pixels>, clicks: usize) {
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: PLAIN,
        click_count: clicks,
    });
}

/// `count` clicks at `at`, as a pointer or GPUI's tap recognizer counts them.
pub(super) fn click(cx: &mut VisualTestContext, at: Point<Pixels>, count: usize) {
    for clicks in 1..=count {
        down(cx, at, clicks);
        up(cx, at, clicks);
    }
}

#[gpui::test]
fn issue_1732_a_double_click_takes_the_word_people_mean(cx: &mut TestAppContext) {
    let line = "see localhost:3000 now, src/main.rs:12: (a=b) https://example.com/a,b.";
    let (view, cx, _wire) = showing(cx, "words", &[(5, line)]);
    for (pressed, word) in [
        ("localhost", "localhost:3000"),
        ("now", "now"),
        ("main", "src/main.rs:12"),
        ("a=b", "a=b"),
        ("example", "https://example.com/a,b"),
    ] {
        let column = line.find(pressed).unwrap_or_else(|| panic!("{pressed}")) + 1;
        let at = cell(&view, cx, column as u16, 5);
        click(cx, at, 2);
        assert_eq!(selected(&view, cx).as_deref(), Some(word), "{pressed}");
        view.read_with(cx, |this, _| assert!(!this.handoff.select_mode));
    }
    // Between words there is only the cell.
    let at = cell(&view, cx, 3, 5);
    click(cx, at, 2);
    assert_eq!(range(&view, cx), Some(((3, 5), (3, 5), false)));
}

/// A finger's double tap is the same double press.
#[gpui::test]
fn issue_1732_a_double_tap_takes_a_word_of_wide_characters(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "wide-word");
    show(&view, cx, |surface| {
        blank(surface);
        write(surface, (0, 5), "x 日 本 語 y");
        // The blanks after 日, 本 and 語 are the second halves of each.
        write(surface, (2, 5), "日 本 語  y");
    });
    let at = cell(&view, cx, 5, 5);
    for _ in 0..2 {
        ready(&view, cx);
        touch(cx, 54, TouchPhase::Started, at);
        touch(cx, 54, TouchPhase::Ended, at);
    }
    cx.run_until_parked();
    assert_eq!(selected(&view, cx).as_deref(), Some("日本語"));
}

#[gpui::test]
fn issue_1552_a_drag_after_a_double_click_grows_by_word(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(
        cx,
        "word-drag",
        &[(5, "alpha beta gamma"), (6, "  delta epsilon")],
    );
    let beta = cell(&view, cx, 7, 5);
    let drag = |cx: &mut VisualTestContext, clicks: usize, to: (u16, u16)| {
        let to = cell(&view, cx, to.0, to.1);
        for clicks in 1..clicks {
            down(cx, beta, clicks);
            up(cx, beta, clicks);
        }
        down(cx, beta, clicks);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), PLAIN);
    };
    drag(cx, 2, (13, 5));
    assert_eq!(selected(&view, cx).as_deref(), Some("beta gamma"));
    // Back over the word pressed and on: that word stays.
    let alpha = cell(&view, cx, 1, 5);
    cx.simulate_mouse_move(alpha, Some(MouseButton::Left), PLAIN);
    assert_eq!(selected(&view, cx).as_deref(), Some("alpha beta"));
    cx.simulate_mouse_move(beta, Some(MouseButton::Left), PLAIN);
    assert_eq!(selected(&view, cx).as_deref(), Some("beta"));
    up(cx, beta, 2);

    drag(cx, 3, (4, 6));
    assert_eq!(range(&view, cx), Some(((0, 5), (14, 6), true)));
    up(cx, beta, 3);
    // An ordinary drag afterwards goes cell by cell again.
    drag(cx, 1, (9, 5));
    assert_eq!(selected(&view, cx).as_deref(), Some("eta"));
}

#[gpui::test]
fn issue_1221_a_triple_click_takes_the_whole_wrapped_line(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "wrapped-line");
    show(&view, cx, |surface| {
        blank(surface);
        narrow(surface, 10);
        write(surface, (0, 2), "cargo-test| other pane");
        write(surface, (0, 3), "--all     | other pane");
        write(surface, (0, 4), "next");
    });
    let at = cell(&view, cx, 3, 2);
    click(cx, at, 3);
    assert_eq!(range(&view, cx), Some(((0, 2), (4, 3), false)));
    view.update(cx, |this, cx| this.copy_selection_as_one_line(cx));
    assert_eq!(clipboard(cx).as_deref(), Some("cargo-test--all"));
    // From its lower row too; the next line is its own.
    let at = cell(&view, cx, 1, 3);
    click(cx, at, 3);
    assert_eq!(range(&view, cx), Some(((0, 2), (4, 3), false)));
    let at = cell(&view, cx, 1, 4);
    click(cx, at, 3);
    assert_eq!(selected(&view, cx).as_deref(), Some("next"));
}

/// The focused pane only `width` columns wide.
fn narrow(surface: &mut PaneSurfaceFrame, width: u16) {
    surface.panes[0].rect.width = width;
    surface.panes[0].inner_rect.width = width;
}

#[gpui::test]
fn issue_1640_multi_clicks_copy_once_in_any_layout(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "ten-panes");
    view.update(cx, |this, _| {
        this.handoff.copy_on_select = true;
        this.shell
            .single_pane
            .set_mailbox(crate::shell::single_pane::Mailbox::detached());
    });
    cx.simulate_resize(size(px(2400.), px(1200.)));
    cx.run_until_parked();
    show(&view, cx, |surface| {
        blank(surface);
        let pane = surface.panes[0].clone();
        surface.panes = (0..4)
            .map(|index| {
                let mut pane = pane.clone();
                if index > 0 {
                    pane.pane_id = format!("w1:p{}", index + 10);
                    pane.focused = false;
                }
                let rect = SurfaceRect {
                    x: index * 20,
                    width: 20,
                    ..pane.rect
                };
                (pane.rect, pane.inner_rect) = (rect, rect);
                pane
            })
            .collect();
        for index in 0..4 {
            write(surface, (index * 20, 3), "cargo test --all");
        }
    });
    let at = view.read_with(cx, |this, _| {
        let Some(surface) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        assert_eq!(surface.panes[0].pane_id, PANE);
        let bounds = this.terminal.geometry.cell_bounds(surface, (27, 3));
        bounds.unwrap_or_else(|| panic!("not drawn")).center()
    });
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    click(cx, at, 1);
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
    down(cx, at, 2);
    up(cx, at, 2);
    assert_eq!(
        (clipboard(cx).as_deref(), writes(&view, cx)),
        (Some("test"), 1)
    );
    down(cx, at, 3);
    up(cx, at, 3);
    assert_eq!(clipboard(cx).as_deref(), Some("cargo test --all"));
    assert_eq!(writes(&view, cx), 2);
    assert_eq!(range(&view, cx), Some(((20, 3), (35, 3), false)));

    // Under a sheet the terminal takes no click.
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    click(cx, at, 3);
    assert_eq!(range(&view, cx), None);
    assert_eq!(writes(&view, cx), 2);
}

fn frame(rows: &[&str]) -> FrameData {
    let cells: Vec<_> = rows
        .iter()
        .flat_map(|row| row.chars())
        .map(|c| CellData {
            symbol: c.to_string(),
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        })
        .collect();
    FrameData {
        width: (cells.len() / rows.len()) as u16,
        height: rows.len() as u16,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

#[test]
fn issue_1343_a_block_is_the_same_columns_on_every_row() {
    let of = |frame: &FrameData, anchor, end| {
        block_text(&Selection {
            frame: Arc::new(frame.clone()),
            anchor,
            end,
            dragging: false,
        })
    };
    let table = frame(&["a one b", "c two d", "e   . f"]);
    for (anchor, end) in [((2, 0), (4, 1)), ((4, 1), (2, 0)), ((4, 0), (2, 1))] {
        assert_eq!(of(&table, anchor, end).as_deref(), Some("one\ntwo"));
    }
    assert_eq!(of(&table, (2, 1), (3, 2)).as_deref(), Some("tw\n"));
    // Half of a wide character takes the whole of it.
    let wide = frame(&["日 本 x", "ab cd "]);
    assert_eq!(of(&wide, (1, 0), (2, 1)).as_deref(), Some("日本\nb"));
}

#[gpui::test]
fn issue_1343_an_option_drag_copies_a_column(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(
        cx,
        "block",
        &[(3, "a one b"), (4, "c two d"), (5, "e six f")],
    );
    let (from, to) = (cell(&view, cx, 2, 3), cell(&view, cx, 4, 5));
    let drag = |cx: &mut VisualTestContext, modifiers| {
        cx.simulate_mouse_move(from, None, modifiers);
        cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
        view.update(cx, |this, cx| this.copy_selection(cx));
    };
    drag(cx, OPTION);
    assert_eq!(clipboard(cx).as_deref(), Some("one\ntwo\nsix"));
    let drawn = view.read_with(cx, |this, _| {
        let (Some(selection), Some(surface)) =
            (&this.handoff.selection, &this.terminal.live.surface)
        else {
            panic!("no selection");
        };
        this.terminal
            .shape
            .highlights(selection, surface)
            .into_iter()
            .map(|span| (span.row, span.columns))
            .collect::<Vec<_>>()
    });
    assert_eq!(drawn, [(3, 2..5), (4, 2..5), (5, 2..5)]);
    // Without Option it is the text from cell to cell again.
    drag(cx, PLAIN);
    let text = clipboard(cx).unwrap_or_default();
    assert!(text.starts_with("one b "), "{text:?}");
}

pub(super) type Seen = Rc<RefCell<Option<Availability>>>;
pub(super) struct Menu(pub(super) Seen);
impl MenuPresenter for Menu {
    fn publish(&mut self, _: AnyWindowHandle, availability: Option<Availability>) {
        *self.0.borrow_mut() = availability;
    }
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        Some(MenuToken::Recorded(1))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

#[gpui::test]
fn issue_2100_select_all_keeps_copy_within_reach(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "select-all", &[(0, "one"), (1, "two")]);
    show(&view, cx, |surface| write(surface, (0, 2), "日 本 語 "));
    let seen = Seen::default();
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Menu(seen.clone()));
    });
    let offered = |seen: &Seen| seen.borrow().is_some_and(|a| a.select_all);
    let publish = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |this, _| this.publish_native_edits(window)));
    };
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
    publish(cx);
    assert!(!offered(&seen), "Command-A is the program's");
    let at = cell(&view, cx, 20, 10);
    cx.simulate_mouse_down(at, MouseButton::Right, PLAIN);
    assert!(offered(&seen), "the menu has no Select All");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let token = Some(MenuToken::Recorded(1));
            this.native_menu_action(EditAction::SelectAll, token, window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(range(&view, cx), Some(((0, 0), (4, 2), false)));
    view.read_with(cx, |this, _| assert!(this.is_selecting()));
    let Some(copy) = cx.debug_bounds("edit-bar-copy") else {
        panic!("no Copy after Select All");
    };
    cx.simulate_click(copy.center(), PLAIN);
    let rows: Vec<_> = clipboard(cx)
        .unwrap_or_default()
        .lines()
        .map(|row| row.trim_end().to_owned())
        .collect();
    assert_eq!(rows, ["one", "two", "日本語"]);
    publish(cx);
    assert!(!offered(&seen), "Select All outlived the menu");
    assert_eq!(received(&view, cx, &wire), []);
}
