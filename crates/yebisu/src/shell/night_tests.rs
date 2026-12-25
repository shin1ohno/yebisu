//! What the three screens share: how they open, whom the keys belong to and
//! the way back. The keys against a real peer are in
//! `footer_tests/night_keys.rs`.
use super::{
    fake::{self, Fake, Wish},
    *,
};
use crate::shell::footer::keys::KeyOwner;
use gpui::{
    Bounds, Entity, Modifiers, Pixels, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};

pub(super) const WIDE: (f32, f32) = (1376., 1032.);
pub(super) const COMPACT: (f32, f32) = (375., 900.);

/// A window without a terminal and with a made-up night.
pub(super) fn window(
    cx: &mut TestAppContext,
    (width, height): (f32, f32),
) -> (Entity<Smoke>, &mut VisualTestContext, Fake) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(height)));
    let fake = Fake::night_of_twenty();
    view.update(cx, |this, _| this.use_fake_night(fake.clone()));
    (view, cx, fake)
}

pub(super) fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, screen: Screen) {
    let opened =
        cx.update(|window, cx| view.update(cx, |this, cx| this.open_night(screen, window, cx)));
    assert!(opened, "{screen:?} did not open");
    settle(view, cx);
}

/// Lets the poll take what the fake has, and draws.
pub(super) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.poll_night(cx);
        cx.notify();
    });
    cx.run_until_parked();
}

#[track_caller]
pub(super) fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

#[track_caller]
pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// One phase of a finger, as UIKit sends it.
pub(super) fn finger(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position: point(px(x), px(y)),
        predicted_position: None,
        force: None,
    });
}

fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (Option<Screen>, bool) {
    view.read_with(cx, |this, _| {
        (this.shell.night.open, this.shell.night.above.is_some())
    })
}

#[gpui::test]
fn the_keys_open_and_close_the_screens_with_nothing_focused(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    cx.run_until_parked();
    for (keys, screen) in [
        ("cmd-shift-r", Screen::Report),
        ("cmd-shift-f", Screen::Search),
    ] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(shown(&view, cx), (Some(screen), false), "{keys}");
        assert!(cx.debug_bounds("night").is_some());
        // The test's keys have no key-up of their own.
        view.update(cx, |this, _| this.shortcut_let_go());
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(shown(&view, cx), (None, false), "{keys} again");
        assert!(cx.debug_bounds("night").is_none());
        view.update(cx, |this, _| this.shortcut_let_go());
    }
    // From one to the other without the terminal in between.
    cx.simulate_keystrokes("cmd-shift-r cmd-shift-f");
    assert_eq!(shown(&view, cx), (Some(Screen::Search), false));
    // Other keys with the same letters are not theirs.
    cx.simulate_keystrokes("escape cmd-r cmd-alt-shift-f shift-f");
    assert_eq!(shown(&view, cx), (None, false));
}

#[gpui::test]
fn escape_goes_back_one_step_at_a_time(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    tap(cx, "night-fact-1-0");
    assert_eq!(shown(&view, cx), (Some(Screen::Report), true));
    assert!(cx.debug_bounds("night-player").is_some());
    let _ = fake.wishes();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), (Some(Screen::Report), false));
    assert!(cx.debug_bounds("night-report").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), (None, false));
}

#[gpui::test]
fn the_list_is_where_it_was_after_a_recording(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    let offset = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.night.report.main.handle().offset())
    };
    view.update(cx, |this, cx| {
        this.shell
            .night
            .report
            .main
            .handle()
            .set_offset(point(px(0.), px(-700.)));
        cx.notify();
    });
    cx.run_until_parked();
    let before = offset(&view, cx);
    assert_eq!(before.y, px(-700.));
    let row = bounds(cx, "night-task-4");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.night_open_fact(4, 0, window, cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("night-report").is_none());
    tap(cx, "night-back");
    assert_eq!(offset(&view, cx), before);
    assert_eq!(bounds(cx, "night-task-4"), row);
}

#[gpui::test]
fn nothing_opens_over_or_under_another_sheet(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    let try_open = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.open_night(Screen::Report, window, cx))
        })
    };
    view.update(cx, |this, _| this.settings_modal = true);
    assert!(!try_open(&view, cx));
    view.update(cx, |this, cx| {
        this.settings_modal = false;
        this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
    });
    assert!(!try_open(&view, cx), "a host is being added");
    view.update(cx, |this, cx| this.hosts_close(cx));
    // The list of hosts that opens by itself gives way.
    view.update(cx, |this, _| this.shell.hosts_sheet.open_list());
    assert!(try_open(&view, cx));
    view.read_with(cx, |this, _| {
        assert!(!this.shell.hosts_sheet.visible());
        assert_eq!(this.key_owner(), KeyOwner::Night);
    });
    // The forward sheet does not open over it.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.setup.hosts = vec!["sandbox".into()];
            this.open_forward_sheet("sandbox".into(), window, cx);
            assert!(!this.forward_sheet_open());
        });
    });
}

#[gpui::test]
fn the_screen_takes_the_keys_again_after_settings(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    for screen in Screen::ALL {
        open(&view, cx, screen);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.end_settings_modal(window, cx));
        });
        settle(&view, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(shown(&view, cx), (None, false), "{screen:?}");
    }
}

#[gpui::test]
fn the_first_run_screen_has_both_doors(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    settle(&view, cx);
    for (button, screen) in [
        ("first-run-night-report", Screen::Report),
        ("first-run-search-everything", Screen::Search),
    ] {
        tap(cx, button);
        assert_eq!(shown(&view, cx), (Some(screen), false));
        tap(cx, "night-back");
        assert_eq!(shown(&view, cx), (None, false));
    }
}

#[gpui::test]
fn the_tabs_change_the_screen(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Report);
        tap(cx, "night-segment-1");
        assert_eq!(shown(&view, cx), (Some(Screen::Search), false));
        tap(cx, "night-segment-0");
        assert_eq!(shown(&view, cx), (Some(Screen::Report), false));
    }
}

/// A touch or a key anywhere is a use; an app that only stays open is not.
#[gpui::test]
fn only_touches_and_keys_count_as_use(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    settle(&view, cx);
    let used = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.shell.night.used.take())
    };
    let _ = used(&view, cx);
    settle(&view, cx);
    assert!(!used(&view, cx), "a frame is no use");
    cx.simulate_keystrokes("a");
    assert!(used(&view, cx), "a key");
    cx.simulate_click(point(px(700.), px(500.)), Modifiers::default());
    assert!(used(&view, cx), "a touch");
}

#[gpui::test]
fn a_report_is_not_asked_for_with_every_look(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    assert_eq!(fake.wishes(), [Wish::Report(fake::FROM, fake::NOW)]);
    view.update(cx, |this, _| {
        this.night_lifecycle(gpui::AppLifecyclePhase::Active);
    });
    assert_eq!(fake.wishes(), []);
    // Two minutes later the app comes back to the front.
    view.update(cx, |this, _| {
        this.shell.night.now = Some(fake::NOW.plus(120_000));
        this.night_lifecycle(gpui::AppLifecyclePhase::Active);
    });
    assert_eq!(
        fake.wishes(),
        [Wish::Report(fake::FROM, fake::NOW.plus(120_000))]
    );
}
