//! SH1-420 option A1: while a frame is pending on a live connection the
//! terminal keeps the native text input, so the software keyboard does not
//! close and reopen, and nothing typed meanwhile reaches any terminal, now or
//! later (F11, P8). The gap is the P12 `boot` fixture's (a snapshot whose boot
//! no surface has, native_menus_qa.rs `p12_tick`), applied to the reader's
//! mailbox as well, where a production pending frame is first (live.rs).
//! GPUI turns the answer a frame's handler gives into FocusLost or
//! FocusGained (gpui window.rs), and herdr-uikit moves the text view with it.
//! The test window's record of those is private to gpui, so these read the
//! answer the frame got (`text_gate`) and the handler itself. Only APIs that
//! existed before the hold are used, so the red tests run at the old head.
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
    text_gate::{Gate, Reason},
};
use gpui::{Entity, EntityInputHandler, TestAppContext, VisualTestContext};
use sheprd_client::{
    ClientEvent, VersionMismatch,
    protocol::{ClientMessage, ClientPaneInputEvent},
};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[path = "input_hold_tests/w0i1_long_typing.rs"]
mod w0i1_long_typing;

const OTHER_BOOT: &str = "sh1-420-other-boot";

/// The private Herdr 1 peer's receipts and the app's observation records.
struct Probe {
    wire: mpsc::Receiver<ClientMessage>,
    records: mpsc::Receiver<serde_json::Value>,
}

fn herdr1(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Probe) {
    let (view, cx, wire) = connected(cx, false);
    let Wire::Legacy(wire) = wire else {
        panic!("not a Herdr 1 peer")
    };
    let (sender, records) = mpsc::sync_channel(4096);
    view.update(cx, |this, _| {
        this.observation = crate::observation::Observation::injected(sender);
    });
    (view, cx, Probe { wire, records })
}

/// Gives the snapshot `boot`, on the shown state and on the reader's
/// mailbox, and returns the boot it had.
fn set_boot(this: &mut Smoke, boot: &str) -> String {
    let mut old = String::new();
    if let Some(snapshot) = this.terminal.live.snapshot.as_mut() {
        old = std::mem::replace(&mut Arc::make_mut(snapshot).boot_id, boot.into());
    }
    // The reader may hold it for a moment.
    let Ok(mut inbox) = this.terminal.link.inbox.lock() else {
        panic!("inbox poisoned")
    };
    if let Some(snapshot) = inbox.snapshot.as_mut() {
        Arc::make_mut(snapshot).boot_id = boot.into();
    }
    drop(inbox);
    this.refresh_terminal_input();
    old
}

/// Draws one frame and returns the answer the terminal's handler gave in it
/// (`None`: the frame did not ask).
fn drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Gate> {
    view.update(cx, |this, cx| {
        let _ = this.text_gate.take();
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |this, _| this.text_gate.take())
}

/// Opens the gap and draws its first frame; returns the boot to restore.
fn gap(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    let boot = view.update(cx, |this, _| set_boot(this, OTHER_BOOT));
    let _ = drawn(view, cx);
    assert!(
        view.read_with(cx, |this, _| this.terminal.input.destination.is_none()),
        "fixture: the gap has no input destination"
    );
    boot
}

fn restore(view: &Entity<Smoke>, cx: &mut VisualTestContext, boot: &str) {
    view.update(cx, |this, _| {
        set_boot(this, boot);
    });
    assert_eq!(drawn(view, cx), Some(Gate::Accepts), "the frame is back");
}

fn takes_text(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update_in(cx, |this, window, cx| this.accepts_text_input(window, cx))
}

/// Types `text` as UIKit commits it, after the destination is ready.
fn commit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |this, window, cx| {
        this.terminal.size = None;
        this.refresh_terminal_input();
        this.replace_text_in_range(None, text, window, cx);
    });
}

