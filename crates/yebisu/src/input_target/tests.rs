//! A terminal's name, and what a Herdr 1 connection does with input for it.
use super::*;
use crate::{link::Link, live::Live, mock_peer};
use sheprd_client::{ClientEvent, protocol::*};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

pub(super) fn snapshot() -> ClientShellSnapshot {
    let mut snapshot: ClientShellSnapshot =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let mut other = snapshot.panes[0].clone();
    other.pane_id = "w1:p2".into();
    other.focused = false;
    snapshot.panes.push(other);
    snapshot
}
pub(super) fn with_popup(mut surface: PaneSurfaceFrame, popup: Option<&str>) -> PaneSurfaceFrame {
    surface.popup = popup.map(|id| {
        Box::new(ClientShellPopupSurface {
            terminal_id: id.into(),
            title: "test".into(),
            width: None,
            height: None,
            frame: surface.frame.clone(),
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            pixel_width: 0,
            pixel_height: 0,
        })
    });
    surface
}
/// A connected Herdr 1 state: panes w1:p1 (focused) and w1:p2 at revision 7.
pub(super) fn live() -> Live {
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(snapshot())));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    live
}
pub(super) fn pane(generation: u64, id: &str) -> Target {
    Target {
        generation,
        boot: "boot-v1".into(),
        target: InputTarget::Pane(id.into()),
    }
}
pub(super) fn popup(generation: u64, id: &str) -> Target {
    Target {
        target: InputTarget::Popup(id.into()),
        ..pane(generation, "")
    }
}
fn text(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.into())
}

/// A link to the mock peer, and the state its reader keeps.
fn link() -> (Link, u64, Receiver<ClientMessage>) {
    let (client, received) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let mut link = Link::default();
    let generation = link.reset();
    link.install(generation, Ok(client));
    shown(&link);
    (link, generation, received)
}
fn shown(link: &Link) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while link
        .inbox
        .lock()
        .unwrap_or_else(|e| panic!("lock: {e}"))
        .surface
        .is_none()
    {
        assert!(Instant::now() < deadline, "the peer sent no surface");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn apply(link: &Link, event: ClientEvent) {
    link.inbox
        .lock()
        .unwrap_or_else(|e| panic!("lock: {e}"))
        .apply(event);
}
/// The peer's input receipts, in order, until `count` events arrived.
fn receipts(received: &Receiver<ClientMessage>, count: usize) -> Vec<(String, String)> {
    let mut all = Vec::new();
    while all.len() < count {
        match received.recv_timeout(Duration::from_secs(5)) {
            Ok(ClientMessage::ClientShellPaneInput { pane_id, events }) => {
                all.extend(events.into_iter().map(|event| match event {
                    ClientPaneInputEvent::TextCommit(text) => (pane_id.clone(), text),
                    other => panic!("unexpected {other:?}"),
                }));
            }
            Ok(ClientMessage::ClientShellPopupInput {
                terminal_id,
                events,
            }) => all.extend(events.into_iter().map(|event| match event {
                ClientPaneInputEvent::TextCommit(text) => (terminal_id.clone(), text),
                other => panic!("unexpected {other:?}"),
            })),
            Ok(_) => {}
            Err(error) => panic!("{count} receipts, got {all:?}: {error}"),
        }
    }
    all
}
fn silent(received: &Receiver<ClientMessage>) {
    let deadline = Instant::now() + Duration::from_millis(150);
    while let Ok(message) =
        received.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        assert!(
            !matches!(
                message,
                ClientMessage::ClientShellPaneInput { .. }
                    | ClientMessage::ClientShellPopupInput { .. }
            ),
            "input reached the wire: {message:?}"
        );
    }
}

/// O6: what changes beside a terminal does not make it another place.
#[test]
fn a_terminal_keeps_its_name_while_the_epoch_moves() {
    let mut live = live();
    let name = |live: &Live| {
        crate::terminal_input::destination(live, 3)
            .map(Target::from)
            .unwrap_or_else(|| panic!("no destination"))
    };
    let (before, epoch) = (name(&live), live.input_epoch);
    // A sibling pane closes: another projection, so a gap and a new surface.
    let mut next = snapshot();
    next.revision = 8;
    next.panes.pop();
    live.apply(ClientEvent::Snapshot(Arc::new(next)));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(8))));
    assert!(live.input_epoch > epoch, "the epoch did move");
    assert_eq!(name(&live), before);

    for other in [
        Target {
            generation: 4,
            ..before.clone()
        },
        Target {
            boot: "boot-v2".into(),
            ..before.clone()
        },
        pane(3, "w1:p2"),
        popup(3, "w1:p1"),
    ] {
        assert_ne!(other, before);
    }
}

#[test]
fn input_reaches_a_pane_that_lost_the_focus_and_no_other_one() {
    let (mut link, generation, received) = link();
    let first = pane(generation, "w1:p1");
    // The focus moves to w1:p2; w1:p1 is still there.
    let mut next = snapshot();
    next.revision = 8;
    next.focused_pane_id = Some("w1:p2".into());
    apply(&link, ClientEvent::Snapshot(Arc::new(next.clone())));
    // Between the snapshot and its surface, and after it.
    link.send_to(&first, text("gap"))
        .unwrap_or_else(|e| panic!("gap: {e}"));
    apply(&link, ClientEvent::Surface(Arc::new(mock_peer::surface(8))));
    link.send_to(&first, text("old"))
        .unwrap_or_else(|e| panic!("old: {e}"));
    link.send_to(&pane(generation, "w1:p2"), text("new"))
        .unwrap_or_else(|e| panic!("new: {e}"));
    assert_eq!(
        receipts(&received, 3),
        [("w1:p1", "gap"), ("w1:p1", "old"), ("w1:p2", "new")]
            .map(|(pane, text)| (pane.to_owned(), text.to_owned()))
    );

    // The pane closes.
    next.revision = 9;
    next.panes.retain(|pane| pane.pane_id != "w1:p1");
    apply(&link, ClientEvent::Snapshot(Arc::new(next)));
    assert!(matches!(
        link.send_to(&first, text("late")),
        Err(crate::Error::InputGone)
    ));
    silent(&received);
}

