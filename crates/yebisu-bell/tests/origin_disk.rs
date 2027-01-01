#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Nothing happens that the record does not know first: broken and slow disks,
//! ends of the program, and what a next run makes of them.

mod origin_support;

use origin_support::{
    Rig, Setup, approval, asked, events, is_committed, lines, restart, soon, take,
};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    Error,
    origin::{OriginEvent, REQUESTS},
    record::Append,
    source::{Channel, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    card::{Card, Kind},
    desk::{Closed, HandOver, Outcome},
    id::QuestionId,
    record::{EndedBy, Event, Handed},
};

/// Lets one append succeed and returns its lines.
async fn write(disk: &mut mpsc::Receiver<Append>) -> Vec<Event> {
    let append = soon(disk.recv()).await.unwrap();
    append.done.send(Ok(())).unwrap();
    append.events
}

async fn refuse(disk: &mut mpsc::Receiver<Append>) -> Vec<Event> {
    let append = soon(disk.recv()).await.unwrap();
    append
        .done
        .send(Err(Error::Stopped("the test's disk")))
        .unwrap();
    append.events
}

/// Asks one question over a disk that the test plays.
async fn ask(rig: &mut Rig, disk: &mut mpsc::Receiver<Append>) -> origin_support::Question {
    let (question, lines) = tokio::join!(rig.ask(approval("ls")), write(disk));
    assert!(matches!(lines.as_slice(), [Event::Wait { .. }]));
    question
}

/// What the devices are told when the record cannot be written.
async fn notice(rig: &mut Rig) -> Card {
    let OriginEvent::Asked {
        card, held_ms: 0, ..
    } = rig.event().await
    else {
        panic!("no notice");
    };
    card.check().unwrap();
    assert_eq!(
        (card.agent.as_str(), card.kind),
        ("yebisu-bell", Kind::Text)
    );
    *card
}

/// Only the list of agents may have changed.
fn nothing_new(rig: &mut Rig) {
    while let Ok(event) = rig.events.try_recv() {
        assert!(matches!(event, OriginEvent::Agents(_)), "{event:?}");
    }
}

#[tokio::test]
async fn a_disk_that_refuses_the_start_starts_nothing() {
    let (rig, mut disk) = Setup::default().start_on();
    let lines = refuse(&mut disk).await;
    assert!(matches!(lines.as_slice(), [Event::Start { .. }]));
    assert!(soon(rig.task).await.unwrap().is_err());
    let late = rig.origin.evidence(QuestionId::from_bytes([1; 16])).await;
    assert!(matches!(late, Err(Error::HostUnreachable)));
}

#[tokio::test]
async fn a_wait_that_cannot_be_recorded_stays_at_the_terminal() {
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
    let refused = refuse(&mut disk).await;
    let [Event::Wait { question, .. }] = refused.as_slice() else {
        panic!("{refused:?}");
    };
    // The hook hears at once that nobody will answer over it.
    assert!(soon(answer).await.is_err());
    // The devices hear that something is wrong, once, and nothing of this one.
    let notice = notice(&mut rig).await;
    assert_ne!(notice.question, *question);
    assert!(!notice.body.contains("ls") && !notice.takes_answers());
    rig.poke().await;
    nothing_new(&mut rig);
    // It still does not work at the next look, and nobody is told again.
    rig.clock.advance(5_000);
    let (retried, ()) = tokio::join!(refuse(&mut disk), rig.poke());
    assert_eq!(retried.len(), 4);
    rig.poke().await;
    nothing_new(&mut rig);
    // The disk works again, and so does everything else. The record first makes
    // up for the question that no device got.
    let (_, lines) = tokio::join!(rig.ask(approval("ls")), write(&mut disk));
    let source = "claude_hook".to_owned();
    let (by, reason) = (EndedBy::AgentGone, Closed::Withdrawn);
    let resolved = Event::Resolved {
        question: *question,
        by,
        reason,
    };
    let owed = [refused[0].clone(), Event::Gap { source }, resolved];
    assert_eq!(lines[..3], owed);
    // The report leaves the notice out, by the name of its source.
    let [Event::Wait { source, .. }, Event::Wait { .. }] = &lines[3..] else {
        panic!("{lines:?}");
    };
    assert_eq!(source, "ask_test");
    // And the notice goes.
    let ending = write(&mut disk).await;
    assert!(
        matches!(ending.as_slice(), [Event::Resolved { question, .. }] if *question == notice.question)
    );
    assert_eq!(
        rig.closed().await,
        (notice.question, Closed::Withdrawn, None)
    );
}

