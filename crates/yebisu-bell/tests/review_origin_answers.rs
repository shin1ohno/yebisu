#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the origin: answers that meet a stalled disk or the end of the
//! program, and questions that nobody was told about.

mod origin_support;

use origin_support::{HOUR, Question, Rig, Setup, approval, asked, events, soon, take};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    Error,
    origin::OriginEvent,
    record::Append,
    source::{Channel, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::Answer,
    card::{Effect, Kind, Reply},
    desk::{Closed, HandOver, Outcome},
    record::{EndedBy, Event},
    trust::Level,
};

/// Lets one append succeed and returns its lines.
async fn write(disk: &mut mpsc::Receiver<Append>) -> Vec<Event> {
    let append = soon(disk.recv()).await.unwrap();
    append.done.send(Ok(())).unwrap();
    append.events
}

/// Asks one question with the lifetime `ms` over a disk that the test plays.
async fn ask(rig: &mut Rig, disk: &mut mpsc::Receiver<Append>, ms: u64) -> Question {
    let episode = rig.episode();
    let (channel, answer) = oneshot::channel();
    let mut event = asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("make deploy"),
        Channel::Once(channel),
    );
    if let SourceEvent::Asked { lifetime_ms, .. } = &mut event {
        *lifetime_ms = ms;
    }
    rig.send(event).await;
    write(disk).await;
    match rig.event().await {
        OriginEvent::Asked { card, .. } => Question {
            card: *card,
            episode,
            answer,
        },
        other => panic!("not asked: {other:?}"),
    }
}

/// Answers from a task of its own, so that the request can be given up.
fn press(rig: &Rig, answer: Answer) -> tokio::task::JoinHandle<Outcome> {
    let origin = rig.origin.clone();
    tokio::spawn(async move { origin.answer(answer).await })
}

/// Writes everything, as a disk does that works again.
fn heal(mut disk: mpsc::Receiver<Append>) {
    tokio::spawn(async move {
        while let Some(append) = disk.recv().await {
            let _ = append.done.send(Ok(()));
        }
    });
}

/// The score counts `wait` lines. A question that got none, because the disk
/// was full, never reached a device; the record must at least say that
/// something was missed, or the week's result is better than the truth.
#[tokio::test]
async fn a_question_that_could_not_be_recorded_is_admitted_later() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let episode = rig.episode();
    let (channel, answer) = oneshot::channel();
    rig.send(asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("ls"),
        Channel::Once(channel),
    ))
    .await;
    let refused = soon(disk.recv()).await.unwrap();
    assert!(matches!(refused.events.as_slice(), [Event::Wait { .. }]));
    refused.done.send(Err(Error::Stopped("the disk"))).unwrap();
    // The disk works again. Everything the origin still writes until its end:
    let writing = tokio::spawn(async move {
        let mut written = Vec::new();
        while let Some(append) = disk.recv().await {
            written.extend(append.events);
            let _ = append.done.send(Ok(()));
        }
        written
    });
    assert!(soon(answer).await.is_err());
    rig.stop.send(true).unwrap();
    let written = soon(writing).await.unwrap();
    assert!(
        written
            .iter()
            .any(|event| matches!(event, Event::Gap { .. })),
        "the record does not know that a question was missed: {written:?}"
    );
}

/// "Nothing is queued: an answer that cannot be decided now is refused now."
/// The phone gave up on `allow` while the disk stood still, and the person then
/// denied. The abandoned `allow` must not win minutes later.
#[tokio::test]
async fn an_abandoned_answer_is_not_applied_later() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let mut question = ask(&mut rig, &mut disk, HOUR).await;
    // Any line will do; the disk takes it and does not come back.
    let source = SourceName::Codex;
    rig.send(SourceEvent::Gap { source }).await;
    let stalled = soon(disk.recv()).await.unwrap();

    let allow = rig.phone.press(&question.card, "c1");
    let given_up = press(&rig, allow.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    given_up.abort();
    assert!(given_up.await.unwrap_err().is_cancelled());
    let deny = rig.phone.press_as(
        &question.card,
        "c2",
        Level::Locked,
        origin_support::fresh_request(),
    );
    let waiting = press(&rig, deny.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;

    stalled.done.send(Ok(())).unwrap();
    heal(disk);
    let hand_off = soon(&mut question.answer).await.unwrap();
    assert_eq!(
        hand_off.commit.request, deny.request,
        "the agent got the answer that nobody waits for: {:?}",
        hand_off.commit.answers
    );
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(waiting).await.unwrap(), Outcome::Applied);
}

