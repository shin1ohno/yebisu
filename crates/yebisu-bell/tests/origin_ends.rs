#![allow(clippy::unwrap_used, clippy::expect_used)]
//! How a question ends without an answer, and what slow or dead sources and
//! adapters with mistakes can do.

mod origin_support;

use origin_support::{HOUR, Question, Rig, Setup, approval, asked, choice, pane, soon, take};
use std::{sync::Arc, time::Duration};
use tokio::sync::oneshot;
use yebisu_bell::{
    origin::{OriginEvent, task::Limits},
    source::{Channel, Episode, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    ask::Ask,
    card::{Effect, Kind, Reply},
    desk::{Closed, HandOver, MAX_OPEN, Outcome},
    record::{EndedBy, Event},
    trust::Level,
};

fn last_resolved(events: &[Event]) -> (EndedBy, Closed) {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Resolved { by, reason, .. } => Some((*by, *reason)),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn a_question_expires_whatever_the_wall_clock_says() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("ls")).await;
    let card = question.card.clone();
    // A clock that is set back does not make it last longer.
    rig.clock.set_wall(card.asked_ms - 24 * HOUR);
    rig.clock.advance(HOUR - 1);
    rig.poke().await;
    assert!(question.answer.try_recv().is_err());
    let early = rig.phone.press(&card, "c9");
    assert_eq!(rig.answer(early).await, Outcome::NotOffered);
    rig.clock.advance(1);
    let late = rig.phone.press(&card, "c1");
    let expired = Outcome::Closed(Closed::Expired);
    assert_eq!(rig.answer(late).await, expired);
    assert_eq!(rig.closed().await, (card.question, Closed::Expired, None));
    assert!(soon(question.answer).await.is_err(), "the hook still waits");
    let expected = (EndedBy::Expiry, Closed::Expired);
    assert_eq!(last_resolved(&rig.events_on_disk()), expected);
}

/// While a host sleeps only its wall clock goes on. The card says when the
/// question ends, and the devices go by that.
#[tokio::test]
async fn the_sleep_of_the_host_counts() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let question = rig.ask(approval("ls")).await;
    let slept = rig.ask(approval("make")).await;
    // Short of the end, it is still open in the morning.
    rig.clock.set_wall(question.card.expires_ms - 1_000);
    let early = rig.phone.press(&question.card, "c9");
    assert_eq!(rig.answer(early).await, Outcome::NotOffered);
    rig.clock.set_wall(slept.card.expires_ms + 5_000);
    // The very first thing after waking up is a press.
    let late = rig.phone.press(&slept.card, "c1");
    let expired = Outcome::Closed(Closed::Expired);
    assert_eq!(rig.answer(late).await, expired);
    assert!(soon(slept.answer).await.is_err(), "the hook still waits");
    for card in [&question.card, &slept.card] {
        let ended = (card.question, Closed::Expired, None);
        assert_eq!(rig.closed().await, ended);
    }
    let expected = (EndedBy::Expiry, Closed::Expired);
    assert_eq!(last_resolved(&rig.events_on_disk()), expected);
}

#[tokio::test]
async fn the_timer_ends_a_question_that_nobody_touches() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let episode = rig.episode();
    let (channel, _answer) = oneshot::channel();
    let mut event = asked(
        SourceName::Codex,
        episode,
        None,
        approval("ls"),
        Channel::Once(channel),
    );
    if let SourceEvent::Asked { lifetime_ms, .. } = &mut event {
        *lifetime_ms = 1_000;
    }
    rig.send(event).await;
    assert!(matches!(rig.event().await, OriginEvent::Asked { .. }));
    // The task sleeps for one real second; until then the clock moves on.
    rig.clock.advance(1_000);
    let (_, reason, _) = rig.closed().await;
    assert_eq!(reason, Closed::Expired);
}

/// A source gives the same request up and tells it again, hours later if need be.
#[tokio::test]
async fn a_question_that_is_told_again_names_the_earlier_one() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let first = rig.ask(approval("ls")).await;
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: first.episode,
        how: Closed::Withdrawn,
    })
    .await;
    rig.closed().await;
    rig.clock.advance(20 * HOUR);
    for (source, expected) in [
        // Another source's episodes are others.
        (SourceName::Codex, None),
        (SourceName::ClaudeHook, Some(first.card.question)),
    ] {
        let only = Channel::TerminalOnly;
        let mut again = asked(source, rig.episode(), None, approval("ls"), only);
        if let SourceEvent::Asked { repeats, .. } = &mut again {
            *repeats = Some(first.episode);
        }
        rig.send(again).await;
        let OriginEvent::Asked { repeats, .. } = rig.event().await else {
            panic!("not asked");
        };
        assert_eq!(repeats, expected);
    }
}