#[tokio::test]
async fn an_answer_that_cannot_be_recorded_is_not_handed_over() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let question = ask(&mut rig, &mut disk).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let retry = press.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    let lines = refuse(&mut disk).await;
    assert!(matches!(
        lines.as_slice(),
        [Event::AnswerReceived { .. }, Event::Committed { .. }]
    ));
    // The disk also refuses to note how it ended.
    let ending = refuse(&mut disk).await;
    assert_eq!(ending.len(), 3);
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Unknown);
    assert_eq!(rig.closed().await.1, Closed::Withdrawn);
    assert!(soon(question.answer).await.is_err(), "the agent got it");
    notice(&mut rig).await;
    assert_eq!(rig.answer(retry).await, Outcome::Unknown);

    // What happened is owed, and comes before the next line.
    let (channel, _answer) = oneshot::channel();
    let episode = rig.episode();
    rig.send(asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("ls"),
        Channel::Once(channel),
    ))
    .await;
    let lines = write(&mut disk).await;
    assert_eq!(lines[..3], ending[..]);
    assert!(matches!(
        lines[3..],
        [Event::Wait { .. }, Event::Wait { .. }]
    ));
    assert!(
        !ending
            .iter()
            .any(|event| matches!(event, Event::Committed { .. }))
    );
}

#[tokio::test]
async fn an_answer_waits_for_a_slow_disk() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let mut question = ask(&mut rig, &mut disk).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    let commit = soon(disk.recv()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(question.answer.try_recv().is_err(), "ahead of the disk");
    // Meanwhile the queue fills up. What does not fit is refused, not kept.
    let mut waiting = Vec::new();
    for _ in 0..REQUESTS {
        let origin = rig.origin.clone();
        let none = QuestionId::from_bytes([0; 16]);
        waiting.push(tokio::spawn(async move { origin.evidence(none).await }));
    }
    while waiting.iter().all(|request| !request.is_finished()) {
        let more = rig.origin.evidence(QuestionId::from_bytes([0; 16]));
        let more = tokio::time::timeout(std::time::Duration::from_millis(5), more).await;
        if let Ok(refused) = more {
            assert!(matches!(refused, Err(Error::HostUnreachable)));
            break;
        }
    }
    let late = rig.watch.press(&question.card, "c1");
    assert_eq!(rig.answer(late).await, Outcome::HostUnreachable);

    commit.done.send(Ok(())).unwrap();
    let ((), ending) = tokio::join!(
        async {
            take(&mut question, HandOver::Applied).await;
        },
        write(&mut disk)
    );
    assert!(matches!(
        ending.as_slice(),
        [
            Event::HandedOver {
                result: Handed::Applied,
                ..
            },
            Event::AnswerDecided { .. },
            Event::Resolved { .. }
        ]
    ));
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
}

#[tokio::test]
async fn an_applied_answer_is_reported_even_if_its_line_is_not_written() {
    let (mut rig, mut disk) = Setup::default().start_on();
    write(&mut disk).await;
    rig.snapshot().await;
    let mut question = ask(&mut rig, &mut disk).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    write(&mut disk).await;
    take(&mut question, HandOver::Applied).await;
    let owed = refuse(&mut disk).await;
    // The agent has the answer; saying anything else would be wrong.
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    assert_eq!(rig.closed().await.1, Closed::Answered);
    notice(&mut rig).await;
    rig.stop.send(true).unwrap();
    // The end of the notice comes with it, at the first or the second try.
    let last = write(&mut disk).await;
    assert_eq!(last[..owed.len()], owed);
    soon(rig.task).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_stop_waits_for_the_answer_on_its_way_and_withdraws_the_rest() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut answered = rig.ask(approval("one")).await;
    let open = rig.ask(approval("two")).await;
    let press = rig.phone.press(&answered.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    let hand_off = soon(&mut answered.answer).await.unwrap();
    rig.stop.send(true).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!rig.task.is_finished());
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    soon(rig.task).await.unwrap().unwrap();
    assert!(soon(open.answer).await.is_err());
    let written = events(&rig.temp.state());
    let question = open.card.question;
    let (by, reason) = (EndedBy::AgentGone, Closed::Withdrawn);
    assert_eq!(
        written.last(),
        Some(&Event::Resolved {
            question,
            by,
            reason
        })
    );
    let late = rig.origin.answer(rig.phone.press(&open.card, "c1"));
    assert_eq!(soon(late).await, Outcome::HostUnreachable);
}