/// Terminal input the peer received until `marker` arrived: text commits as
/// text, any other event by its debug form. The link is one ordered stream,
/// so anything typed before the marker has arrived by then.
fn sent_until(
    wire: &mpsc::Receiver<ClientMessage>,
    cx: &mut VisualTestContext,
    marker: &str,
) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut sent = Vec::new();
    while !sent.iter().any(|text| text == marker) {
        assert!(
            Instant::now() < deadline,
            "{marker:?} never reached the peer: {sent:?}"
        );
        cx.run_until_parked();
        for message in wire.try_iter() {
            if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                sent.extend(events.into_iter().map(|event| match event {
                    ClientPaneInputEvent::TextCommit(text) => text,
                    other => format!("{other:?}"),
                }));
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    sent
}

fn dropped(probe: &Probe) -> Vec<String> {
    probe
        .records
        .try_iter()
        .filter(|record| record["kind"] == "input-dropped")
        .map(|record| record["reason"].as_str().unwrap_or("?").to_owned())
        .collect()
}

#[gpui::test]
fn a_boot_mismatch_keeps_native_text_input_on_a_live_connection(cx: &mut TestAppContext) {
    let (view, cx, probe) = herdr1(cx);
    assert_eq!(
        drawn(&view, cx),
        Some(Gate::Accepts),
        "positive control: a connected terminal takes text"
    );
    assert!(takes_text(&view, cx));
    let boot = gap(&view, cx);
    let mut answers = Vec::new();
    for _ in 0..3 {
        answers.push(drawn(&view, cx));
        assert!(
            view.read_with(cx, |this, _| this.terminal.input.destination.is_none()),
            "the gap kept a destination"
        );
        assert!(
            takes_text(&view, cx),
            "a pending frame dropped the native text input"
        );
    }
    assert!(
        answers
            .iter()
            .all(|answer| answer.is_some_and(|gate| !matches!(gate, Gate::Off(_)))),
        "a frame in the gap released the text view: {answers:?}"
    );
    assert!(
        dropped(&probe).iter().any(|reason| reason == "incoherent"),
        "the gap's reason was not recorded"
    );
    restore(&view, cx, &boot);
    view.read_with(cx, |this, _| {
        assert!(this.terminal.input.destination.is_some());
        assert!(!this.terminal.input.requires_gesture(), "the hold fenced");
    });
    assert!(takes_text(&view, cx));
}

#[gpui::test]
fn typing_during_the_hold_never_reaches_any_terminal(cx: &mut TestAppContext) {
    let (view, cx, probe) = herdr1(cx);
    let boot = gap(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.replace_text_in_range(None, "gap-text", window, cx);
    });
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(
        !dropped(&probe).is_empty(),
        "text typed in the gap was not recorded as dropped"
    );
    restore(&view, cx, &boot);
    commit(&view, cx, "after");
    assert_eq!(
        sent_until(&probe.wire, cx, "after"),
        ["after"],
        "text typed during the hold reached a terminal"
    );
}

#[gpui::test]
fn a_composition_cut_by_the_gap_fences_and_releases_as_before(cx: &mut TestAppContext) {
    let (view, cx, probe) = herdr1(cx);
    view.update_in(cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "かな", None, window, cx);
        assert_eq!(
            this.terminal.input.composition.text, "かな",
            "fixture: a live composition"
        );
    });
    let boot = view.update(cx, |this, _| set_boot(this, OTHER_BOOT));
    assert!(
        view.read_with(cx, |this, _| this.terminal.input.requires_gesture()),
        "the gap did not fence the composition"
    );
    assert_eq!(
        drawn(&view, cx),
        Some(Gate::Off(Reason::Destination)),
        "a fenced gap kept the native text input"
    );
    assert!(!takes_text(&view, cx));
    restore(&view, cx, &boot);
    commit(&view, cx, "かな");
    view.read_with(cx, |this, _| {
        assert!(
            this.terminal.input.requires_gesture(),
            "the fence ended with the gap"
        );
        let status = this.terminal_status();
        assert!(status.starts_with("Text input paused"), "{status}");
    });
    // A tap on the terminal (P8) starts new input; the old text stays out.
    view.update(cx, |this, _| this.terminal.input.fresh_gesture());
    commit(&view, cx, "after");
    assert_eq!(sent_until(&probe.wire, cx, "after"), ["after"]);
}