/// The clock goes on while the origin waits for the disk to note another
/// question's expiry. The answer behind it is decided by the time after that.
#[tokio::test]
async fn a_question_that_expires_during_a_slow_write_takes_no_answer() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let _short = ask(&mut rig, &mut disk, 60_000).await;
    let mut long = ask(&mut rig, &mut disk, 120_000).await;
    // The short one is over when the answer to the long one arrives.
    rig.clock.advance(60_000);
    let pressing = press(&rig, rig.phone.press(&long.card, "c1"));
    let stalled = soon(disk.recv()).await.unwrap();
    assert!(matches!(
        stalled.events.as_slice(),
        [Event::Resolved { .. }]
    ));
    // An hour later both are over.
    rig.clock.advance(HOUR);
    stalled.done.send(Ok(())).unwrap();
    heal(disk);
    let reached = soon(async {
        tokio::select! {
            hand_off = &mut long.answer => hand_off.ok(),
            _ = pressing => None,
        }
    })
    .await;
    assert!(
        reached.is_none(),
        "an answer reached a question that expired an hour ago"
    );
}

/// `unknown` means that the agent may have the answer. One that nobody looks at
/// any more is refused instead, and without waiting for other hand-overs.
#[tokio::test]
async fn an_answer_during_a_stop_is_refused_at_once() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut slow = rig.ask(approval("one")).await;
    let other = rig.ask(approval("two")).await;
    let first = press(&rig, rig.phone.press(&slow.card, "c1"));
    let hand_off = soon(&mut slow.answer).await.unwrap();
    rig.stop.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let answer = rig.phone.press(&other.card, "c1");
    let late = press(&rig, answer.clone());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let at_once = late.is_finished();
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(first).await.unwrap(), Outcome::Applied);
    let outcome = soon(late).await.unwrap();
    soon(rig.task).await.unwrap().unwrap();
    let received = events(&rig.temp.state()).iter().any(
        |event| matches!(event, Event::AnswerReceived { request, .. } if *request == answer.request),
    );
    assert!(
        at_once
            && matches!(
                outcome,
                Outcome::HostUnreachable | Outcome::Closed(Closed::Withdrawn)
            ),
        "at once: {at_once}, outcome: {outcome:?}, in the record: {received}"
    );
}

/// The record's `answerable` separates questions a person could not answer from
/// those nobody answered.
#[tokio::test]
async fn a_question_with_a_part_that_takes_no_answer_is_not_answerable() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut ask = approval("");
    ask.kind = Kind::Choice;
    ask.reply = Reply::None;
    let mut open = ask.parts[0].clone();
    open.choices.clear();
    ask.parts[0]
        .choices
        .retain(|one| one.effect != Effect::Deny);
    ask.parts.push(open);
    let question = rig.ask(ask).await;
    // Every envelope that the contract allows for this card is refused.
    for choice in ["c1", "c2"] {
        let mut answer = rig.phone.press(&question.card, choice);
        assert_eq!(rig.answer(answer.clone()).await, Outcome::NotOffered);
        answer.request = origin_support::fresh_request();
        answer.answers.push(answer.answers[0].clone());
        let answer = rig.phone.signed(answer);
        assert_eq!(rig.answer(answer).await, Outcome::NotOffered);
    }
    let written = rig.events_on_disk();
    assert!(matches!(
        written[1],
        Event::Wait {
            answerable: false,
            ..
        }
    ));
}

/// Worth keeping: two devices press in the same moment, one of them wins, and
/// the other one learns it without waiting for the agent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_devices_exactly_one_is_heard() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    for _ in 0..50 {
        let mut question = rig.ask(approval("make")).await;
        let allow = rig.phone.press(&question.card, "c1");
        let deny = rig.watch.press(&question.card, "c2");
        let (allowed, denied) = (press(&rig, allow.clone()), press(&rig, deny.clone()));
        let hand_off = take(&mut question, HandOver::Applied).await;
        let (allowed, denied) = (soon(allowed).await.unwrap(), soon(denied).await.unwrap());
        let late = Outcome::Closed(Closed::Answered);
        if hand_off.commit.request == allow.request {
            assert_eq!((allowed, denied), (Outcome::Applied, late));
            assert_eq!(hand_off.commit.answers, allow.answers);
        } else {
            assert_eq!((allowed, denied), (late, Outcome::Applied));
            assert_eq!(hand_off.commit.answers, deny.answers);
        }
        assert_eq!(rig.closed().await.1, Closed::Answered);
    }
}

