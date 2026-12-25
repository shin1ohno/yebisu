//! What the input core is told, case by case.
use super::super::{
    Until,
    tests::{live, pane, popup, snapshot, with_popup},
};
use super::*;
use crate::mock_peer;
use sheprd_client::{ClientEvent, protocol::ClientSurfaceSize};
use std::{sync::Arc, time::Instant};

const G: u64 = 5;

fn size(cols: u16, rows: u16) -> Option<ConnectOptions> {
    Some(ConnectOptions {
        surface_size: ClientSurfaceSize { cols, rows },
        ..ConnectOptions::default()
    })
}

struct Case {
    live: Live,
    shown: bool,
    size: Option<ConnectOptions>,
    switch: Switch,
}
impl Case {
    fn of(live: Live) -> Self {
        Self {
            live,
            shown: true,
            size: size(80, 24),
            switch: Switch::default(),
        }
    }
    fn told(&self) -> Shown {
        dest(
            &Drawn {
                live: &self.live,
                generation: G,
                shown: self.shown,
                size: self.size,
                switch: &self.switch,
            },
            [],
        )
    }
    fn dest(&self) -> Dest<Target> {
        self.told().dest
    }
}

fn event(mut live: Live, event: ClientEvent) -> Live {
    live.apply(event);
    live
}
fn gap(live: Live) -> Live {
    let mut next = snapshot();
    next.revision = 8;
    next.focused_pane_id = Some("w1:p2".into());
    event(live, ClientEvent::Snapshot(Arc::new(next)))
}
fn popped() -> Live {
    let mut live = live();
    live.surface = Some(Arc::new(with_popup(mock_peer::surface(7), Some("popup-1"))));
    live
}
fn without_pane() -> Live {
    let mut live = live();
    let mut snapshot = snapshot();
    snapshot.focused_pane_id = None;
    live.snapshot = Some(Arc::new(snapshot));
    live
}
/// A Herdr 2 state whose focused pane has not painted.
fn unpainted() -> Live {
    let mut live = live();
    live.connected = false;
    live.core.published = true;
    live.core.first_frame = true;
    live
}

#[test]
fn the_place_follows_from_what_is_drawn() {
    let first = || pane(G, "w1:p1");
    let ended = |live| {
        event(
            live,
            ClientEvent::Disconnected {
                reason: "test".into(),
                ssh: None,
            },
        )
    };
    let table: Vec<(&str, Case, Dest<Target>)> = vec![
        ("a frame", Case::of(live()), Dest::Live(first())),
        (
            "no size asked yet",
            Case {
                size: None,
                ..Case::of(live())
            },
            Dest::Live(first()),
        ),
        (
            "the size is on the way",
            Case {
                size: size(100, 24),
                ..Case::of(live())
            },
            Dest::Pending(first()),
        ),
        (
            "a popup",
            Case::of(popped()),
            Dest::Live(popup(G, "popup-1")),
        ),
        (
            "the focus moved, its frame is on the way",
            Case::of(gap(live())),
            Dest::Pending(pane(G, "w1:p2")),
        ),
        (
            "a gap under a popup keeps the popup",
            Case::of(gap(popped())),
            Dest::Pending(popup(G, "popup-1")),
        ),
        (
            "a pane that has not painted",
            Case::of(unpainted()),
            Dest::Pending(first()),
        ),
        ("never connected", Case::of(Live::default()), Dest::Gone),
        ("the link ended", Case::of(ended(live())), Dest::Gone),
        (
            "the link ended in a gap",
            Case::of(ended(gap(popped()))),
            Dest::Gone,
        ),
        ("no pane", Case::of(without_pane()), Dest::Gone),
        (
            "too small, or put away",
            Case {
                shown: false,
                ..Case::of(live())
            },
            Dest::Gone,
        ),
    ];
    for (name, case, expected) in table {
        assert_eq!(case.dest(), expected, "{name}");
        // Whatever is drawn, a switch the person asked for comes first, and
        // a screen that is not shown has no cursor.
        let mut switch = Switch::default();
        let id = switch.ask(Until::Projection, Instant::now());
        let shown = case.shown;
        let waiting = Case { switch, ..case };
        assert_eq!(
            waiting.dest(),
            if shown {
                Dest::Expected(id)
            } else {
                Dest::Gone
            },
            "{name}, a switch asked for"
        );
        // Its answer is still to come, whatever covers the screen.
        let waits = if shown { vec![] } else { vec![id] };
        assert_eq!(waiting.told().waits, waits, "{name}, its answer");
    }
}

#[test]
fn an_answered_switch_is_named_and_a_failed_one_is_not() {
    let mut case = Case::of(live());
    let hidden = live();
    let mut elsewhere = Switch::default();
    let shown = |case: &Case, elsewhere: &Switch| {
        let all = dest(
            &Drawn {
                live: &case.live,
                generation: G,
                shown: true,
                size: None,
                switch: &case.switch,
            },
            [(&hidden, 9, elsewhere)],
        );
        (all.dest, all.answers, all.waits)
    };
    let here = Dest::Live(pane(G, "w1:p1"));
    let now = Instant::now();
    // The host left owes an answer too.
    let left = elsewhere.ask(Until::Projection, now);
    let first = case.switch.ask(Until::Projection, now);
    assert_eq!(
        shown(&case, &elsewhere),
        (Dest::Expected(first), vec![], vec![left])
    );
    case.switch.end_projection(Some(pane(G, "w1:p1")));
    assert_eq!(
        shown(&case, &elsewhere),
        (here.clone(), vec![(first, pane(G, "w1:p1"))], vec![left])
    );
    case.switch.forget_answers();
    elsewhere.end_projection(None);
    assert_eq!(shown(&case, &elsewhere), (here, vec![], vec![]));
}

#[test]
fn every_terminal_of_every_connected_view_is_in_reach() {
    let shown = popped();
    let mut hidden = live();
    hidden.core.attached = Some(Arc::new(vec!["t1".into(), "t2".into()]));
    let ended = Live::default();
    let reach = dest(
        &Drawn {
            live: &shown,
            generation: G,
            shown: true,
            size: None,
            switch: &Switch::default(),
        },
        [
            (&hidden, 9, &Switch::default()),
            (&ended, 10, &Switch::default()),
        ],
    )
    .reach;
    assert_eq!(
        reach,
        [
            popup(G, "popup-1"),
            pane(G, "w1:p1"),
            pane(G, "w1:p2"),
            pane(9, "t1"),
            pane(9, "t2"),
        ]
    );
}
