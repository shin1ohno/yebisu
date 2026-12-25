//! A finger for the swipe tests: raw touches through GPUI's own recognizer,
//! the frames that its momentum runs on, and a split to swipe over.
use crate::app::Smoke;
use gpui::{
    Entity, InputEvent as _, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{PaneSurfacePane, SurfaceRect};
use sheprd_commands::Command;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// GPUI's `VELOCITY_ASSUME_STOPPED_GAP`: a lift this long after the last move
/// starts no coast.
const STOPPED: Duration = Duration::from_millis(40);
/// Swipes to try before a stalled machine is given up on (issue #180).
const TRIES: usize = 20;

fn touch(phase: TouchPhase, position: Point<Pixels>) -> TouchEvent {
    TouchEvent {
        id: TouchId(7),
        phase,
        position,
        predicted_position: None,
        force: None,
    }
}

pub(crate) fn finger(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(touch(phase, position));
}

pub(crate) fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// Sends the finger's `phases` at `at` while the reader thread holds the
/// mailbox, as it does while it applies each publication (issue #160), and
/// then makes `change` before anything is drawn.
pub(crate) fn while_busy(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    phases: &[TouchPhase],
    change: impl FnOnce(&mut Smoke),
) {
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    let (locked, is_locked) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let guard = inbox.lock();
        let _ = locked.send(guard.is_ok());
        let _ = released.recv_timeout(Duration::from_secs(10));
    });
    assert_eq!(
        is_locked.recv_timeout(Duration::from_secs(10)).ok(),
        Some(true),
        "the helper never held the mailbox"
    );
    cx.update(|window, cx| {
        for phase in phases {
            window.dispatch_event(touch(*phase, at).to_platform_input(), cx);
        }
        view.update(cx, |this, _| change(this));
        // The next draw comes after this update.
        let _ = release.send(());
    });
    assert!(holder.join().is_ok());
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

/// A flick by (`x`, `y`) that is sure to coast. GPUI measures its speed on
/// the wall clock, so its touches come in one go, with no drawing between
/// them, and a try that a loaded machine stretched is made again. `before`
/// runs before each try.
pub(crate) fn flick(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    x: f32,
    y: f32,
    mut before: impl FnMut(&mut VisualTestContext),
) {
    for _ in 0..TRIES {
        before(cx);
        let widest = cx.update(|window, cx| {
            let mut widest = Duration::ZERO;
            let mut sent = Instant::now();
            let mut send = |phase, part: f32| {
                let next = Instant::now();
                let position = from + point(px(x * part), px(y * part));
                window.dispatch_event(touch(phase, position).to_platform_input(), cx);
                widest = widest.max(sent.elapsed());
                sent = next;
            };
            send(TouchPhase::Started, 0.);
            for part in 1..=4 {
                let due = Instant::now() + Duration::from_millis(4);
                while Instant::now() < due {
                    std::hint::spin_loop();
                }
                send(TouchPhase::Moved, part as f32 / 4.);
            }
            send(TouchPhase::Ended, 1.);
            widest
        });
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

/// Polls the terminal as the app's timer does until `done`.
pub(crate) fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: {}",
            view.read_with(cx, |this, _| this.terminal.live.status.clone())
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A pane of a Herdr 1 frame, 24 rows high, whose program reads the mouse.
pub(crate) fn pane(id: &str, focused: bool, x: u16, width: u16) -> PaneSurfacePane {
    let rect = SurfaceRect {
        x,
        y: 0,
        width,
        height: 24,
    };
    PaneSurfacePane {
        pane_id: id.into(),
        content_revision: 1,
        rect,
        inner_rect: rect,
        scrollbar_rect: None,
        scroll: None,
        focused,
        mouse_reporting: true,
        sgr_pixel_mouse: false,
        alternate_screen_active: true,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// What each Herdr 2 terminal was sent: its channel and the bytes.
pub(crate) type Wire = mpsc::Receiver<(u32, Vec<u8>)>;

/// A drawn Herdr 2 tab of three panes side by side, the last one focused.
pub(crate) fn three_panes<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(2400.), px(1200.)));
    let (backend, wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.shell
            .single_pane
            .set_mailbox(crate::shell::single_pane::Mailbox::detached());
        this.select_host(host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, "connected", |this| {
        this.terminal.live.connected && this.terminal.input.ready
    });
    for count in [2, 3] {
        pump(&view, cx, "split available", |this| {
            crate::actions::catalog(&this.terminal)
                .iter()
                .any(|a| a.info.command == Command::SplitRight && a.available)
        });
        view.update(cx, |this, _| {
            this.run_action(Command::SplitRight)
                .unwrap_or_else(|e| panic!("split {count}: {e}"));
        });
        pump(&view, cx, "split", |this| {
            this.terminal.input.ready && this.pager().is_some_and(|pager| pager.count() == count)
        });
    }
    (view, cx, wire)
}

/// Types `text` as UIKit does and returns the channel it is written to; no
/// other terminal may get anything meanwhile.
pub(crate) fn typed(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    text: &str,
) -> (u32, Vec<(u32, Vec<u8>)>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            gpui::EntityInputHandler::replace_text_in_range(this, None, text, window, cx);
        });
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        cx.run_until_parked();
        view.update(cx, |this, cx| this.poll_terminal(cx));
        if let Ok((channel, bytes)) = wire.recv_timeout(Duration::from_millis(5)) {
            let found = String::from_utf8_lossy(&bytes).contains(text);
            seen.push((channel, bytes));
            if found {
                return (channel, seen);
            }
        }
        assert!(Instant::now() < deadline, "{text:?} not written: {seen:?}");
    }
}
