//! The app's own event loop, woken by real threads. GPUI's test scheduler
//! runs a woken task only in `run_until_parked` and a timer only once its
//! clock was advanced, so a test here waits with `until` or `elapse`.
use super::*;
use crate::mock_peer;
use gpui::{AppContext as _, Entity, TestAppContext};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(1);
/// How far ahead a test sets a deadline: past what it checks before, on a
/// loaded machine too, and far short of the fallback.
pub(crate) const SOON: Duration = Duration::from_millis(400);

/// A view whose pollers only the event loop runs, with its first pass over.
pub(crate) fn driven(cx: &mut TestAppContext) -> Entity<Smoke> {
    cx.executor().allow_parking();
    // Inside the constructor, where the app's own loop starts too.
    let view = cx.new(|cx| {
        let mut this = Smoke::new(cx);
        this.drive_events(cx);
        this
    });
    cx.run_until_parked();
    view
}

/// An `Instant` that lies `time` back.
pub(crate) fn ago(time: Duration) -> Instant {
    Instant::now()
        .checked_sub(time)
        .unwrap_or_else(|| panic!("the machine started less than {time:?} ago"))
}

/// `time` passes, on the real clock (deadlines) and GPUI's (the timer).
pub(crate) fn elapse(cx: &mut TestAppContext, time: Duration) {
    let start = Instant::now();
    let mut passed = Duration::ZERO;
    while passed < time {
        std::thread::sleep(STEP);
        let now = start.elapsed();
        cx.executor().advance_clock(now - passed);
        passed = now;
        cx.run_until_parked();
    }
}

/// Waits for `done` with nothing but wakes. GPUI's clock passes only for the
/// gap between two passes and stops far short of the fallback.
#[track_caller]
pub(crate) fn until(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + PATIENCE;
    let mut gaps = FALLBACK / 2;
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |this, _| done(this)) {
            return;
        }
        assert!(Instant::now() < deadline, "no wake brought it: {what}");
        std::thread::sleep(STEP);
        if !gaps.is_zero() {
            cx.executor().advance_clock(STEP);
            gaps = gaps.saturating_sub(STEP);
        }
    }
}

fn passes(view: &Entity<Smoke>, cx: &mut TestAppContext) -> u64 {
    view.read_with(cx, |this, _| this.events.passes)
}

/// The loop comes to rest: only its own passes and what they notified could
/// bring another, and the fallback at most one.
#[track_caller]
pub(crate) fn rests(view: &Entity<Smoke>, cx: &mut TestAppContext) {
    elapse(cx, Duration::from_millis(40));
    let before = passes(view, cx);
    elapse(cx, Duration::from_millis(100));
    let more = passes(view, cx) - before;
    assert!(more <= 1, "the loop never comes to rest: {more} passes");
}