#[tokio::test]
async fn an_expiry_does_not_take_back_an_answer_on_its_way() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    let hand_off = soon(&mut question.answer).await.unwrap();
    rig.clock.advance(2 * HOUR);
    rig.poke().await;
    rig.send(SourceEvent::Gap {
        source: SourceName::ClaudeHook,
    })
    .await;
    rig.poke().await;
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    let (_, reason, by) = rig.closed().await;
    assert_eq!(reason, Closed::Answered);
    assert!(by.is_some());
}

#[tokio::test]
async fn a_slow_source_delays_only_its_own_answer() {
    let limits = Limits {
        hand_over: Duration::from_millis(400),
        ..Limits::default()
    };
    let mut rig = Setup {
        limits,
        ..Setup::default()
    }
    .start();
    rig.snapshot().await;
    let mut slow = rig.ask(approval("slow")).await;
    let mut quick = rig.ask(approval("quick")).await;
    let press = rig.phone.press(&slow.card, "c1");
    let origin = rig.origin.clone();
    let waiting = tokio::spawn(async move { origin.answer(press).await });
    // Taken, and then silence.
    let held = soon(&mut slow.answer).await.unwrap();
    for _ in 0..3 {
        let press = rig.phone.press(&quick.card, "c1");
        let (outcome, _) = tokio::join!(rig.answer(press), take(&mut quick, HandOver::Applied));
        assert_eq!(outcome, Outcome::Applied);
        assert!(!waiting.is_finished());
        assert_eq!(rig.closed().await.0, quick.card.question);
        quick = rig.ask(approval("next")).await;
    }
    assert_eq!(soon(waiting).await.unwrap(), Outcome::Unknown);
    let (id, reason, _) = rig.closed().await;
    assert_eq!((id, reason), (slow.card.question, Closed::Withdrawn));
    // A result after the deadline finds nobody, and nothing is repeated.
    assert!(held.done.send(HandOver::Applied).is_err());
    let written = rig.events_on_disk();
    let of_slow = written
        .iter()
        .filter(|event| matches!(event, Event::HandedOver { question, .. } if *question == slow.card.question))
        .count();
    assert_eq!(of_slow, 1);
}

#[tokio::test]
async fn a_source_that_dies_with_the_answer_leaves_it_unknown() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let retry = press.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    drop(soon(&mut question.answer).await.unwrap());
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Unknown);
    // Never retried by the program, also not when the device asks again.
    assert_eq!(rig.answer(retry).await, Outcome::Unknown);
}

#[tokio::test]
async fn a_gap_ends_only_the_questions_of_its_source() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let hook = rig.ask(approval("one")).await;
    let codex = rig.ask_from(SourceName::Codex, None, approval("two")).await;
    let mut herdr = rig
        .ask_from(SourceName::Herdr, None, approval("three"))
        .await;
    rig.send(SourceEvent::Gap {
        source: SourceName::Codex,
    })
    .await;
    let expected = (codex.card.question, Closed::Withdrawn, None);
    assert_eq!(rig.closed().await, expected);
    let press = rig.phone.press(&herdr.card, "c1");
    let (outcome, _) = tokio::join!(rig.answer(press), take(&mut herdr, HandOver::Applied));
    assert_eq!(outcome, Outcome::Applied);
    rig.closed().await;
    let gap = Event::Gap {
        source: "codex".to_owned(),
    };
    assert!(rig.events_on_disk().contains(&gap));

    // Every source is gone: nobody could report an end any more.
    let (unused, _) = tokio::sync::mpsc::channel(1);
    drop(std::mem::replace(&mut rig.sources, unused));
    let expected = (hook.card.question, Closed::Withdrawn, None);
    assert_eq!(rig.closed().await, expected);
    let press = rig.phone.press(&hook.card, "c1");
    let outcome = rig.answer(press).await;
    assert_eq!(outcome, Outcome::Closed(Closed::Withdrawn));
}

