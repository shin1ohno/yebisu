use super::{
    super::{
        Screen,
        tests::{COMPACT, WIDE, bounds, open, settle, tap, window},
    },
    *,
};
use gpui::{Edges, Entity, Keystroke, TestAppContext, VisualTestContext, WindowInsets};

fn insets(ime: Edges<Pixels>) -> WindowInsets {
    WindowInsets {
        safe_area: Edges {
            top: px(24.),
            bottom: px(20.),
            ..Edges::default()
        },
        ime,
        ..WindowInsets::default()
    }
}

fn bottom(height: f32) -> Edges<Pixels> {
    Edges {
        bottom: px(height),
        ..Edges::default()
    }
}

/// A docked or split keyboard along the whole width shortens the screen, a
/// floating one lies over it, as for the terminal (shell/fit.rs).
#[gpui::test]
fn only_a_docked_keyboard_takes_room(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    let floating = Edges {
        left: px(500.),
        right: px(400.),
        ..bottom(300.)
    };
    for (ime, end) in [
        (Edges::default(), 1012.),
        (bottom(320.), 712.),
        (bottom(90.), 942.),
        (floating, 1012.),
    ] {
        view.update(cx, |this, _| this.shell.fit.insets = Some(insets(ime)));
        settle(&view, cx);
        assert_eq!(bounds(cx, "night-header").top(), px(24.));
        assert_eq!(bounds(cx, "night-search").bottom(), px(end), "{ime:?}");
    }
}

#[gpui::test]
fn every_control_of_the_header_is_a_touch_target(cx: &mut TestAppContext) {
    for size in [WIDE, (744., 1133.), COMPACT, (320., 700.)] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Report);
        let header = bounds(cx, "night-header");
        assert_eq!(header.size.width, px(size.0));
        for control in ["night-back", "night-refresh"] {
            let at = bounds(cx, control);
            assert!(
                at.size.width >= px(metric::TOUCH) && at.size.height >= px(metric::TOUCH),
                "{control} at {size:?}: {at:?}"
            );
            assert!(at.is_contained_within(&header), "{control} {at:?}");
        }
        for tab in ["night-segment-0", "night-segment-1"] {
            let at = bounds(cx, tab);
            assert!(at.is_contained_within(&header), "{tab} at {size:?}: {at:?}");
        }
    }
}

/// A key that the screen took is given up when it is released, so that the
/// terminal's own handling is not confused after closing.
#[gpui::test]
fn keys_do_not_stay_consumed(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    tap(cx, "night-numbers");
    let taken = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.actions.consumed.contains("x"))
    };
    cx.simulate_keystrokes("x");
    assert!(taken(&view, cx));
    let keystroke = Keystroke::parse("x").unwrap_or_else(|e| panic!("{e}"));
    cx.simulate_event(KeyUpEvent { keystroke });
    assert!(!taken(&view, cx));
}
