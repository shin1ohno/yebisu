use super::{
    super::{
        Screen,
        fake::{self, Fake, NOW, Wish, uid},
        scrub::FULL_WITHIN,
        tests::{COMPACT, WIDE, bounds, finger, open, settle, tap, window},
    },
    *,
};
use crate::shell::style::metric;
use gpui::{
    Entity, Modifiers, MouseButton, TestAppContext, TouchPhase, VisualTestContext, point, px,
};
use yebisu_recall::model::Origin;

/// The player on the evidence of the first waiting task.
fn play(
    cx: &mut TestAppContext,
    size: (f32, f32),
) -> (Entity<Smoke>, &mut VisualTestContext, Fake) {
    let (view, cx, fake) = window(cx, size);
    open(&view, cx, Screen::Report);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.night_open_fact(1, 0, window, cx));
    });
    settle(&view, cx);
    let _ = fake.wishes();
    (view, cx, fake)
}

fn commands(fake: &Fake) -> Vec<Command> {
    fake.wishes()
        .into_iter()
        .map(|wish| match wish {
            Wish::Command(command) => command,
            other => panic!("{other:?} is no command"),
        })
        .collect()
}

fn seeks(fake: &Fake) -> Vec<Moment> {
    commands(fake)
        .into_iter()
        .map(|command| match command {
            Command::Seek(at) => at,
            other => panic!("{other:?} is no seek"),
        })
        .collect()
}

fn track() -> Track {
    Track::new(fake::span().from, fake::span().to)
}

/// The moment at `share` of the time line's width, and its place.
fn on_the_line(cx: &mut VisualTestContext, share: f32) -> (f32, f32, Moment) {
    let line = bounds(cx, "night-timeline");
    (
        f32::from(line.left()) + f32::from(line.size.width) * share,
        line.center().y.into(),
        track().moment(share),
    )
}

#[track_caller]
fn near(at: Moment, expected: Moment, within: u64) {
    assert!(
        at.0.abs_diff(expected.0) <= within,
        "{at:?} is not near {expected:?}"
    );
}

/// A finger's drag arrives as touch phases, never as a pointer.
#[gpui::test]
fn a_finger_drags_the_moment(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, fake) = play(cx, size);
        let (x, y, start) = on_the_line(cx, 0.25);
        let (to, _, end) = on_the_line(cx, 0.75);
        // A point of the narrow line is more than a minute.
        let point_ms = 27_600_000 / (size.0 as u64 - 40);
        finger(cx, TouchPhase::Started, x, y);
        finger(cx, TouchPhase::Moved, x + 20., y);
        finger(cx, TouchPhase::Moved, to, y);
        finger(cx, TouchPhase::Ended, to, y);
        cx.run_until_parked();
        let moved = seeks(&fake);
        near(moved[0], start, 2 * point_ms);
        near(*moved.last().unwrap_or(&start), end, 2 * point_ms);
        assert!(moved.is_sorted(), "{moved:?}");
        view.read_with(cx, |this, _| {
            let player = this.shell.night.player().unwrap_or_else(|| panic!("gone"));
            assert!(player.drag.is_none());
            // Until the picture comes the time shown is the one asked for.
            assert_eq!(player.at(), moved.last().copied());
        });
        // A plain tap is a start and an end.
        finger(cx, TouchPhase::Started, x, y);
        finger(cx, TouchPhase::Ended, x, y);
        cx.run_until_parked();
        near(*seeks(&fake).last().unwrap_or(&end), start, 2 * point_ms);
    }
}

#[gpui::test]
fn a_finger_that_moves_away_drags_finer(cx: &mut TestAppContext) {
    let (_, cx, fake) = play(cx, WIDE);
    let (x, y, start) = on_the_line(cx, 0.5);
    // 150 points above the band: a thirty-second of the way.
    let away = y - FULL_WITHIN - 150.;
    finger(cx, TouchPhase::Started, x, y);
    finger(cx, TouchPhase::Moved, x, away);
    finger(cx, TouchPhase::Moved, x + 320., away);
    cx.run_until_parked();
    assert!(cx.debug_bounds("night-time-note").is_some());
    let moved = seeks(&fake).last().map_or(0, |at| at.since(start));
    let (_, _, ten) = on_the_line(cx, 0.5 + 10. / 1344.);
    near(start.plus(moved), ten, 2_000);
    // The finger is far above the line, and the drag is still the line's.
    finger(cx, TouchPhase::Ended, x + 320., away);
}

/// The system takes a finger away for its own gesture: nothing happened.
#[gpui::test]
fn a_cancelled_drag_goes_back(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, WIDE);
    let (x, y, _) = on_the_line(cx, 0.9);
    finger(cx, TouchPhase::Started, x, y);
    finger(cx, TouchPhase::Moved, x - 200., y);
    finger(cx, TouchPhase::Cancelled, x - 200., y);
    cx.run_until_parked();
    assert_eq!(seeks(&fake).last(), Some(&fake::at(152)));
    view.read_with(cx, |this, _| {
        assert!(this.shell.night.player().is_some_and(|p| p.drag.is_none()));
    });
}