#[tokio::test]
async fn a_source_that_forgets_a_question_is_noticed() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let question = rig.ask(approval("ls")).await;
    drop(question.answer);
    // One look sees it, the next one acts: a source that is about to say how
    // the question ended gets the time to do so.
    rig.clock.advance(5_000);
    rig.poke().await;
    assert!(
        rig.events
            .try_recv()
            .is_ok_and(|event| matches!(event, OriginEvent::Agents(_)))
    );
    assert!(rig.events.try_recv().is_err());
    rig.clock.advance(5_000);
    rig.poke().await;
    let expected = (question.card.question, Closed::AnsweredAtTerminal, None);
    assert_eq!(rig.closed().await, expected);
}

#[tokio::test]
async fn an_agent_that_works_again_has_no_open_question() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let question = rig.ask(approval("ls")).await;
    rig.send(SourceEvent::Resumed {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        seen_mono_ms: rig.clock.mono(),
    })
    .await;
    assert_eq!(rig.closed().await.1, Closed::AnsweredAtTerminal);

    // The source sees the agent working before it reports the hand-over.
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let origin = rig.origin.clone();
    let pressing = tokio::spawn(async move { origin.answer(press).await });
    let hand_off = soon(&mut question.answer).await.unwrap();
    rig.send(SourceEvent::Resumed {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        seen_mono_ms: rig.clock.mono(),
    })
    .await;
    rig.poke().await;
    hand_off.done.send(HandOver::Applied).unwrap();
    assert_eq!(soon(pressing).await.unwrap(), Outcome::Applied);
    let written = rig.events_on_disk();
    let resumed: Vec<usize> = written
        .iter()
        .enumerate()
        .filter(|(_, event)| matches!(event, Event::Resumed { .. }))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(resumed, [3, written.len() - 1], "{written:#?}");
}

#[tokio::test]
async fn an_episode_used_twice_ends_its_first_question() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let first = rig.ask(approval("one")).await;
    let (channel, _answer) = oneshot::channel();
    let again = asked(
        SourceName::ClaudeHook,
        first.episode,
        None,
        approval("two"),
        Channel::Once(channel),
    );
    rig.send(again).await;
    let expected = (first.card.question, Closed::Withdrawn, None);
    assert_eq!(rig.closed().await, expected);
    assert!(matches!(rig.event().await, OriginEvent::Asked { card, .. } if card.body == "two"));
    // Sources count for themselves: the same number elsewhere is another one.
    rig.send(SourceEvent::Ended {
        source: SourceName::Codex,
        episode: first.episode,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: Episode(999),
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    rig.poke().await;
    assert!(
        rig.events_on_disk()
            .iter()
            .filter(|event| matches!(event, Event::Resolved { .. }))
            .count()
            == 1
    );
}

#[tokio::test]
async fn a_question_without_a_channel_offers_nothing() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let episode = rig.episode();
    let mut ask = approval("ls");
    ask.parts[0].custom = true;
    let event = asked(
        SourceName::Herdr,
        episode,
        Some(pane("w1:p2")),
        ask,
        Channel::TerminalOnly,
    );
    rig.send(event).await;
    let OriginEvent::Asked { card, .. } = rig.event().await else {
        panic!("not asked");
    };
    assert_eq!(card.reply, Reply::None);
    assert!(
        card.parts
            .iter()
            .all(|part| part.choices.is_empty() && !part.custom)
    );
    card.check().unwrap();
    let press = rig.phone.press(&card, "c1");
    assert_eq!(rig.answer(press).await, Outcome::NotOffered);
    let written = rig.events_on_disk();
    assert!(matches!(
        &written[1],
        Event::Wait {
            answerable: false,
            ..
        }
    ));
    let how = Closed::AnsweredAtTerminal;
    let source = SourceName::Herdr;
    rig.send(SourceEvent::Ended {
        source,
        episode,
        how,
    })
    .await;
    assert_eq!(rig.closed().await.1, how);
}

