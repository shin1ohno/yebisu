#![allow(clippy::unwrap_used, clippy::expect_used)]
//! An allowed call that outlasts the hand-over: what the device, the hub and
//! the record are told, and what the agent adds when the call has ended.

mod origin_support;

use origin_support::{Question, Rig, WALL, approval, restart, soon, take};
use yebisu_bell::{
    origin::OriginEvent,
    source::{SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::Answer,
    desk::{Closed, HandOver, Outcome},
    record::{EndedBy, Event, Handed, Proof},
};

const SOURCE: SourceName = SourceName::ClaudeHook;

async fn answered(rig: &mut Rig, result: HandOver) -> (Question, Answer, Outcome) {
    let mut question = rig.ask(approval("cargo test")).await;
    let answer = rig.phone.press(&question.card, "c1");
    let pressing = tokio::spawn({
        let (origin, answer) = (rig.origin.clone(), answer.clone());
        async move { origin.answer(answer).await }
    });
    take(&mut question, result).await;
    let outcome = soon(pressing).await.unwrap();
    (question, answer, outcome)
}

#[tokio::test]
async fn a_started_call_is_told_and_proved_later() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let (question, answer, outcome) = answered(&mut rig, HandOver::Started).await;
    assert_eq!(outcome, Outcome::Started);
    let number = question.card.question;
    match rig.event().await {
        OriginEvent::Closed {
            reason,
            by,
            started,
            ..
        } => {
            assert_eq!((reason, started), (Closed::Answered, true));
            assert_eq!(by, Some((rig.phone.id, answer.request)));
        }
        other => panic!("not closed: {other:?}"),
    }
    let source = SOURCE;
    let episode = question.episode;
    // Seen at once, told a second later.
    let seen_mono_ms = rig.clock.mono();
    rig.clock.advance(1_000);
    rig.send(SourceEvent::Resumed {
        source,
        episode,
        seen_mono_ms,
    })
    .await;
    rig.poke().await;
    // Hours later; everything else about the question is forgotten by then.
    rig.clock.advance(7_200_000);
    rig.poke().await;
    for result in [Proof::Applied, Proof::Lost] {
        let proved = SourceEvent::Proved {
            source,
            episode,
            result,
        };
        rig.send(proved).await;
    }
    rig.poke().await;
    let written = rig.events_on_disk();
    let request = answer.request;
    assert!(written.contains(&Event::HandedOver {
        question: number,
        request,
        result: Handed::Started,
    }));
    assert!(written.contains(&Event::Resolved {
        question: number,
        by: EndedBy::Device,
        reason: Closed::Answered,
    }));
    let last = [
        Event::Resumed {
            question: number,
            seen_ms: WALL,
        },
        // One name, the first.
        Event::Proved {
            question: number,
            request,
            result: Proof::Applied,
        },
    ];
    assert_eq!(written[written.len() - 2..], last);
    // The same press gets the same reply, whatever was proved since.
    assert_eq!(rig.answer(answer.clone()).await, Outcome::Started);
    // After a restart, too.
    let (temp, clock) = rig.crash().await;
    let mut rig = restart(temp, clock).await;
    rig.snapshot().await;
    assert_eq!(rig.answer(answer).await, Outcome::Started);
}

#[tokio::test]
async fn a_proof_is_only_for_a_started_answer() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    for result in [HandOver::Applied, HandOver::Unknown, HandOver::Lost] {
        let (question, ..) = answered(&mut rig, result).await;
        rig.closed().await;
        rig.send(SourceEvent::Proved {
            source: SOURCE,
            episode: question.episode,
            result: Proof::Applied,
        })
        .await;
    }
    // Nor does it touch a question that is open.
    let mut open = rig.ask(approval("ls")).await;
    rig.send(SourceEvent::Proved {
        source: SOURCE,
        episode: open.episode,
        result: Proof::Lost,
    })
    .await;
    rig.poke().await;
    let answer = rig.phone.press(&open.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(answer).await });
    take(&mut open, HandOver::Applied).await;
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    let written = rig.events_on_disk();
    let proofs = written
        .iter()
        .any(|event| matches!(event, Event::Proved { .. }));
    assert!(!proofs, "{written:#?}");
}

/// The source's words about the call can overtake the end of the hand-over.
#[tokio::test]
async fn an_early_proof_follows_the_result() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("cargo test")).await;
    let answer = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(answer).await });
    let hand_off = soon(&mut question.answer).await.unwrap();
    rig.send(SourceEvent::Proved {
        source: SOURCE,
        episode: question.episode,
        result: Proof::Lost,
    })
    .await;
    rig.poke().await;
    hand_off.done.send(HandOver::Started).unwrap();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Started);
    rig.closed().await;
    let written = rig.events_on_disk();
    assert!(
        matches!(
            written.last(),
            Some(Event::Proved {
                result: Proof::Lost,
                ..
            })
        ),
        "{written:#?}"
    );
}
