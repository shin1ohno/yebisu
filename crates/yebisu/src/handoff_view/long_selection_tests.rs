//! Issue 183: a selection longer than the screen, on a Herdr 2 terminal
//! whose history the mock host keeps.
use super::*;
use crate::{
    core_mock::{Host, history::Store},
    find::core_find::tests::{printed, shown},
    handoff_view::touch_selection_fixture::{owned, select_on, touch},
};
use gpui::{
    Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext, point, px,
};

/// Polls and lets the clock run until `done`.
fn run(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        cx.notify();
        done(this)
    }) {
        assert!(Instant::now() < until, "{what}");
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(3));
    }
    cx.run_until_parked();
}

/// The middle of the cell at `column` in the row that shows `line`.
fn at(view: &Entity<Smoke>, cx: &mut VisualTestContext, column: u16, line: u64) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let text = shown(this);
        let marker = Store::marker("t1", line);
        let row = text.lines().position(|row| row.contains(&marker));
        let row = row.unwrap_or_else(|| panic!("{marker} is not drawn:\n{text}"));
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no surface"));
        let cell = (column, u16::try_from(row).unwrap_or(0));
        let bounds = this.terminal.geometry.cell_bounds(surface, cell);
        bounds.unwrap_or_else(|| panic!("no cell")).center()
    })
}

/// 20 pt outside the pane, above or below.
fn outside(view: &Entity<Smoke>, cx: &mut VisualTestContext, up: bool, x: Pixels) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no surface"));
        let rect = surface.panes[0].inner_rect;
        let cell = |row| this.terminal.geometry.cell_bounds(surface, (rect.x, row));
        let y = if up {
            cell(rect.y).map(|bounds| bounds.top() - px(20.))
        } else {
            cell(rect.y + rect.height - 1).map(|bounds| bounds.bottom() + px(20.))
        };
        point(x, y.unwrap_or_else(|| panic!("no edge")))
    })
}

fn copied(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, cx| this.copy_selection(cx));
    let text = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    let text = text.unwrap_or_default();
    text.lines()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

fn offset(this: &Smoke) -> u64 {
    let surface = this.terminal.live.surface.as_ref();
    let scroll = surface.and_then(|surface| surface.panes[0].scroll);
    scroll.map_or(0, |scroll| scroll.offset_from_bottom)
}

/// Every line from `first` to `last`, once and in order.
fn lines(first: u64, last: u64) -> Vec<String> {
    (first..=last)
        .map(|line| Store::marker("t1", line))
        .collect()
}

/// The number of the line `text` shows.
fn number(text: &str) -> u64 {
    let digits = text.rsplit(':').next().unwrap_or_default();
    digits.parse().unwrap_or_else(|_| panic!("{text:?}"))
}

#[gpui::test]
fn issue_183_a_finger_past_the_top_edge_selects_what_scrolls_in(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, wire, cx) = printed(cx, &host, 200);
    while wire.try_recv().is_ok() {}
    cx.update(|window, _| window.activate_window());
    select_on(&view, cx);
    let from = at(&view, cx, 9, 190);
    let above = outside(&view, cx, true, from.x);
    touch(cx, 1, TouchPhase::Started, from);
    touch(cx, 1, TouchPhase::Moved, from - point(px(0.), px(40.)));
    touch(cx, 1, TouchPhase::Moved, above);
    assert!(owned(&view, cx), "the finger selects");
    run(&view, cx, "30 rows scrolled", |this| offset(this) >= 30);
    touch(cx, 1, TouchPhase::Ended, above);
    let now = view.read_with(cx, |this, _| offset(this));
    run(&view, cx, "it rests", |_| true);
    let text = copied(&view, cx);
    // The first line is cut at the finger's column.
    let first = number(&text[1]) - 1;
    assert!(first <= 147, "only from {first}");
    assert_eq!(
        text[1..],
        lines(first + 1, 190)[..],
        "from {first}, {now} up"
    );
    assert!(wire.try_iter().next().is_none(), "the terminal got input");
}

