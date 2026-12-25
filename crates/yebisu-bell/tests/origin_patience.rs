#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A disk that stands still for longer than a person waits. What they have
//! given up must not reach the agent later, when they may have thought again.

mod origin_support;

use origin_support::{
    FakeTerminals, Question, Rig, Setup, approval, fresh_request, pane, soon, take,
};
use std::time::{Duration, Instant};
use tokio::{sync::mpsc, task::JoinHandle};
use yebisu_bell::{
    Error,
    origin::{OriginEvent, task::Limits},
    record::Append,
    source::{Observed, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::Answer,
    desk::{Closed, HandOver, Outcome},
    fleet::AgentState,
    record::{EndedBy, Event, Handed},
    trust::Level,
};

/// Long enough for a busy machine to do its part in between.
const PATIENCE: Duration = Duration::from_millis(1_200);

type Disk = mpsc::Receiver<Append>;

async fn write(disk: &mut Disk) -> Vec<Event> {
    let append = soon(disk.recv()).await.unwrap();
    append.done.send(Ok(())).unwrap();
    append.events
}

/// An origin with one open question over a disk that the test plays.
async fn start(patience: Duration) -> (Rig, Disk, Question) {
    let limits = Limits {
        patience,
        ..Limits::default()
    };
    let (mut rig, mut disk) = Setup {
        limits,
        ..Setup::default()
    }
    .start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let (question, _) = tokio::join!(rig.ask(approval("make deploy")), write(&mut disk));
    (rig, disk, question)
}

/// The disk takes a line and does not come back until the test says so.
async fn stall(rig: &Rig, disk: &mut Disk) -> Append {
    let source = SourceName::Codex;
    rig.send(SourceEvent::Gap { source }).await;
    soon(disk.recv()).await.unwrap()
}

fn press(rig: &Rig, answer: &Answer) -> JoinHandle<Outcome> {
    let (origin, answer) = (rig.origin.clone(), answer.clone());
    tokio::spawn(async move { origin.answer(answer).await })
}

fn heal(mut disk: Disk) {
    tokio::spawn(async move {
        while let Some(append) = disk.recv().await {
            let _ = append.done.send(Ok(()));
        }
    });
}

/// "An answer that cannot be decided now is refused now."
#[tokio::test]
async fn an_answer_is_refused_while_the_disk_stands_still() {
    let (mut rig, mut disk, mut question) = start(PATIENCE).await;
    let stalled = stall(&rig, &mut disk).await;
    let before = Instant::now();
    let allow = rig.phone.press(&question.card, "c1");
    let evidence = rig.origin.evidence(question.card.question);
    let (allowed, evidence) = tokio::join!(rig.answer(allow), evidence);
    assert_eq!(allowed, Outcome::HostUnreachable);
    assert!(matches!(evidence, Err(Error::HostUnreachable)));
    assert!(before.elapsed() >= PATIENCE);

    // The person hears it and denies. That is what the agent gets.
    let request = fresh_request();
    let deny = rig
        .phone
        .press_as(&question.card, "c2", Level::Locked, request);
    let denying = press(&rig, &deny);
    tokio::time::sleep(PATIENCE / 4).await;
    stalled.done.send(Ok(())).unwrap();
    heal(disk);
    let taken = take(&mut question, HandOver::Applied).await;
    assert_eq!(taken.commit.answers, deny.answers);
    assert_eq!(soon(denying).await.unwrap(), Outcome::Applied);
    assert_eq!(
        rig.closed().await.2,
        Some((rig.phone.id, request)),
        "closed by another press"
    );
}

/// The line that must come before the hand-over was itself too slow.
#[tokio::test]
async fn a_commit_that_is_late_on_the_disk_is_not_handed_over() {
    let (mut rig, mut disk, question) = start(PATIENCE).await;
    let id = question.card.question;
    let allow = rig.phone.press(&question.card, "c1");
    let allowing = press(&rig, &allow);
    let commit = soon(disk.recv()).await.unwrap();
    assert!(matches!(commit.events[..], [_, Event::Committed { .. }]));
    tokio::time::sleep(PATIENCE + PATIENCE / 4).await;
    let deny = rig
        .watch
        .press_as(&question.card, "c2", Level::Locked, fresh_request());
    let denying = press(&rig, &deny);
    tokio::time::sleep(PATIENCE / 8).await;
    commit.done.send(Ok(())).unwrap();

    let ending = write(&mut disk).await;
    let (by, reason) = (EndedBy::AgentGone, Closed::Withdrawn);
    assert!(
        matches!(
            &ending[..],
            [
                Event::HandedOver { result: Handed::Unknown, .. },
                Event::AnswerDecided { outcome: Outcome::Unknown, .. },
                last,
            ] if *last == Event::Resolved { question: id, by, reason }
        ),
        "{ending:?}"
    );
    heal(disk);
    // The agent asks at its terminal, and both devices are sent there.
    assert!(soon(question.answer).await.is_err(), "the agent got it");
    assert_eq!(soon(allowing).await.unwrap(), Outcome::Unknown);
    let withdrawn = Outcome::Closed(Closed::Withdrawn);
    assert_eq!(soon(denying).await.unwrap(), withdrawn);
    assert_eq!(rig.closed().await.1, Closed::Withdrawn);
    // The same press again gets the same result.
    assert_eq!(rig.answer(allow).await, Outcome::Unknown);
}

#[tokio::test]
async fn a_commit_for_nobody_is_not_handed_over() {
    let (mut rig, mut disk, question) = start(Duration::from_secs(20)).await;
    let allow = rig.phone.press(&question.card, "c1");
    let allowing = press(&rig, &allow);
    let commit = soon(disk.recv()).await.unwrap();
    allowing.abort();
    assert!(allowing.await.unwrap_err().is_cancelled());
    commit.done.send(Ok(())).unwrap();
    heal(disk);
    assert!(soon(question.answer).await.is_err(), "the agent got it");
    assert_eq!(rig.closed().await.1, Closed::Withdrawn);
}

/// Giving up is no decision: a device that sends the same press again wants it.
#[tokio::test]
async fn a_press_that_was_given_up_can_be_sent_again() {
    let (rig, mut disk, mut question) = start(Duration::from_secs(20)).await;
    let stalled = stall(&rig, &mut disk).await;
    let allow = rig.phone.press(&question.card, "c1");
    let first = press(&rig, &allow);
    tokio::time::sleep(Duration::from_millis(50)).await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    stalled.done.send(Ok(())).unwrap();
    heal(disk);
    rig.poke().await;
    assert!(question.answer.try_recv().is_err(), "nobody waited for it");
    let again = press(&rig, &allow);
    let taken = take(&mut question, HandOver::Applied).await;
    assert_eq!(taken.commit.request, allow.request);
    assert_eq!(soon(again).await.unwrap(), Outcome::Applied);
}

/// A process that dies tells the truth about what it had not looked at.
#[tokio::test]
async fn a_crash_refuses_what_it_had_not_begun() {
    let (rig, mut disk, question) = start(Duration::from_secs(20)).await;
    let _stalled = stall(&rig, &mut disk).await;
    let pressing = press(&rig, &rig.phone.press(&question.card, "c1"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    rig.task.abort();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::HostUnreachable);
    assert!(soon(question.answer).await.is_err());
}

/// The limit is for the beginning. A long poll may take as long as it asked for.
#[tokio::test]
async fn a_screen_that_does_not_change_is_waited_for() {
    let limits = Limits {
        patience: PATIENCE / 4,
        ..Limits::default()
    };
    let terminals = FakeTerminals {
        stuck: Some("still".to_owned()),
        ..FakeTerminals::default()
    };
    let mut rig = Setup {
        limits,
        terminals,
        ..Setup::default()
    }
    .start();
    let agent = Observed {
        key: pane("still"),
        name: "claude".to_owned(),
        place: "yebisu".to_owned(),
        state: AgentState::Idle,
        terminal: true,
    };
    let (source, agents) = (SourceName::Herdr, vec![agent]);
    rig.send(SourceEvent::Agents { source, agents }).await;
    let id = loop {
        if let OriginEvent::Agents(agents) = rig.any_event().await {
            break agents[0].id.clone();
        }
    };
    let polling = rig.origin.screen(id, Some(1), 25_000);
    assert!(tokio::time::timeout(PATIENCE, polling).await.is_err());
}
