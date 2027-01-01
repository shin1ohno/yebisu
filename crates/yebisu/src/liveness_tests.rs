//! A1 (4), review 13: a return within the grace asks the held Herdr 2 link
//! and dials it again only when no answer comes by the deadline. The link
//! under test is not lost (`Core::is_lost` is false) but does not answer:
//! the mock core's reader is stopped (`core_mock::transport::Control`).
//! NC: `LivenessReadsFlag` takes the flag for an answer, and the silent
//! link is kept. Review B1: a hidden view auto-connect opened is dialed
//! again too, once its server answers; NC: `SilentSessionKept`.
use super::TICK;
use crate::{
    app::Smoke,
    core::liveness::DEADLINE,
    core_mock::{self, paste::Probe, transport::Control},
    grace::seams,
    hosts::mutants::{self, Mutant},
    terminal_view::TerminalView,
};
use gpui::{AppLifecyclePhase, Entity, TestAppContext};
use sheprd_core_client::CoreBackend;
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

type Row = Result<(), String>;

const HOST: &str = "liveness-core";
const HIDDEN: &str = "liveness-hidden";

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
    open(view, cx, core.clone())?;
    Ok(core)
}

/// Opens `space-a` on `dialed`.
fn open(view: &Entity<Smoke>, cx: &mut TestAppContext, dialed: CoreBackend) -> Row {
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
    })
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

/// Stops `core`'s reader at its next read, which a request of its own
/// wakes: the core is not lost, it only stops answering. That request is
/// answered once the reader resumes.
fn stop_reader(core: &CoreBackend, control: &Control) -> Row {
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
    Ok(())
}

fn silent_link(cx: &mut TestAppContext) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let control = Control::default();
    let core = connected(&view, cx, control.clone())?;
    stop_reader(&core, &control)?;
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
        view.update(cx, |this, _| this.grace.liveness.waiting()),
        1,
        "the return asked no link"
    );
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

fn hidden(this: &Smoke) -> Option<&TerminalView> {
    this.board.hidden_core.get(HIDDEN)
}

/// HIDDEN's server answers for `space-b`.
fn space_b(_: &str) -> crate::Result<BTreeSet<String>> {
    Ok(BTreeSet::from(["space-b".to_owned()]))
}

/// Opens `space-b` on HIDDEN as a hidden view auto-connect opened, on a
/// core `control` can stop, with its server answering for `space-b`.
fn hidden_connected(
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
        this.setup.hosts.push(HIDDEN.into());
        this.launch.running_probe = Some(Arc::new(space_b));
        this.board.hidden_core.insert(
            HIDDEN.into(),
            TerminalView {
                core_test_backend: Some(dialed),
                auto_connected: true,
                ..Default::default()
            },
        );
        this.resume_hidden_core(HIDDEN.into(), "space-b".into(), cx);
    });
    until(view, cx, "space-b did not connect", |this| {
        hidden(this).is_some_and(|view| view.live.connected)
    })?;
    Ok(core)
}

/// Review B1: the held hidden view auto-connect opened does not answer; at
/// the deadline it is dialed again, since its server still answers.
fn silent_hidden_link(cx: &mut TestAppContext) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let control = Control::default();
    let core = hidden_connected(&view, cx, control.clone())?;
    stop_reader(&core, &control)?;
    let row = (|| {
        if core.core().is_lost() {
            return Err("the stopped core already counts as lost".to_owned());
        }
        let next = backend()?;
        let before = view.update(cx, |this, cx| {
            this.lifecycle(AppLifecyclePhase::Background, cx);
            let Some(held) = this.board.hidden_core.get_mut(HIDDEN) else {
                return Err("the hidden view went".to_owned());
            };
            if held.core.is_none() {
                return Err("Background gave the hidden link up".to_owned());
            }
            held.core_test_backend = Some(next);
            let generation = held.link.generation;
            this.lifecycle(AppLifecyclePhase::Active, cx);
            Ok(generation)
        })?;
        let asked = view.update(cx, |this, _| this.grace.liveness.waiting());
        if asked != 1 {
            return Err(format!("{asked} links asked, not one"));
        }
        pass_the_deadline(cx);
        until(
            &view,
            cx,
            "the silent hidden link was not dialed again",
            |this| hidden(this).is_some_and(|view| view.link.generation != before),
        )?;
        until(&view, cx, "the new hidden link did not connect", |this| {
            hidden(this).is_some_and(|view| view.live.connected && view.auto_connected)
        })
    })();
    control.read.resume();
    row
}

