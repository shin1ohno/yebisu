#![allow(clippy::unwrap_used, clippy::expect_used)]
//! One answer, once, to the question that was shown.

mod origin_support;

use origin_support::{
    Device, HOST, Rig, WALL, approval, choice, fresh_request, is_committed, lines, soon, take,
};
use std::{collections::HashMap, sync::Arc};
use yebisu_bell::{
    origin::OriginEvent,
    source::{SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::PartAnswer,
    card::{Effect, Kind, Reply},
    desk::{Closed, HandOver, Outcome},
    id::{Digest, HostId, QuestionId},
    record::{EndedBy, Event, Handed},
    trust::Level,
};

#[tokio::test]
async fn an_answer_reaches_the_agent_that_asked() {
    let mut rig = Rig::start();
    let first = rig.any_event().await;
    let OriginEvent::Snapshot { name, epoch, .. } = first else {
        panic!("{first:?}");
    };
    assert_eq!(name, "pro-dev");
    let mut question = rig.ask(approval("git push origin main")).await;
    let card = question.card.clone();
    assert_eq!((card.host, card.host_name.as_str()), (HOST, "pro-dev"));
    // The wait is on disk before anybody hears of the question.
    assert!(
        matches!(rig.events_on_disk().last(), Some(Event::Wait { question, .. }) if *question == card.question)
    );

    let answer = rig.phone.press(&card, "c1");
    let pressing = tokio::spawn({
        let (origin, answer) = (rig.origin.clone(), answer.clone());
        async move { origin.answer(answer).await }
    });
    let hand_off = soon(&mut question.answer).await.unwrap();
    assert!(is_committed(
        &rig.temp.state(),
        card.question,
        answer.request
    ));
    assert_eq!(hand_off.commit.question, card.question);
    assert_eq!(hand_off.commit.device, rig.phone.id);
    assert_eq!(hand_off.commit.answers, answer.answers);
    assert!(!pressing.is_finished(), "the result is not known yet");
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    assert_eq!(
        rig.closed().await,
        (
            card.question,
            Closed::Answered,
            Some((rig.phone.id, answer.request))
        )
    );
    rig.send(SourceEvent::Resumed {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        seen_mono_ms: rig.clock.mono(),
    })
    .await;
    // An agent resumes once per question, however often its source says so.
    rig.send(SourceEvent::Resumed {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        seen_mono_ms: rig.clock.mono(),
    })
    .await;
    let (temp, _) = rig.end().await;

    let written = lines(&temp.state());
    assert!(written.iter().all(|line| line.epoch == epoch));
    let names: Vec<String> = written
        .iter()
        .map(|line| {
            let line = serde_json::to_value(line).unwrap();
            line["event"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        names,
        [
            "start",
            "wait",
            "answer_received",
            "committed",
            "handed_over",
            "answer_decided",
            "resolved",
            "resumed"
        ]
    );
    // Identifiers and times only.
    let folder = temp.path().join("record/2026-12.jsonl");
    let text = std::fs::read_to_string(folder).unwrap();
    assert!(!text.contains("git push") && !text.contains("Allow"));
}

#[tokio::test]
async fn a_refused_press_changes_nothing() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("ls")).await;
    let other = rig.ask(approval("rm -rf /")).await;
    let card = question.card.clone();
    let phone = rig.phone.clone();

    let mut forged = phone.press(&card, "c2");
    forged.answers[0].choices[0] = "c1".to_owned();
    let mut unlocked = phone.press_as(&card, "c1", Level::Locked, fresh_request());
    unlocked.level = Level::Unlocked;
    let mut wrong_shape = phone.press(&card, "c1");
    wrong_shape.v = 2;
    let mut moved = phone.press(&card, "c1");
    moved.question = other.card.question;
    let mut elsewhere = phone.press(&card, "c1");
    elsewhere.host = HostId::from_bytes([8; 32]);
    let mut stale = phone.press(&card, "c1");
    stale.digest = Digest::from_bytes([9; 32]);
    let mut unknown = phone.press(&card, "c1");
    unknown.question = QuestionId::from_bytes([9; 16]);
    let stranger = Device::new(9).press(&card, "c1");
    let locked = phone.press_as(&card, "c1", Level::Locked, fresh_request());

    let before = rig.events_on_disk().len();
    for strange in [forged, unlocked, stranger, moved.clone()] {
        assert_eq!(rig.answer(strange).await, Outcome::Unauthorized);
    }
    assert_eq!(rig.answer(wrong_shape).await, Outcome::Malformed);
    assert_eq!(
        rig.events_on_disk().len(),
        before,
        "a stranger fills the disk"
    );

    for (answer, outcome) in [
        // Signed for one question, but with the digest of another.
        (phone.signed(moved), Outcome::Changed),
        (phone.signed(elsewhere), Outcome::Changed),
        (phone.signed(stale), Outcome::Changed),
        (
            phone.signed(unknown),
            Outcome::Closed(Closed::UnknownQuestion),
        ),
        (phone.press(&card, "c9"), Outcome::NotOffered),
        (locked, Outcome::NeedsMoreTrust),
    ] {
        let before = rig.events_on_disk().len();
        // A retry gets the same answer and no new lines.
        for _ in 0..3 {
            assert_eq!(rig.answer(answer.clone()).await, outcome);
        }
        assert_eq!(rig.events_on_disk().len(), before + 2);
    }

    // Both questions still wait, and the right answer still works.
    let pressing = rig.answer(phone.press(&card, "c1"));
    let taking = take(&mut question, HandOver::Applied);
    let (outcome, _) = tokio::join!(pressing, taking);
    assert_eq!(outcome, Outcome::Applied);
    let mut other = other;
    assert!(other.answer.try_recv().is_err());
}

#[tokio::test]
async fn a_request_number_belongs_to_one_press() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut first = rig.ask(approval("one")).await;
    let mut second = rig.ask(approval("two")).await;
    let phone = rig.phone.clone();
    let request = fresh_request();
    let press = phone.press_as(&first.card, "c1", Level::Unlocked, request);
    let (outcome, _) = tokio::join!(rig.answer(press), take(&mut first, HandOver::Applied));
    assert_eq!(outcome, Outcome::Applied);
    let reused = phone.press_as(&second.card, "c1", Level::Unlocked, request);
    assert_eq!(rig.answer(reused).await, Outcome::Malformed);
    assert!(second.answer.try_recv().is_err());
    // Another device may draw the same number.
    let watch = rig
        .watch
        .press_as(&second.card, "c1", Level::Unlocked, request);
    let (outcome, _) = tokio::join!(rig.answer(watch), take(&mut second, HandOver::Applied));
    assert_eq!(outcome, Outcome::Applied);
}

