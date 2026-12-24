#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the origin: what a person types into terminals when one key does
//! not arrive, one terminal is stuck, or nobody waits any more.

mod origin_support;

use origin_support::{FakeClock, HOST, Temp, WALL, pane, soon};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, mpsc, watch},
    task::JoinHandle,
};
use yebisu_bell::{
    Error, Result,
    origin::{
        Changes, Input, OriginEvent, OriginHandle, Screen,
        task::{Limits, OriginParts, spawn},
        terminal::{Pending, Place, Terminals},
    },
    random, record,
    source::{AgentKey, Observed, SourceEvent, SourceName},
};
use yebisu_bell_core::fleet::AgentState;

const STUCK: &str = "stuck";

/// Terminals that lose the key `lost`, once `go` lets them. The one of the pane
/// [`STUCK`] never answers.
struct Faulty {
    typed: Arc<Mutex<Vec<String>>>,
    lost: &'static str,
    panics: bool,
    go: Arc<Semaphore>,
}

impl Terminals for Faulty {
    fn screen(&self, _: AgentKey, _: Option<u64>, _: Duration) -> Pending<'_, Screen> {
        Box::pin(async { Err(Error::Unsupported("no screen")) })
    }

    fn input(&self, agent: AgentKey, input: Input) -> Pending<'_, ()> {
        Box::pin(async move {
            if agent == pane(STUCK) {
                std::future::pending::<()>().await;
            }
            let Input::Keys(keys) = input else {
                return Err(Error::Unsupported("keys only"));
            };
            let _go = self.go.acquire().await;
            if keys[0] == self.lost {
                assert!(!self.panics, "a mistake in the terminal's code");
                return Err(Error::Unsupported("the terminal did not take it"));
            }
            self.typed.lock().unwrap().extend(keys);
            Ok(())
        })
    }

    fn changes(&self, _: Place) -> Pending<'_, Changes> {
        Box::pin(async { Err(Error::Unsupported("no changes")) })
    }
}

struct Typing {
    origin: OriginHandle,
    /// The agent of the terminal that works, and of the one that is stuck.
    agent: String,
    stuck: String,
    typed: Arc<Mutex<Vec<String>>>,
    go: Arc<Semaphore>,
    _temp: Temp,
    _sources: mpsc::Sender<SourceEvent>,
    _events: mpsc::Receiver<OriginEvent>,
    _stop: watch::Sender<bool>,
}

async fn start(lost: &'static str, panics: bool) -> Typing {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let epoch = random::epoch().unwrap();
    let (record, recovered) = record::open(&temp.state(), clock.clone(), epoch).unwrap();
    let (_roster, roster) = watch::channel(Arc::new(HashMap::new()));
    let (stop, stop_now) = watch::channel(false);
    let (sources, source_events) = mpsc::channel(8);
    let (typed, go) = (Arc::default(), Arc::new(Semaphore::new(0)));
    let terminals = Faulty {
        typed: Arc::clone(&typed),
        lost,
        panics,
        go: Arc::clone(&go),
    };
    let parts = OriginParts {
        host: HOST,
        name: "h".to_owned(),
        clock,
        record,
        recovered,
        roster,
        lifetime: Duration::from_secs(60),
        stop: stop_now,
        limits: Limits::default(),
    };
    let (origin, mut events, _) = spawn(parts, source_events, Arc::new(terminals));
    let seen = |place: &str| Observed {
        key: pane(place),
        name: "claude".to_owned(),
        place: place.to_owned(),
        state: AgentState::Waiting,
        terminal: true,
    };
    let (source, agents) = (SourceName::Herdr, vec![seen("fine"), seen(STUCK)]);
    let listed = SourceEvent::Agents { source, agents };
    sources.send(listed).await.unwrap();
    let agents = loop {
        if let Some(OriginEvent::Agents(agents)) = soon(events.recv()).await {
            break agents;
        }
    };
    let id = |place: &str| {
        let agent = agents.iter().find(|agent| agent.place == place);
        agent.unwrap().id.clone()
    };
    Typing {
        origin,
        agent: id("fine"),
        stuck: id(STUCK),
        typed,
        go,
        _temp: temp,
        _sources: sources,
        _events: events,
        _stop: stop,
    }
}

impl Typing {
    /// Presses one key and does not wait for it.
    async fn press(&self, key: &str) -> JoinHandle<Result<()>> {
        self.press_in(&self.agent, key).await
    }

    async fn press_in(&self, agent: &str, key: &str) -> JoinHandle<Result<()>> {
        let (origin, agent) = (self.origin.clone(), agent.to_owned());
        let keys = Input::Keys(vec![key.to_owned()]);
        let pressing = tokio::spawn(async move { origin.input(agent, keys).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        pressing
    }
}

/// A dialog has "Yes" selected. The person presses down, down, enter to choose
/// "No". When a `down` is lost, the `enter` that was already on its way must not
/// confirm something the person did not choose.
#[tokio::test]
#[ignore = "finding: after a key that did not arrive, the keys behind it are still typed"]
async fn nothing_is_typed_behind_a_lost_key() {
    let typing = start("down", false).await;
    let lost = typing.press("down").await;
    let enter = typing.press("enter").await;
    typing.go.add_permits(1);
    assert!(soon(lost).await.unwrap().is_err());
    let enter = soon(enter).await.unwrap();
    let typed = typing.typed.lock().unwrap().clone();
    assert!(
        enter.is_err() && typed.is_empty(),
        "typed without the key before it: {typed:?}"
    );
    // What the person presses after hearing of it is typed again.
    let again = typing.press("up").await;
    soon(again).await.unwrap().unwrap();
}

/// Screens and changes run in tasks of their own, so a mistake there costs one
/// request. All typing shares one task, and nobody starts it again.
#[tokio::test]
#[ignore = "finding: one panic while typing ends all typing until the program restarts"]
async fn a_mistake_while_typing_costs_one_key() {
    let typing = start("f13", true).await;
    typing.go.add_permits(1);
    let broken = typing.press("f13").await;
    assert!(soon(broken).await.unwrap().is_err());
    let next = typing.press("a").await;
    let result = soon(next).await.unwrap();
    assert!(result.is_ok(), "{}", result.unwrap_err());
}

/// One worker types for every agent of the host, one key after another. A
/// terminal that hangs holds it for ten seconds per key.
#[tokio::test]
#[ignore = "finding: one stuck terminal holds up typing into every other terminal"]
async fn a_stuck_terminal_does_not_hold_up_another() {
    let typing = start("none", false).await;
    typing.go.add_permits(1);
    let _stuck = typing.press_in(&typing.stuck, "a").await;
    let other = typing.press("b").await;
    let typed = tokio::time::timeout(Duration::from_secs(5), other).await;
    assert!(typed.is_ok(), "nothing was typed for five seconds");
}

/// Worth keeping: a key whose app has gone away while it waited is dropped.
#[tokio::test]
async fn a_key_that_nobody_waits_for_is_not_typed() {
    let typing = start("none", false).await;
    let first = typing.press("a").await;
    let given_up = typing.press("b").await;
    given_up.abort();
    assert!(given_up.await.unwrap_err().is_cancelled());
    typing.go.add_permits(1);
    soon(first).await.unwrap().unwrap();
    let last = typing.press("c").await;
    soon(last).await.unwrap().unwrap();
    assert_eq!(*typing.typed.lock().unwrap(), ["a", "c"]);
}