#[gpui::test]
fn a1_b1_a_silent_auto_connected_hidden_link_is_dialed_again(cx: &mut TestAppContext) {
    assert_eq!(silent_hidden_link(cx), Ok(()));
}

#[gpui::test]
fn a1_nc_a_hidden_view_that_keeps_its_silent_session_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::SilentSessionKept, || silent_hidden_link(cx)),
        Err("the silent hidden link was not dialed again".into())
    );
}

/// herdr-app #2057: a held link that receives 2.7 MB when the app returns
/// answers only after it. Bytes that arrive are a sign of life: the link is
/// not dialed again, and the window keeps polling meanwhile.
#[gpui::test]
fn issue_2057_a_link_receiving_a_large_frame_is_not_dialed_again(cx: &mut TestAppContext) {
    const LARGE: usize = 2_700_000;
    const SLICE: usize = 50_000;
    let host = core_mock::Host::default();
    let control = Control::default();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (core, _) = host
        .controlled(control.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    open(&view, cx, core).unwrap_or_else(|e| panic!("{e}"));
    let terminal = view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let sessions = core.map(|core| core.sessions(this.terminal.live.input_epoch));
        sessions.unwrap_or_default()[0].tabs[0].panes[0].clone()
    });
    // From here on bytes arrive only as the test allows them, and the large
    // frame is in front of every answer.
    control.slow.store(true, Ordering::Release);
    host.history()
        .deliver_fixture(&terminal, &vec![b'x'; LARGE]);
    control.allowed.store(SLICE, Ordering::Release);
    until(&view, cx, "the frame did not start", |_| {
        control.allowed.load(Ordering::Acquire) == 0
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let before = leave_and_return(&view, cx).unwrap_or_else(|e| panic!("{e}"));
    // Four seconds of the application's clock, a slice every half second.
    for step in 0..8 {
        control.allowed.store(SLICE, Ordering::Release);
        until(&view, cx, "the slice did not arrive", |_| {
            control.allowed.load(Ordering::Acquire) == 0
        })
        .unwrap_or_else(|e| panic!("{step}: {e}"));
        // The window's poll takes what the mailbox has.
        let inbox = view.update(cx, |this, _| this.terminal.link.inbox.clone());
        let dirty = |set: bool| {
            let mut live = inbox.lock().unwrap_or_else(|e| panic!("inbox: {e}"));
            live.dirty |= set;
            live.dirty
        };
        dirty(true);
        for _ in 0..10 {
            cx.executor().advance_clock(TICK);
            cx.run_until_parked();
        }
        view.update(cx, |this, _| {
            assert!(!this.grace.liveness.answered(), "{step}: not yet");
            assert_eq!(
                this.terminal.link.generation, before,
                "{step}: dialed again"
            );
            assert!(!dirty(false), "{step}: the window stopped polling");
        });
    }
    control.slow.store(false, Ordering::Release);
    until(&view, cx, "the answer behind the frame", |this| {
        this.grace.liveness.answered()
    })
    .unwrap_or_else(|e| panic!("{e}"));
    pass_the_deadline(cx);
    view.update(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, before);
        assert_eq!(this.grace.liveness.waiting(), 0);
    });
}

/// The same link gone silent in the middle of the frame is dialed again.
#[gpui::test]
fn issue_2057_a_link_silent_within_a_large_frame_is_dialed_again(cx: &mut TestAppContext) {
    let control = Control::default();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    connected(&view, cx, control.clone()).unwrap_or_else(|e| panic!("{e}"));
    control.slow.store(true, Ordering::Release);
    let before = leave_and_return(&view, cx).unwrap_or_else(|e| panic!("{e}"));
    control.allowed.store(5, Ordering::Release);
    until(&view, cx, "five bytes of the answer", |_| {
        control.allowed.load(Ordering::Acquire) == 0
    })
    .unwrap_or_else(|e| panic!("{e}"));
    pass_the_deadline(cx);
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    view.update(cx, |this, _| {
        assert_ne!(this.terminal.link.generation, before);
    });
}