/// The sheet says "Saving…" until the worker wrote the draft. That has to
/// draw it once more, on every page: nothing else does.
#[gpui::test]
fn a_finished_save_draws_again(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-save-draws-{}", std::process::id()));
    let view = driven(cx);
    view.update(cx, |this, _| {
        let host = crate::settings::SettingsHost::open(root.clone());
        this.settings = Some(host.unwrap_or_else(|e| panic!("settings: {e}")));
    });
    let ready = |this: &Smoke| this.settings.as_ref().is_some_and(|host| host.ready());
    until(&view, cx, "the settings", ready);
    let drawn = Arc::new(AtomicBool::new(true));
    let seen = Arc::clone(&drawn);
    let watch = cx.update(|cx| {
        cx.observe(&view, move |view, cx| {
            seen.store(ready(view.read(cx)), Ordering::Release);
        })
    });
    view.update(cx, |this, cx| {
        use crate::theme_picker::Palette;
        let next = match this.local_theme {
            Palette::OwnerDefault => Palette::HighContrast,
            Palette::HighContrast => Palette::OwnerDefault,
        };
        this.choose_local_theme(next, cx);
        assert!(!ready(this), "the save is on its way");
    });
    until(&view, cx, "the save", ready);
    rests(&view, cx);
    assert!(
        drawn.load(Ordering::Acquire),
        "last drawn while it was saving"
    );
    drop(watch);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn three_passes_come_at_once_and_then_one_every_gap() {
    let start = Instant::now();
    let mut pace = Pace::default();
    assert_eq!(pace.wait(start), Duration::ZERO);
    let mut now = start;
    let mut at = Vec::new();
    for _ in 0..6 {
        now += pace.wait(now);
        pace.passed(now);
        at.push((now - start).as_millis());
    }
    assert_eq!(at, [0, 0, 0, 4, 8, 12]);
    // After a quiet time the next ones are free again.
    now += Duration::from_millis(20);
    pace.passed(now);
    assert_eq!(pace.wait(now), Duration::ZERO);
}

#[test]
fn the_sleep_ends_at_the_deadline_or_the_fallback() {
    let now = Instant::now();
    let soon = Duration::from_millis(7);
    assert_eq!(sleep(now, None), FALLBACK);
    assert_eq!(sleep(now, Some(now + soon)), soon);
    assert_eq!(sleep(now, Some(now + FALLBACK * 9)), FALLBACK);
    // A deadline its poller left standing never spins the loop.
    assert_eq!(sleep(now, Some(now)), OVERDUE);
}

#[gpui::test]
fn an_idle_loop_passes_once_every_five_seconds(cx: &mut TestAppContext) {
    let view = driven(cx);
    let before = passes(&view, cx);
    for _ in 0..600 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    // 0.2 a second; the poll it replaced made 1,818 in this minute.
    assert_eq!(passes(&view, cx) - before, 12);
}

#[gpui::test]
fn a_raise_after_idle_brings_its_pass_at_once(cx: &mut TestAppContext) {
    let view = driven(cx);
    elapse(cx, Duration::from_millis(30));
    let before = passes(&view, cx);
    let raised = std::thread::spawn(wake::inherit(wake::raise)).join();
    assert!(raised.is_ok());
    // No clock was advanced: the pass waited for no timer.
    cx.run_until_parked();
    assert_eq!(passes(&view, cx), before + 1);
}

#[gpui::test]
fn a_notify_brings_one_pass_and_rests(cx: &mut TestAppContext) {
    let view = driven(cx);
    rests(&view, cx);
    let before = passes(&view, cx);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(passes(&view, cx), before + 1);
    rests(&view, cx);
}

/// The passes `Pace` lets through in `time`, and one more: `elapse` moves the
/// test clock in steps, so a timer may fire up to a step early.
fn most(time: Duration) -> u64 {
    let gaps = time.as_micros() / GAP.as_micros();
    u64::try_from(gaps).unwrap_or(u64::MAX) + u64::from(BURST) + 1
}

#[gpui::test]
fn a_flood_takes_at_most_one_pass_every_gap(cx: &mut TestAppContext) {
    let view = driven(cx);
    let stop = Arc::new(AtomicBool::new(false));
    let raises = Arc::new(AtomicU64::new(0));
    let flood = std::thread::spawn(wake::inherit({
        let (stop, raises) = (stop.clone(), raises.clone());
        move || {
            while !stop.load(Ordering::Acquire) {
                wake::raise();
                raises.fetch_add(1, Ordering::Relaxed);
                std::thread::yield_now();
            }
        }
    }));
    let before = passes(&view, cx);
    let start = Instant::now();
    elapse(cx, Duration::from_millis(400));
    let took = start.elapsed();
    let passed = passes(&view, cx) - before;
    stop.store(true, Ordering::Release);
    assert!(flood.join().is_ok());
    assert!(passed <= most(took), "{passed} passes in {took:?}");
    // The flood was real, and it did not starve the loop either.
    assert!(raises.load(Ordering::Relaxed) > passed);
    assert!(passed >= 2, "only {passed} passes in {took:?}");
}

#[gpui::test]
fn the_loop_ends_with_its_view(cx: &mut TestAppContext) {
    let view = driven(cx);
    let weak = view.downgrade();
    let wake = wake::current();
    cx.update(|_| drop(view));
    cx.run_until_parked();
    assert!(weak.upgrade().is_none(), "the loop holds its view");
    // A late worker of the closed window reaches nobody.
    wake.raise();
    cx.run_until_parked();
}

#[gpui::test]
fn a_herdr1_link_reaches_the_view_and_its_end_too(cx: &mut TestAppContext) {
    let view = driven(cx);
    let client = mock_peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("event-loop-herdr1");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    until(&view, cx, "the first frame", |this| {
        this.terminal.live.connected && this.terminal.live.surface.is_some()
    });
    // Waits for no clock either: the retired reader's end releases the dial.
    view.update(cx, |this, cx| {
        this.terminal.test_client = mock_peer::connect().ok();
        this.start_herdr1_connection("event-loop-herdr1".into(), cx);
    });
    until(&view, cx, "the second link", |this| {
        !this.terminal.reconnect_pending
            && this.terminal.test_client.is_none()
            && this.terminal.live.connected
    });
    rests(&view, cx);
}

#[gpui::test]
fn a_herdr2_session_reaches_the_view_and_its_end_too(cx: &mut TestAppContext) {
    let view = driven(cx);
    let probe = crate::core_mock::paste::Probe::default();
    let (backend, _) = crate::core_mock::Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("event-loop-herdr2");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    until(&view, cx, "the first frame", |this| {
        this.terminal.live.connected && this.terminal.live.surface.is_some()
    });
    probe.close.store(true, Ordering::Release);
    until(&view, cx, "the end of the session", |this| {
        !this.terminal.live.connected
            && this
                .terminal
                .core
                .as_ref()
                .is_some_and(|core| core.ended().is_some())
    });
    rests(&view, cx);
}

#[gpui::test]
fn an_edited_setting_is_saved_without_a_poll(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-event-loop-{}", std::process::id()));
    let view = driven(cx);
    view.update(cx, |this, cx| {
        let host = crate::settings::SettingsHost::open(root.clone());
        this.settings = Some(host.unwrap_or_else(|e| panic!("settings: {e}")));
        cx.notify();
    });
    until(&view, cx, "the stored settings", |this| {
        this.settings.as_ref().is_some_and(|host| host.ready())
    });
    // As the toolbar does: the field, then a frame.
    view.update(cx, |this, cx| {
        this.terminal.compact = true;
        cx.notify();
    });
    until(&view, cx, "the save", |this| {
        this.settings
            .as_ref()
            .is_some_and(|host| host.draft.compact && host.ready())
    });
    rests(&view, cx);
    let _ = std::fs::remove_dir_all(root);
}

/// Another thread that only reads a mailbox does not raise when it is done,
/// so a pass that found it locked runs again by itself.
#[gpui::test]
fn a_busy_mailbox_is_asked_again(cx: &mut TestAppContext) {
    let view = driven(cx);
    view.update(cx, |this, _| {
        this.select_host("event-loop-busy");
        this.terminal.link.reset();
        this.terminal.open = true;
    });
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    elapse(cx, Duration::from_millis(30));
    let held = inbox.lock().unwrap_or_else(|e| panic!("{e}"));
    wake::raise();
    let before = passes(&view, cx);
    let start = Instant::now();
    elapse(cx, Duration::from_millis(100));
    let while_held = passes(&view, cx) - before;
    // The raise brought one, the lock it found every other.
    assert!(
        (2..=most(start.elapsed())).contains(&while_held),
        "{while_held} passes"
    );
    let mut held = held;
    held.status = "left behind".into();
    held.dirty = true;
    drop(held);
    until(&view, cx, "what the mailbox held", |this| {
        this.terminal.live.status == "left behind"
    });
    rests(&view, cx);
}

#[test]
fn a_link_raises_when_it_is_given_up_and_when_it_does_not_start() {
    let wake = wake::tests::installed();
    let mut link = crate::link::Link::default();
    let generation = link.reset();
    assert!(wake.lower(), "the new mailbox says so");
    link.install(generation, Err(crate::Error::Ssh("refused".into())));
    assert!(wake.lower());
    assert!(link.take_update().is_some());
}

/// The end of a link may be drawn as one still connecting, so each end asks
/// for one more frame, a second link's too.
#[test]
fn each_end_of_a_link_is_noted_once() {
    let mut view = crate::terminal_view::TerminalView::default();
    for _ in 0..2 {
        view.link.reset();
        assert!(!view.note_ended_link(), "a link that has not ended");
        view.link.drained.store(true, Ordering::Release);
        assert!(view.note_ended_link());
        assert!(!view.note_ended_link(), "noted already");
    }
}