#[gpui::test]
fn an_ime_mark_during_the_hold_fences_and_releases_native_input(cx: &mut TestAppContext) {
    let (view, cx, probe) = herdr1(cx);
    let boot = gap(&view, cx);
    assert!(
        takes_text(&view, cx),
        "the hold did not keep the native text input"
    );
    view.update_in(cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "に", None, window, cx);
        assert!(
            this.terminal.input.requires_gesture(),
            "a mark without a destination did not fence"
        );
        assert!(this.terminal.input.composition.text.is_empty());
    });
    assert_eq!(
        drawn(&view, cx),
        Some(Gate::Off(Reason::Destination)),
        "the next frame kept the text view over a fence"
    );
    assert!(!takes_text(&view, cx));
    restore(&view, cx, &boot);
    commit(&view, cx, "に");
    view.update(cx, |this, _| this.terminal.input.fresh_gesture());
    commit(&view, cx, "after");
    assert_eq!(sent_until(&probe.wire, cx, "after"), ["after"]);
}

#[gpui::test]
fn the_hold_never_outlives_the_connection(cx: &mut TestAppContext) {
    for end in ["disconnected", "version-mismatch", "suspended", "tap-hold"] {
        let (view, cx, _probe) = herdr1(cx);
        let _boot = gap(&view, cx);
        assert!(
            takes_text(&view, cx),
            "{end}: the hold did not keep the native text input"
        );
        view.update(cx, |this, _| match end {
            "disconnected" => {
                let lost = || ClientEvent::Disconnected {
                    reason: "SH1-420 host test".into(),
                    ssh: None,
                };
                this.terminal.live.apply(lost());
                let Ok(mut inbox) = this.terminal.link.inbox.try_lock() else {
                    panic!("inbox busy")
                };
                inbox.apply(lost());
            }
            // The mismatch cell is shared with the mailbox (live.rs).
            "version-mismatch" => this.terminal.live.apply(ClientEvent::VersionMismatch(
                VersionMismatch::DaemonOutdated {
                    server_version: None,
                },
            )),
            "suspended" => this.terminal.reconnect.suspended = true,
            _ => this.terminal.input.hold_until_tap("SH1-420 host test"),
        });
        let answer = drawn(&view, cx);
        assert!(
            matches!(answer, None | Some(Gate::Off(_))),
            "{end}: the next frame kept the text view: {answer:?}"
        );
        assert!(!takes_text(&view, cx), "{end}: the hold outlived it");
    }
}

/// The Live the Herdr 2 worker publishes once no tab is open
/// (core/worker.rs): connected, with no snapshot. Nothing is expected back,
/// so the native text input goes as before. Set as the poll applies an
/// update, in one turn, so the running worker cannot publish in between.
#[gpui::test]
fn herdr2_with_no_tabs_releases_native_input(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    view.update_in(cx, |this, window, cx| {
        assert!(
            this.accepts_text_input(window, cx),
            "positive control: a Herdr 2 tab takes text"
        );
        let mut live = crate::live::Live::default();
        live.connected = true;
        live.status = "Herdr 2 · No tabs".into();
        live.input_epoch = this.terminal.live.input_epoch;
        this.terminal
            .input
            .sync(&live, this.terminal.link.generation, None);
        this.terminal.live = live;
        assert!(this.terminal.input.destination.is_none());
        assert!(
            !this.accepts_text_input(window, cx),
            "an empty Herdr 2 session kept the native text input"
        );
    });
}

/// F11.1: a retirement ticket begun under one owner is refused once the
/// destination changed, and stays refused when the old one comes back.
#[gpui::test]
fn a_retirement_ticket_from_before_the_gap_is_still_refused(cx: &mut TestAppContext) {
    let (view, cx, _probe) = herdr1(cx);
    view.update(cx, |this, _| {
        this.terminal.input.fence();
        let Some(ticket) = this.begin_text_retirement(420) else {
            panic!("no retirement ticket for the current owner")
        };
        assert!(this.prepare_text_retirement(&ticket));
        let boot = set_boot(this, OTHER_BOOT);
        assert!(
            !this.acknowledge_text_retirement(&ticket),
            "a ticket from before the gap was acknowledged in it"
        );
        set_boot(this, &boot);
        assert!(
            !this.acknowledge_text_retirement(&ticket),
            "the restored owner accepted the old ticket"
        );
        assert!(
            this.terminal.input.requires_gesture(),
            "the fence ended without a matching retirement"
        );
    });
}