/// The promise: input for one connection, boot, pane or popup never reaches
/// another, with the mailbox free or held by the reader.
#[test]
fn input_for_another_connection_boot_pane_or_popup_is_refused() {
    let (mut link, generation, received) = link();
    let right = pane(generation, "w1:p1");
    let wrong = [
        pane(generation + 1, "w1:p1"),
        pane(generation.wrapping_sub(1), "w1:p1"),
        Target {
            boot: "boot-v2".into(),
            ..right.clone()
        },
        pane(generation, "w9:p9"),
        popup(generation, "w1:p1"),
        popup(generation, "popup-1"),
    ];
    let inbox = link.inbox.clone();
    for held in [false, true] {
        let guard = held.then(|| inbox.lock().unwrap_or_else(|e| panic!("lock: {e}")));
        for target in &wrong {
            assert!(
                matches!(
                    link.send_to(target, text("leak")),
                    Err(crate::Error::InputGone)
                ),
                "held={held} {target:?}"
            );
        }
        link.send_to(&right, text("mine"))
            .unwrap_or_else(|e| panic!("held={held}: {e}"));
        drop(guard);
    }
    assert_eq!(
        receipts(&received, 2),
        vec![("w1:p1".to_owned(), "mine".to_owned()); 2]
    );
    silent(&received);
}

#[test]
fn a_popup_is_reached_until_a_surface_comes_without_it() {
    let (mut link, generation, received) = link();
    let target = popup(generation, "popup-1");
    let mut serial = 100;
    let mut show = |link: &Link, revision, popup| {
        serial += 1;
        let mut surface = with_popup(mock_peer::surface(revision), popup);
        surface.surface_revision = serial;
        apply(link, ClientEvent::Surface(Arc::new(surface)));
    };
    show(&link, 7, Some("popup-1"));
    link.send_to(&target, text("open"))
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut next = snapshot();
    next.revision = 8;
    next.focused_pane_id = Some("w1:p2".into());
    apply(&link, ClientEvent::Snapshot(Arc::new(next)));
    link.send_to(&target, text("gap"))
        .unwrap_or_else(|e| panic!("gap: {e}"));
    assert_eq!(
        receipts(&received, 2),
        [("popup-1", "open"), ("popup-1", "gap")].map(|(id, text)| (id.into(), text.into()))
    );
    show(&link, 8, None);
    assert!(matches!(
        link.send_to(&target, text("late")),
        Err(crate::Error::InputGone)
    ));
    silent(&received);
}

/// A switch that is answered lets go of everything typed for it at once,
/// more than the connection's queue holds.
#[test]
fn a_burst_longer_than_the_queue_arrives_whole_and_in_order() {
    let (mut link, generation, received) = link();
    let (first, second) = (pane(generation, "w1:p1"), pane(generation, "w1:p2"));
    let mut next = snapshot();
    next.revision = 8;
    apply(&link, ClientEvent::Snapshot(Arc::new(next)));
    let expected: Vec<_> = (0..1000)
        .map(|n| {
            let target = if n % 100 < 70 { &first } else { &second };
            link.send_to(target, text(&n.to_string()))
                .unwrap_or_else(|e| panic!("{n}: {e}"));
            let InputTarget::Pane(id) = &target.target else {
                panic!("a pane");
            };
            (id.clone(), n.to_string())
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while all.len() < expected.len() {
        assert!(Instant::now() < deadline, "{} arrived", all.len());
        link.pump();
        while let Ok(message) = received.try_recv() {
            if let ClientMessage::ClientShellPaneInput { pane_id, events } = message {
                all.extend(events.into_iter().map(|event| match event {
                    ClientPaneInputEvent::TextCommit(text) => (pane_id.clone(), text),
                    other => panic!("unexpected {other:?}"),
                }));
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(all, expected);
    assert!(link.refused.take().is_empty());
}

#[test]
fn what_waits_is_refused_aloud_when_the_connection_ends() {
    // The peer stops reading until its gate opens, as a stalled link does.
    let (client, _received, _gate) =
        mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut link = Link::default();
    let generation = link.reset();
    link.install(generation, Ok(client));
    shown(&link);
    let target = pane(generation, "w1:p1");
    link.handle
        .as_ref()
        .unwrap_or_else(|| panic!("handle"))
        .focus_pane("boot-v1", "w1:p1")
        .unwrap_or_else(|e| panic!("request: {e}"));
    let line = "x".repeat(4096);
    let refused = (0..QUEUE * 2).find_map(|_| link.send_to(&target, text(&line)).err());
    assert!(
        matches!(refused, Some(crate::Error::InputQueue)),
        "{refused:?}"
    );
    link.pause();
    let refused = link.refused.take();
    assert!(
        matches!(refused.as_slice(), [(yebisu_input::Why::TerminalGone, count)] if *count as usize == QUEUE),
        "{refused:?}"
    );
    assert!(matches!(
        link.send_to(&target, text("late")),
        Err(crate::Error::InputGone)
    ));
}