#[tokio::test]
async fn questions_do_not_survive_a_crash_and_decisions_do() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut done = rig.ask(approval("done")).await;
    let open = rig.ask(approval("open")).await;
    let mut taken = rig.ask(approval("taken")).await;
    let phone = rig.phone.clone();
    let applied = phone.press(&done.card, "c1");
    tokio::join!(
        rig.answer(applied.clone()),
        take(&mut done, HandOver::Applied)
    );
    let halfway = phone.press(&taken.card, "c1");
    let origin = rig.origin.clone();
    let sent = halfway.clone();
    let pressing = tokio::spawn(async move { origin.answer(sent).await });
    let _hand_off = soon(&mut taken.answer).await.unwrap();
    let (temp, clock) = rig.crash().await;
    // The hub lost the origin while it waited: it may have been applied.
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Unknown);
    let before = lines(&temp.state()).len();

    let mut rig = restart(temp, clock).await;
    let (cards, _) = rig.snapshot().await;
    assert!(cards.is_empty());
    let written = events(&rig.temp.state());
    let started = &written[before..];
    assert!(matches!(started[0], Event::Start { .. }));
    let ended: Vec<QuestionId> = started
        .iter()
        .filter_map(|event| match event {
            Event::Resolved { question, .. } => Some(*question),
            _ => None,
        })
        .collect();
    assert_eq!(ended.len(), 2);
    assert!(ended.contains(&open.card.question) && ended.contains(&taken.card.question));

    // The first results stay, and an old question is nobody's.
    assert_eq!(rig.answer(applied).await, Outcome::Applied);
    assert_eq!(rig.answer(halfway).await, Outcome::Unknown);
    let late = phone.press(&open.card, "c1");
    let unknown = Outcome::Closed(Closed::UnknownQuestion);
    assert_eq!(rig.answer(late).await, unknown);
    let fresh = rig.ask(approval("fresh")).await;
    assert_eq!(
        rig.answer(phone.press(&fresh.card, "c9")).await,
        Outcome::NotOffered
    );

    let (temp, clock) = rig.end().await;
    let mut rig = restart(temp, clock).await;
    rig.snapshot().await;
    let written = events(&rig.temp.state());
    // Nothing was open, so nothing is closed a second time.
    assert!(matches!(written.last(), Some(Event::Start { .. })));
}

#[tokio::test]
async fn the_last_word_of_a_source_is_recorded_at_the_end() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let (outcome, hand_off) = tokio::join!(
        rig.answer(press.clone()),
        take(&mut question, HandOver::Applied)
    );
    assert_eq!(outcome, Outcome::Applied);
    assert_eq!(hand_off.commit.request, press.request);
    assert!(is_committed(
        &rig.temp.state(),
        question.card.question,
        press.request
    ));
    let (source, episode) = (SourceName::ClaudeHook, question.episode);
    rig.send(SourceEvent::Resumed {
        source,
        episode,
        seen_mono_ms: rig.clock.mono(),
    })
    .await;
    let (temp, _) = rig.end().await;
    let written = events(&temp.state());
    assert!(
        written
            .iter()
            .any(|event| matches!(event, Event::Resumed { .. }))
    );
}

#[tokio::test]
async fn the_origin_ends_with_its_last_handle() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let (unused, _) = yebisu_bell::origin::OriginHandle::new(origin_support::HOST);
    drop(std::mem::replace(&mut rig.origin, unused));
    soon(rig.task).await.unwrap().unwrap();
    while let Ok(event) = rig.events.try_recv() {
        assert!(!matches!(event, OriginEvent::Asked { .. }));
    }
}
