//! A finger for the swipe tests: raw touches through GPUI's own recognizer,
//! and the frames that its momentum runs on.
use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px};
use std::time::{Duration, Instant};

/// GPUI's `VELOCITY_ASSUME_STOPPED_GAP`: a lift this long after the last move
/// starts no coast.
const STOPPED: Duration = Duration::from_millis(40);
/// Swipes to try before a stalled machine is given up on (issue #180).
const TRIES: usize = 20;

pub(crate) fn finger(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(7),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

pub(crate) fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// Drags by (`x`, `y`) in four steps and ends with `last` where it stopped.
pub(crate) fn drag(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    x: f32,
    y: f32,
    last: TouchPhase,
) {
    finger(cx, TouchPhase::Started, from);
    for part in 1..=4 {
        let part = part as f32 / 4.;
        finger(
            cx,
            TouchPhase::Moved,
            from + point(px(x * part), px(y * part)),
        );
    }
    finger(cx, last, from + point(px(x), px(y)));
    cx.run_until_parked();
}

/// A flick by (`x`, `y`) that is sure to coast: GPUI measures its speed on
/// the wall clock, so a try that a loaded machine stretched is made again.
/// `before` runs before each try.
pub(crate) fn flick(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    x: f32,
    y: f32,
    mut before: impl FnMut(&mut VisualTestContext),
) {
    for _ in 0..TRIES {
        before(cx);
        let mut widest = Duration::ZERO;
        let mut sent = Instant::now();
        finger(cx, TouchPhase::Started, from);
        for part in 1..=4 {
            let due = sent + Duration::from_millis(4);
            while Instant::now() < due {
                std::hint::spin_loop();
            }
            let part = part as f32 / 4.;
            let next = Instant::now();
            finger(
                cx,
                TouchPhase::Moved,
                from + point(px(x * part), px(y * part)),
            );
            widest = widest.max(sent.elapsed());
            sent = next;
        }
        finger(cx, TouchPhase::Ended, from + point(px(x), px(y)));
        widest = widest.max(sent.elapsed());
        cx.run_until_parked();
        if widest < STOPPED {
            return;
        }
    }
    panic!("{TRIES} flicks stalled for {STOPPED:?} or more");
}

/// Runs `count` display frames.
pub(crate) fn frames(cx: &mut VisualTestContext, count: usize) {
    for _ in 0..count {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}
