//! A1 (4), review 13: a return within the grace asks the held Herdr 2 link
//! and dials it again only when no answer comes by the deadline. The link
//! under test is not lost (`Core::is_lost` is false) but does not answer:
//! the mock core's reader is stopped (`core_mock::transport::Control`).
//! NC: `LivenessReadsFlag` takes the flag for an answer, and the silent
//! link is kept.
use super::TICK;
use crate::{
    app::Smoke,
    core::liveness::DEADLINE,
    core_mock::{self, paste::Probe, transport::Control},
    grace::seams,
    hosts::mutants::{self, Mutant},
};
use gpui::{AppLifecyclePhase, Entity, TestAppContext};
use sheprd_core_client::CoreBackend;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

type Row = Result<(), String>;

const HOST: &str = "liveness-core";

fn backend() -> Result<CoreBackend, String> {
    core_mock::recorded(false)
        .map(|(backend, _)| backend)
        .map_err(|e| format!("peer: {e}"))
}

/// Polls until `ready` holds, for at most five seconds of real time.
fn until(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    failure: &str,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) -> Row {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(this)
        }) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(failure.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Opens `space-a` on a core `control` can stop, on an iPad whose system
/// grants background time. The core's own handle comes back, for the test
/// to ask it.
fn connected(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    control: Control,
) -> Result<CoreBackend, String> {
    let (core, _) =
        core_mock::controlled(Probe::default(), control).map_err(|e| format!("peer: {e}"))?;
    let dialed = core.clone();
    view.update(cx, |this, cx| {
        this.on_mac = false;
        this.grace.begin = seams::granted;
        this.grace.now = seams::now;
        this.setup.hosts.push(HOST.into());
        this.select_host(HOST);
        this.terminal.core_test_backend = Some(dialed);
        this.connect_named_core(HOST.into(), "space-a".into(), None, cx)
            .map_err(|e| format!("open space-a: {e}"))
    })?;
    until(view, cx, "space-a did not connect", |this| {
        this.terminal.live.connected
    })?;
    Ok(core)
}

/// Leaves for less than the grace and comes back; the next dial, if any,
/// gets a fresh mock core. The selected link's generation before the return.
fn leave_and_return(view: &Entity<Smoke>, cx: &mut TestAppContext) -> Result<u64, String> {
    let next = backend()?;
    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Background, cx);
        if this.terminal.core.is_none() {
            return Err("Background gave the link up".to_owned());
        }
        this.terminal.core_test_backend = Some(next);
        let generation = this.terminal.link.generation;
        this.lifecycle(AppLifecyclePhase::Active, cx);
        Ok(generation)
    })
}

/// Moves GPUI's clock past the deadline, a tick at a time.
fn pass_the_deadline(cx: &mut TestAppContext) {
    let mut waited = Duration::ZERO;
    while waited <= DEADLINE {
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
        waited += TICK;
    }
}

fn silent_link(cx: &mut TestAppContext) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let control = Control::default();
    let core = connected(&view, cx, control.clone())?;
    // Stop the reader at its next read, which a request of its own wakes:
    // the core is not lost, it only stops answering. That request is
    // answered once the reader resumes.
    control.read.arm();
    let asker = core.clone();
    std::thread::spawn(move || {
        let _ = asker.core().list(false);
    });
    let stopped = Instant::now() + Duration::from_secs(5);
    while !control.read.reached.load(Ordering::Acquire) {
        if Instant::now() >= stopped {
            control.read.resume();
            return Err("the reader did not stop".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let row = (|| {
        if core.core().is_lost() {
            return Err("the stopped core already counts as lost".to_owned());
        }
        let before = leave_and_return(&view, cx)?;
        let asked = view.update(cx, |this, _| this.grace.liveness.waiting());
        pass_the_deadline(cx);
        let after = view.update(cx, |this, _| this.terminal.link.generation);
        if asked != 1 {
            return Err(format!("{asked} links asked, not one"));
        }
        if after == before {
            return Err("the silent link was not dialed again".into());
        }
        until(&view, cx, "the new link did not connect", |this| {
            this.terminal.live.connected
        })
    })();
    control.read.resume();
    row
}

#[gpui::test]
fn a1_a_silent_held_link_is_dialed_again_at_the_deadline(cx: &mut TestAppContext) {
    assert_eq!(silent_link(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_reading_the_lost_flag_keeps_the_silent_link(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::LivenessReadsFlag, || silent_link(cx)),
        Err("the silent link was not dialed again".into())
    );
}

/// A held link that answers is kept, past the deadline too.
#[gpui::test]
fn a1_an_answering_held_link_is_kept(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connected(&view, cx, Control::default()).unwrap_or_else(|e| panic!("{e}"));
    let before = leave_and_return(&view, cx).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        until(&view, cx, "the link did not answer", |this| {
            this.grace.liveness.answered()
        }),
        Ok(())
    );
    pass_the_deadline(cx);
    view.update(cx, |this, _| {
        assert_eq!(this.grace.liveness.waiting(), 0);
        assert_eq!(
            this.terminal.link.generation, before,
            "a link that answered was dialed again"
        );
        assert!(this.terminal.core.is_some());
    });
}