#[tokio::test]
async fn copies_of_a_press_share_its_one_hand_over() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("make")).await;
    let answer = rig.phone.press(&question.card, "c1");
    let mut copies = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let (origin, answer) = (rig.origin.clone(), answer.clone());
        copies.spawn(async move { origin.answer(answer).await });
    }
    let hand_off = soon(&mut question.answer).await.unwrap();
    rig.poke().await;
    // While the agent has it, another device is too late, whatever it says.
    let late = rig.watch.press(&question.card, "c2");
    assert_eq!(rig.answer(late).await, Outcome::Closed(Closed::Answered));
    assert_eq!(copies.len(), 20);
    assert!(copies.try_join_next().is_none());
    hand_off.done.send(HandOver::Applied).unwrap();
    let outcomes = soon(copies.join_all()).await;
    assert_eq!(outcomes, vec![Outcome::Applied; 20]);
    // And a copy that comes much later.
    assert_eq!(rig.answer(answer).await, Outcome::Applied);
    let written = rig.events_on_disk();
    let count = |wanted: fn(&Event) -> bool| written.iter().filter(|event| wanted(event)).count();
    assert_eq!(count(|event| matches!(event, Event::Committed { .. })), 1);
    assert_eq!(count(|event| matches!(event, Event::HandedOver { .. })), 1);
    // One press of the phone and one of the watch.
    assert_eq!(
        count(|event| matches!(event, Event::AnswerDecided { .. })),
        2
    );
}