#[gpui::test]
fn issue_183_a_pointer_past_the_bottom_edge_goes_down_again(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    view.update(cx, |this, _| this.handoff.drag_select = true);
    // Look back first.
    view.update(cx, |this, _| {
        let destination = this.handoff.stamp.as_ref().map(|s| s.destination.clone());
        let destination = destination.unwrap_or_else(|| panic!("no destination"));
        let up = ClientPaneInputEvent::Mouse {
            kind: ClientMouseKind::ScrollUp,
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines: 100,
        };
        this.send_wheel(&destination, &InputTarget::Pane("t1".into()), vec![up])
            .unwrap_or_else(|e| panic!("{e}"));
    });
    run(&view, cx, "scrolled back", |this| offset(this) == 100);
    let from = at(&view, cx, 0, 95);
    let below = outside(&view, cx, false, from.x + px(4000.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::default());
    run(&view, cx, "back at the end", |this| offset(this) == 0);
    cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
    run(&view, cx, "it rests", |_| true);
    let text = copied(&view, cx);
    let whole = lines(95, 199);
    assert_eq!(text[..whole.len()], whole[..]);
    // Output that does not touch the selection leaves it; a pointer inside
    // the pane shortens it again.
    let to = at(&view, cx, 9, 198);
    cx.simulate_mouse_down(to, MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::shift());
    assert_eq!(copied(&view, cx), lines(95, 198));
}

/// What the selection holds changes under it: nothing old is copied.
#[gpui::test]
fn issue_183_a_changed_row_ends_the_long_selection(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    let mut surface = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        (**surface.unwrap_or_else(|| panic!("no surface"))).clone()
    });
    let selection = Selection {
        frame: Arc::new(surface.frame.clone()),
        anchor: (3, 5),
        end: (6, 8),
        dragging: true,
    };
    let mut long = Long::begin(&selection, &surface).unwrap_or_else(|| panic!("no history"));
    let part = long.absorb(&surface).unwrap_or_else(|| panic!("nothing"));
    assert!(long.shows(&part));
    let other = Selection {
        frame: Arc::new(surface.frame.clone()),
        ..part
    };
    assert!(!long.shows(&other), "one made anew at the same cells");
    let width = usize::from(surface.frame.width);
    surface.frame.cells[8 * width + 7].symbol = "#".into();
    assert!(long.absorb(&surface).is_some(), "beside it");
    surface.frame.cells[7 * width + 7].symbol = "#".into();
    assert!(long.absorb(&surface).is_none(), "inside it");
    // A program that reads the wheel would take the turns.
    surface.panes[0].mouse_reporting = true;
    assert!(Long::begin(&selection, &surface).is_none());
}

/// One turn at a time, up to a bound, and a drag that comes back to where
/// the visible part is one cell is no tap.
#[gpui::test]
fn issue_183_turns_wait_for_their_rows_and_end_at_a_bound(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    view.update(cx, |this, _| this.handoff.drag_select = true);
    let from = at(&view, cx, 9, 199);
    let above = outside(&view, cx, true, from.x);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(above, MouseButton::Left, Modifiers::default());
    view.update(cx, |this, cx| {
        let sent = |this: &Smoke| this.handoff.long.as_ref().and_then(|long| long.sent);
        assert!(this.turn_under_selection(cx));
        let first = sent(this);
        assert!(first.is_some(), "no turn");
        assert!(this.turn_under_selection(cx));
        assert_eq!(sent(this), first, "a second turn before the first is drawn");
    });
    run(&view, cx, "out of sight", |this| offset(this) > 60);
    view.update(cx, |this, cx| {
        let Some(long) = &mut this.handoff.long else {
            panic!("no long selection")
        };
        long.sent = None;
        let kept = long.rows.clone();
        long.rows
            .extend((1_000_000..).take(MAX_CELLS).map(|row| (row, Vec::new())));
        assert!(this.turn_under_selection(cx));
        assert_eq!(this.terminal.live.status, "The selection cannot be longer");
        let Some(long) = &mut this.handoff.long else {
            panic!("no long selection")
        };
        assert_eq!(long.sent, None);
        long.rows = kept;
    });
    // Back inside, onto the last cell of the pane.
    let last = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no surface"));
        let rect = surface.panes[0].inner_rect;
        let cell = (rect.x + rect.width - 1, rect.y + rect.height - 1);
        let bounds = this.terminal.geometry.cell_bounds(surface, cell);
        bounds.unwrap_or_else(|| panic!("no cell")).center()
    });
    cx.simulate_mouse_move(last, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(last, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |this, _| {
        assert!(!this.handoff.passive_highlight, "taken for a tap");
        let text = this.selected_text(false).unwrap_or_default();
        assert!(text.lines().count() > 10, "{text}");
    });
}