/// Worth keeping: while the disk refuses everything, what is owed stays bounded,
/// and the record says itself that older lines are gone.
#[tokio::test]
async fn lines_owed_to_a_broken_disk_are_bounded_and_the_loss_is_admitted() {
    const OWED: usize = 1_024;
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let gap = |source: &str| Event::Gap {
        source: source.to_owned(),
    };
    for number in 1..=OWED + 50 {
        let source = if number > OWED + 40 {
            SourceName::Codex
        } else {
            SourceName::Herdr
        };
        rig.send(SourceEvent::Gap { source }).await;
        let append = soon(disk.recv()).await.unwrap();
        // After the first failure the devices are told, which is a line as well.
        let notice = usize::from(number > 1);
        assert_eq!(append.events.len(), (number + notice).min(OWED));
        append.done.send(Err(Error::Stopped("the disk"))).unwrap();
    }
    rig.stop.send(true).unwrap();
    let last = write(&mut disk).await;
    assert_eq!(last.len(), OWED);
    assert_eq!(last[0], gap("record"));
    assert_eq!(last[OWED - 2], gap("codex"));
    assert!(
        matches!(last[OWED - 1], Event::Resolved { .. }),
        "the notice ends"
    );
    let newest = last.iter().filter(|event| **event == gap("codex")).count();
    assert_eq!(newest, 10, "the newest lines are the ones to keep");
    soon(rig.task).await.unwrap().unwrap();
}

/// Worth keeping: only a press of a device can end a question as answered by a
/// device, whatever word a source chooses.
#[tokio::test]
async fn a_source_cannot_claim_a_devices_answer() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let question = rig.ask(approval("ls")).await;
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        how: Closed::Answered,
    })
    .await;
    let expected = (question.card.question, Closed::AnsweredAtTerminal, None);
    assert_eq!(rig.closed().await, expected);
    let ended = Event::Resolved {
        question: question.card.question,
        by: EndedBy::Terminal,
        reason: Closed::AnsweredAtTerminal,
    };
    assert_eq!(rig.events_on_disk().last(), Some(&ended));
}

/// Worth keeping: a phone revoked while its answer waits for the disk behind
/// another line is refused.
#[tokio::test]
async fn a_device_revoked_during_a_slow_write_is_refused() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let _short = ask(&mut rig, &mut disk, 60_000).await;
    let mut long = ask(&mut rig, &mut disk, 120_000).await;
    rig.clock.advance(60_000);
    let pressing = press(&rig, rig.phone.press(&long.card, "c1"));
    let stalled = soon(disk.recv()).await.unwrap();
    let known = HashMap::from([(rig.watch.id, rig.watch.keys())]);
    rig.roster.send(Arc::new(known)).unwrap();
    stalled.done.send(Ok(())).unwrap();
    heal(disk);
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Unauthorized);
    assert!(long.answer.try_recv().is_err());
}

/// The owner removes the device while the accepted answer itself is on its way
/// to the disk. Whoever removed it was told that it can answer nothing more.
#[tokio::test]
async fn a_device_revoked_while_its_own_answer_is_written_is_not_heard() {
    let paired = |keys: bool| {
        move |rig: &Rig| {
            let phone = keys.then(|| (rig.phone.id, rig.watch.keys()));
            phone.into_iter().collect::<HashMap<_, _>>()
        }
    };
    // Gone, and there with other keys.
    for known in [paired(false), paired(true)] {
        let (mut rig, mut disk) = Setup::default().start_on();
        write(&mut disk).await;
        rig.snapshot().await;
        let mut question = ask(&mut rig, &mut disk, HOUR).await;
        let answer = rig.phone.press(&question.card, "c1");
        let pressing = press(&rig, answer.clone());
        let commit = soon(disk.recv()).await.unwrap();
        assert!(matches!(commit.events[1], Event::Committed { .. }));
        rig.roster.send(Arc::new(known(&rig))).unwrap();
        commit.done.send(Ok(())).unwrap();
        let lines = write(&mut disk).await;
        assert!(
            lines.iter().any(|line| matches!(
                line,
                Event::AnswerDecided {
                    outcome: Outcome::Unknown,
                    ..
                }
            )),
            "{lines:?}"
        );
        heal(disk);
        assert_eq!(soon(pressing).await.unwrap(), Outcome::Unknown);
        assert!(question.answer.try_recv().is_err(), "the agent got it");
        let (closed, reason, _) = rig.closed().await;
        assert_eq!(
            (closed, reason),
            (question.card.question, Closed::Withdrawn)
        );
        // A press is decided once: every copy hears the same.
        assert_eq!(rig.answer(answer).await, Outcome::Unknown);
    }
}