#[tokio::test]
async fn somebody_at_the_terminal_was_faster() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    // The agent dropped its channel, but its source has not said so yet.
    let question = rig.ask(approval("ls")).await;
    drop(question.answer);
    let press = rig.phone.press(&question.card, "c1");
    assert_eq!(rig.answer(press).await, Outcome::Lost);
    let expected = (question.card.question, Closed::AnsweredAtTerminal, None);
    assert_eq!(rig.closed().await, expected);
    // Its late word changes nothing.
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        how: Closed::Withdrawn,
    })
    .await;

    // The agent says itself that the answer was dropped.
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let (outcome, _) = tokio::join!(rig.answer(press), take(&mut question, HandOver::Lost));
    assert_eq!(outcome, Outcome::Lost);
    let (id, reason, by) = rig.closed().await;
    assert_eq!((id, by), (question.card.question, None));
    assert_eq!(reason, Closed::AnsweredAtTerminal);

    // The source was first.
    let question = rig.ask(approval("ls")).await;
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    rig.closed().await;
    let press = rig.phone.press(&question.card, "c1");
    let outcome = rig.answer(press).await;
    assert_eq!(outcome, Outcome::Closed(Closed::AnsweredAtTerminal));
    // The way to the agent is closed, so a hook stops waiting.
    assert!(soon(question.answer).await.is_err());

    let resolved: Vec<EndedBy> = rig
        .events_on_disk()
        .into_iter()
        .filter_map(|event| match event {
            Event::Resolved { by, .. } => Some(by),
            _ => None,
        })
        .collect();
    assert_eq!(resolved, [EndedBy::Terminal; 3]);
}

#[tokio::test]
async fn a_revoked_device_is_refused_at_once() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let question = rig.ask(approval("ls")).await;
    let known = HashMap::from([(rig.watch.id, rig.watch.keys())]);
    rig.roster.send(Arc::new(known)).unwrap();
    let press = rig.phone.press(&question.card, "c2");
    assert_eq!(rig.answer(press).await, Outcome::Unauthorized);
}

#[tokio::test]
async fn words_and_several_parts_arrive_as_they_were_signed() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut ask = approval("");
    ask.kind = Kind::Choice;
    let mut part = ask.parts.remove(0);
    part.choices = vec![
        choice("a1", "React", Effect::Pick, Level::Locked),
        choice("a2", "Vue", Effect::Pick, Level::Locked),
    ];
    part.multi = true;
    let mut second = part.clone();
    second.choices = vec![choice("b1", "yes", Effect::Pick, Level::Locked)];
    second.custom = true;
    ask.parts = vec![part, second];
    ask.reply = Reply::Unlocked;

    let mut question = rig.ask(ask.clone()).await;
    let mut press = rig.phone.press(&question.card, "a1");
    press.answers = vec![
        PartAnswer {
            choices: vec!["a1".to_owned(), "a2".to_owned()],
            text: None,
        },
        PartAnswer {
            choices: Vec::new(),
            text: Some("どちらでも".to_owned()),
        },
    ];
    let press = rig.phone.signed(press);
    let (outcome, taken) = tokio::join!(
        rig.answer(press.clone()),
        take(&mut question, HandOver::Applied)
    );
    assert_eq!(outcome, Outcome::Applied);
    assert_eq!(taken.commit.answers, press.answers);
    rig.closed().await;

    let mut question = rig.ask(ask).await;
    let mut press = rig.phone.press(&question.card, "a1");
    press.answers.clear();
    press.reply = Some("まず理由を教えて".to_owned());
    let press = rig.phone.signed(press);
    let (_, taken) = tokio::join!(
        rig.answer(press.clone()),
        take(&mut question, HandOver::Applied)
    );
    assert_eq!(taken.commit.reply, press.reply);
    assert!(taken.commit.answers.is_empty());
}

#[tokio::test]
async fn the_record_tells_times_of_the_host_and_the_device() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    rig.clock.advance(2_500);
    let mut question = rig.ask(approval("ls")).await;
    // Seen by the source at 1,000 on the monotonic clock, asked 2.5 s later.
    assert_eq!(question.card.asked_ms, WALL);
    let press = rig.phone.press(&question.card, "c1");
    tokio::join!(
        rig.answer(press.clone()),
        take(&mut question, HandOver::Applied)
    );
    let written = rig.events_on_disk();
    assert!(
        matches!(&written[1], Event::Wait { seen_ms, source, answerable: true, .. }
        if *seen_ms == WALL && source == "claude_hook")
    );
    assert!(
        matches!(&written[2], Event::AnswerReceived { sent_ms, surface, level: Level::Unlocked, .. }
        if *sent_ms == press.sent_ms && surface == "watch")
    );
    assert!(matches!(
        &written[4],
        Event::HandedOver {
            result: Handed::Applied,
            ..
        }
    ));
}