#[tokio::test]
async fn an_adapters_mistake_costs_the_buttons_and_not_the_notice() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut twice = approval("ls");
    let same = choice("c1", "Allow, again", Effect::Allow, Level::Unlocked);
    twice.parts[0].choices.push(same);
    let mut none = approval("ls");
    none.parts.clear();
    let mut many = approval("ls");
    many.parts = vec![many.parts[0].clone(); 9];
    for ask in [twice, none, many] {
        let question = rig.ask(ask).await;
        question.card.check().unwrap();
        assert_eq!(question.card.body, "ls");
        assert!(question.card.parts[0].choices.is_empty());
        let press = rig.phone.press(&question.card, "c1");
        assert_eq!(rig.answer(press).await, Outcome::NotOffered);
    }
}

#[tokio::test]
async fn too_many_questions_stay_at_the_terminal_and_in_the_record() {
    let setup = Setup::default();
    let signs = Arc::clone(&setup.signs);
    let mut rig = setup.start();
    rig.snapshot().await;
    let mut held = Vec::new();
    for _ in 0..MAX_OPEN {
        held.push(rig.ask(approval("ls")).await);
    }
    let episode = rig.episode();
    let (channel, answer) = oneshot::channel();
    rig.send(asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("one too many"),
        Channel::Once(channel),
    ))
    .await;
    assert!(soon(answer).await.is_err(), "its hook must not wait");
    rig.poke().await;
    let written = rig.events_on_disk();
    let [
        ..,
        Event::Wait { question, .. },
        Event::Resolved {
            question: ended,
            by,
            ..
        },
    ] = written.as_slice()
    else {
        panic!("{:?}", written.last());
    };
    assert_eq!((question, *by), (ended, EndedBy::NoRoom));
    assert_eq!(signs.without_room(), 1);
    // One ends, and there is room again.
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: held[0].episode,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    rig.closed().await;
    rig.ask(approval("fits")).await;
}

/// Sessions that were left open after a turn hold a place each. An agent that
/// waits for permission needs one more than they do.
#[tokio::test]
async fn a_question_for_the_terminal_gives_its_place_to_one_that_can_be_answered() {
    let setup = Setup::default();
    let signs = Arc::clone(&setup.signs);
    let mut rig = setup.start();
    rig.snapshot().await;
    let mut shown = Vec::new();
    let mut held = Vec::new();
    for number in 0..MAX_OPEN {
        if number % 2 == 0 {
            held.push(rig.ask(approval("ls")).await);
            continue;
        }
        let kind = if number == 1 {
            Kind::Approval
        } else {
            Kind::Text
        };
        let ask = Ask {
            kind,
            ..approval("how shall I go on?")
        };
        let episode = rig.episode();
        let only = Channel::TerminalOnly;
        rig.send(asked(SourceName::ClaudeHook, episode, None, ask, only))
            .await;
        let OriginEvent::Asked { card, .. } = rig.event().await else {
            panic!("not asked");
        };
        shown.push(card.question);
    }
    // The ends of turns go first, the oldest of them before the others.
    let first = shown.remove(0);
    for expected in shown.into_iter().chain([first]) {
        let episode = rig.episode();
        let (channel, answer) = oneshot::channel();
        held.push(Question {
            answer,
            ..held_like(&held[0], episode)
        });
        let once = Channel::Once(channel);
        let ask = approval("make");
        rig.send(asked(SourceName::ClaudeHook, episode, None, ask, once))
            .await;
        assert_eq!(rig.closed().await, (expected, Closed::Expired, None));
        assert!(matches!(rig.event().await, OriginEvent::Asked { .. }));
    }
    assert_eq!(signs.without_room(), u64::try_from(MAX_OPEN / 2).unwrap());
    let written = rig.events_on_disk();
    let gave_way = |event: &&Event| {
        matches!(
            event,
            Event::Resolved {
                by: EndedBy::NoRoom,
                ..
            }
        )
    };
    assert_eq!(written.iter().filter(gave_way).count(), MAX_OPEN / 2);
    // None that can be answered does.
    let episode = rig.episode();
    let (channel, answer) = oneshot::channel();
    let once = Channel::Once(channel);
    rig.send(asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("x"),
        once,
    ))
    .await;
    assert!(soon(answer).await.is_err());
    for question in &mut held {
        assert!(
            question
                .answer
                .try_recv()
                .is_err_and(|error| error == oneshot::error::TryRecvError::Empty)
        );
    }
}

/// The same card under another number, for a list.
fn held_like(question: &Question, episode: Episode) -> Question {
    Question {
        card: question.card.clone(),
        episode,
        answer: oneshot::channel().1,
    }
}
