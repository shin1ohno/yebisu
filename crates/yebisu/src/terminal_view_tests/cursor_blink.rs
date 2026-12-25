//! herdr-app #1121: the cursor blinks when the person turned it on.
use super::*;
use sheprd_client::protocol::CursorState;
use std::sync::Arc;

/// A little over half a blink: the clock may stand just short of it.
const HALF: Duration = Duration::from_millis(610);

/// Shows a cursor of `shape` where the mock peer has its own.
fn shape(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, shape: u8) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        surface.frame.cursor = Some(CursorState {
            x: 2,
            y: 1,
            visible: true,
            shape,
        });
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
}

/// Whether a filled cursor is on screen. Nothing here asks for a redraw.
fn lit(cx: &mut VisualTestContext) -> bool {
    let color = gpui::Background::from(gpui::rgba(0xd8dee980));
    cx.update(|window, _| {
        let quads = window.painted_quads();
        quads.iter().any(|quad| quad.background == color)
    })
}

fn after(cx: &mut VisualTestContext, time: Duration) -> bool {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
    lit(cx)
}

fn focused(cx: &mut TestAppContext) -> (gpui::Entity<Smoke>, &mut VisualTestContext) {
    // Quiet: no later frame of its own moves the cursor.
    let (view, cx) = terminal_on(cx, mock_peer::connect_quiet());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn issue_1121_a_blinking_cursor_goes_dark_and_a_key_lights_it(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    // As it always was, until the person asks for more.
    shape(&view, cx, 5);
    assert!(lit(cx));
    assert!(after(cx, HALF), "steady by default");

    view.update(cx, |this, cx| {
        this.terminal_look.cursor_blink = true;
        cx.notify();
    });
    for asked in [0, 1, 3, 5] {
        shape(&view, cx, asked);
        assert!(lit(cx), "{asked} starts lit");
        assert!(!after(cx, HALF), "{asked} goes dark");
        assert!(after(cx, HALF), "{asked} comes back");
        assert!(!after(cx, HALF), "{asked} goes dark again");
    }
    cx.simulate_keystrokes("a");
    assert!(lit(cx), "typing lights it");
    assert!(after(cx, HALF / 2), "for a whole half");
    assert!(!after(cx, HALF / 2));

    for asked in [2, 4, 6] {
        shape(&view, cx, asked);
        assert!(lit(cx) && after(cx, HALF), "{asked} was asked to be steady");
    }
}

/// A view that keys do not reach has the hollow cursor and no timer.
#[gpui::test]
fn issue_1121_the_cursor_rests_while_keys_go_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    view.update(cx, |this, cx| {
        this.terminal_look.cursor_blink = true;
        cx.notify();
    });
    shape(&view, cx, 5);
    assert!(!after(cx, HALF));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    cx.run_until_parked();
    after(cx, HALF);
    let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = drawn.clone();
    let _watch = cx.update(|_, cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
    for _ in 0..4 {
        after(cx, HALF);
    }
    assert_eq!(drawn.get(), 0, "no redraw is asked for");
}

/// The on-screen keyboard types with no key press, and a prompt that echoes
/// nothing leaves the cursor where it was.
#[gpui::test]
fn issue_1121_text_without_a_key_press_lights_the_cursor(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (view, cx) = focused(cx);
    view.update(cx, |this, _| this.terminal_look.cursor_blink = true);
    shape(&view, cx, 0);
    assert!(!after(cx, HALF), "dark");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, "a", window, cx);
        });
    });
    cx.run_until_parked();
    assert!(lit(cx), "typing lights it");
    assert!(after(cx, HALF / 2), "for a whole half");
}

/// Redraws the view is asked for in two blinks' time.
fn redraws(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    // A redraw that was due before still comes.
    after(cx, HALF);
    let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = drawn.clone();
    let _watch = cx.update(|_, cx| cx.observe(view, move |_, _| count.set(count.get() + 1)));
    for _ in 0..4 {
        after(cx, HALF);
    }
    drawn.get()
}

/// Only a cursor that blinks on screen, in the window in use, keeps a timer.
#[gpui::test]
fn issue_1121_a_cursor_that_does_not_blink_asks_for_no_redraw(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    shape(&view, cx, 0);
    assert_eq!(redraws(&view, cx), 0, "off by default");
    view.update(cx, |this, _| this.terminal_look.cursor_blink = true);
    shape(&view, cx, 0);
    assert!(redraws(&view, cx) > 0, "blinking");
    shape(&view, cx, 2);
    assert_eq!(redraws(&view, cx), 0, "steady");
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        let cursor = surface.frame.cursor.as_mut();
        let cursor = cursor.unwrap_or_else(|| panic!("cursor"));
        (cursor.visible, cursor.shape) = (false, 0);
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(redraws(&view, cx), 0, "a program hid it");
    shape(&view, cx, 0);
    assert!(redraws(&view, cx) > 0, "shown again");
    cx.deactivate_window();
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(redraws(&view, cx), 0, "another window is in use");
}

/// herdr-app #66: the drawn rows, the cell the IME asks for and the size the
/// host gets all follow the line height, at every size of window.
#[gpui::test]
fn issue_66_rows_and_ime_bounds_follow_the_line_height(cx: &mut TestAppContext) {
    let (view, cx) = focused(cx);
    let measured = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            let geometry = this.terminal.geometry;
            let cursor = geometry.cursor(this.terminal.live.surface.as_deref());
            let rows = this.terminal.size.map(|size| size.surface_size.rows);
            (geometry.cell_height, f32::from(cursor.size.height), rows)
        })
    };
    // Where the painter put the filled cursor and the IME's.
    let placed = |cx: &mut VisualTestContext| {
        shape(&view, cx, 0);
        let asked = view.read_with(cx, |this, _| {
            let live = &this.terminal.live;
            this.terminal.geometry.cursor(live.surface.as_deref())
        });
        let color = gpui::Background::from(gpui::rgba(0xd8dee980));
        cx.update(|window, _| {
            let quads = window.painted_quads();
            let quad = quads.iter().find(|quad| quad.background == color);
            let drawn = quad.unwrap_or_else(|| panic!("no cursor")).bounds;
            // Columns are a fraction of a pixel wide, rows here are whole.
            let asked = asked.scale(window.scale_factor());
            assert_eq!(drawn.origin.y, asked.origin.y);
            assert_eq!(drawn.size.height, asked.size.height);
        });
    };
    let (height, cursor, rows) = measured(cx);
    assert_eq!((height, cursor), (20., 20.));
    placed(cx);
    view.update(cx, |this, _| this.terminal.font.line_height = 0.8);
    let (tight, tight_cursor, more) = measured(cx);
    assert_eq!((tight, tight_cursor), (16., 16.));
    placed(cx);
    assert!(more > rows, "{more:?} rows after {rows:?}");
    // Herdr lays pictures out with the cell size it is told.
    let told = view.read_with(cx, |this, _| {
        this.terminal.size.map(|size| size.cell_height_px)
    });
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(told, Some((16. * scale) as u32));
    // A narrow window has its own size until the person chose one.
    cx.simulate_resize(size(px(320.), px(834.)));
    let (size, line) = cx.update(|window, cx| view.read(cx).terminal_font_metrics(window));
    assert_eq!(size, 13.);
    assert!((line - 18. * 0.8).abs() < 0.001, "{line}");
}