#[gpui::test]
fn the_pointer_drags_the_moment_also_outside_the_line(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, WIDE);
    let (x, y, start) = on_the_line(cx, 0.2);
    let (to, _, end) = on_the_line(cx, 0.6);
    let at = |x: f32, y: f32| point(px(x), px(y));
    cx.simulate_mouse_down(at(x, y), MouseButton::Left, Modifiers::default());
    // Within the band the time follows fully, also above the line.
    cx.simulate_mouse_move(at(to, y - 40.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(to, y - 40.), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let moved = seeks(&fake);
    near(moved[0], start, 25_000);
    near(*moved.last().unwrap_or(&start), end, 50_000);
    // Let go: moving on does nothing.
    cx.simulate_mouse_move(at(x, y), None, Modifiers::default());
    cx.run_until_parked();
    assert!(fake.wishes().is_empty());
    view.read_with(cx, |this, _| {
        assert!(this.shell.night.player().is_some_and(|p| p.drag.is_none()));
    });
}

#[gpui::test]
fn the_controls_and_the_keys_do_the_same(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, fake) = play(cx, size);
        for control in [
            "night-step-before",
            "night-play",
            "night-step-after",
            "night-player-menu",
            "night-speed-2",
        ] {
            let at = bounds(cx, control);
            assert!(
                at.size.width >= px(metric::TOUCH) && at.size.height >= px(metric::TOUCH),
                "{control}: {at:?}"
            );
            assert!(at.right() <= px(size.0), "{control}: {at:?}");
        }
        tap(cx, "night-play");
        tap(cx, "night-speed-1");
        tap(cx, "night-speed-2");
        tap(cx, "night-play");
        tap(cx, "night-step-after");
        tap(cx, "night-step-before");
        let by_touch = commands(&fake);
        assert_eq!(
            by_touch,
            [
                Command::Play { speed: 1. },
                Command::Play { speed: 8. },
                Command::Play { speed: 60. },
                Command::Pause,
                Command::Step(Direction::After),
                Command::Step(Direction::Before),
            ]
        );
        view.update(cx, |this, cx| {
            this.with_player(cx, |player| player.speed = 1.);
        });
        cx.simulate_keystrokes("space up up up space right left down");
        cx.run_until_parked();
        let mut by_key = commands(&fake);
        // Up at the fastest speed says it once more.
        by_key.dedup();
        assert_eq!(by_key, by_touch);
    }
}

/// At its end a recording starts over instead of doing nothing.
#[gpui::test]
fn play_at_the_end_starts_over(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, WIDE);
    fake.set_picture(fake::picture(NOW, 9));
    settle(&view, cx);
    tap(cx, "night-play");
    assert_eq!(
        commands(&fake),
        [
            Command::Seek(fake::span().from),
            Command::Play { speed: 1. }
        ]
    );
}

#[gpui::test]
fn a_touch_on_the_screen_enlarges_it_at_the_mark(cx: &mut TestAppContext) {
    let (view, cx, _) = play(cx, COMPACT);
    let zoom = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let player = this.shell.night.player().unwrap_or_else(|| panic!("gone"));
            (player.enlarged.get(), player.pan.offset())
        })
    };
    // 100 columns on 375 points cannot be read: it starts enlarged.
    assert!(zoom(&view, cx).0);
    tap(cx, "night-stage");
    settle(&view, cx);
    assert_eq!(zoom(&view, cx), (false, point(px(0.), px(0.))));
    tap(cx, "night-stage");
    settle(&view, cx);
    assert!(zoom(&view, cx).0);
    view.read_with(cx, |this, _| {
        let player = this.shell.night.player().unwrap_or_else(|| panic!("gone"));
        assert!(player.pan.max_offset().x > px(0.), "nothing to pan");
    });
}

#[gpui::test]
fn forgetting_is_asked_once_more(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, COMPACT);
    let mac = "me@mac-mini".to_owned();
    tap(cx, "night-player-menu");
    tap(cx, "night-forget");
    assert!(fake.wishes().is_empty(), "nothing is forgotten yet");
    tap(cx, "night-forget-cancel");
    assert!(cx.debug_bounds("night-card").is_none());
    assert!(fake.wishes().is_empty());

    tap(cx, "night-player-menu");
    tap(cx, "night-forget");
    // Escape closes the question and not the player.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("night-player").is_some());
    assert!(cx.debug_bounds("night-card").is_none());

    tap(cx, "night-player-menu");
    tap(cx, "night-forget");
    tap(cx, "night-forget-confirm");
    assert_eq!(
        fake.wishes(),
        [Wish::Control(mac.clone(), uid(2), Action::Forget)]
    );
    // Pausing needs no question, and once done it can be undone.
    tap(cx, "night-player-menu");
    tap(cx, "night-pause-recording");
    let mut state = fake::state();
    let mut shown = state.hosts[0].terminals.to_vec();
    shown[1].paused = true;
    state.hosts[0].terminals = shown.into();
    fake.set_state(state);
    settle(&view, cx);
    tap(cx, "night-player-menu");
    tap(cx, "night-pause-recording");
    assert_eq!(
        fake.wishes(),
        [
            Wish::Control(mac.clone(), uid(2), Action::Pause),
            Wish::Control(mac, uid(2), Action::Resume),
        ]
    );
}

/// An imported record that was opened as a recording shows its text instead.
#[gpui::test]
fn a_recording_without_screens_opens_as_text(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, WIDE);
    fake.set_stage(Stage::Text(Origin::ClaudeRecord));
    settle(&view, cx);
    settle(&view, cx);
    assert_eq!(fake.wishes().first(), Some(&Wish::Pages(uid(2))));
    assert!(cx.debug_bounds("night-player").is_none());
    assert!(cx.debug_bounds("night-text-empty").is_some());
}

#[gpui::test]
fn a_recording_that_cannot_be_shown_says_why(cx: &mut TestAppContext) {
    let (view, cx, fake) = play(cx, WIDE);
    for stage in [
        Stage::Opening,
        Stage::Fetching { done: 1, total: 2 },
        Stage::Unreachable,
        Stage::Gone,
        Stage::Locked,
    ] {
        fake.set_stage(stage);
        settle(&view, cx);
        assert!(cx.debug_bounds("night-stage").is_none(), "{stage:?}");
        assert!(cx.debug_bounds("night-timeline").is_some());
    }
}
