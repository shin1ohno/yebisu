#![allow(clippy::unwrap_used, clippy::expect_used)]
//! What a hub gets from an origin beside answers: events in order, agents,
//! evidence, and terminals that cannot hold anything up.

mod origin_support;

use origin_support::{
    FakeTerminals, HOUR, Rig, Setup, approval, asked, events, is_missing, pane, soon, take,
};
use std::{path::PathBuf, time::Duration};
use yebisu_bell::{
    Error,
    origin::{Input, OriginEvent, task::Limits, terminal::Place},
    source::{AgentKey, Channel, Observed, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    ask::MAX_EVIDENCE,
    desk::{Closed, HandOver, Outcome},
    fleet::{Agent, AgentState},
    framed::sha256,
    record::Event,
    trust::Level,
};

fn seen(key: AgentKey, state: AgentState, terminal: bool) -> Observed {
    Observed {
        key,
        name: "claude".to_owned(),
        place: "yebisu".to_owned(),
        state,
        terminal,
    }
}

impl Rig {
    async fn observe(&self, source: SourceName, agents: Vec<Observed>) {
        self.send(SourceEvent::Agents { source, agents }).await;
    }

    /// The next list of agents, past other events.
    async fn agents(&mut self) -> Vec<Agent> {
        loop {
            if let OriginEvent::Agents(agents) = self.any_event().await {
                return agents;
            }
        }
    }
}

#[tokio::test]
async fn a_question_and_its_terminal_are_one_agent() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let key = pane("w1:p2");
    let working = vec![seen(key.clone(), AgentState::Working, true)];
    rig.observe(SourceName::Herdr, working.clone()).await;
    let agents = rig.agents().await;
    assert_eq!(agents.len(), 1);
    let id = agents[0].id.clone();
    assert_eq!(
        (agents[0].state, agents[0].questions.len()),
        (AgentState::Working, 0)
    );

    let mut question = rig
        .ask_from(SourceName::ClaudeHook, Some(key), approval("ls"))
        .await;
    let agents = rig.agents().await;
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].id, id);
    assert_eq!(agents[0].state, AgentState::Waiting);
    assert_eq!(agents[0].questions, [question.card.question]);
    assert!(agents[0].terminal);

    // The same list again is no news.
    rig.observe(SourceName::Herdr, working).await;
    let press = rig.phone.press(&question.card, "c1");
    tokio::join!(rig.answer(press), take(&mut question, HandOver::Applied));
    assert!(matches!(rig.any_event().await, OriginEvent::Closed { .. }));
    let agents = rig.agents().await;
    assert_eq!(
        (agents[0].state, agents[0].questions.len()),
        (AgentState::Working, 0)
    );
}

#[tokio::test]
async fn a_hub_that_falls_behind_gets_the_newest_state() {
    let limits = Limits {
        events: 2,
        ..Limits::default()
    };
    let mut rig = Setup {
        limits,
        ..Setup::default()
    }
    .start();
    let mut held = Vec::new();
    // Nobody reads: the first snapshot and one event fill the queue.
    for number in 0..6 {
        let episode = rig.episode();
        let (channel, answer) = tokio::sync::oneshot::channel();
        rig.send(asked(
            SourceName::Codex,
            episode,
            None,
            approval(&format!("command {number}")),
            Channel::Once(channel),
        ))
        .await;
        held.push((episode, answer));
    }
    rig.send(SourceEvent::Ended {
        source: SourceName::Codex,
        episode: held[1].0,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    // Everything above is still handled, without waiting for the hub.
    rig.poke().await;
    while rig.events_on_disk().len() < 8 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (cards, _) = rig.snapshot().await;
    assert!(cards.is_empty());
    assert!(
        matches!(rig.event().await, OriginEvent::Asked { card, .. } if card.body == "command 0")
    );
    let (cards, agents) = rig.snapshot().await;
    let bodies: Vec<&str> = cards.iter().map(|card| card.body.as_str()).collect();
    let expected = [0, 2, 3, 4, 5].map(|number| format!("command {number}"));
    assert_eq!(bodies, expected, "oldest first, and without the ended one");
    assert_eq!(agents.len(), 5);
    // From here on events follow the snapshot again.
    rig.send(SourceEvent::Ended {
        source: SourceName::Codex,
        episode: held[2].0,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    assert_eq!(rig.closed().await.0, cards[1].question);
}

#[tokio::test]
async fn evidence_outlives_its_question_for_ten_minutes() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut ask = approval("cat <<EOF ...");
    ask.evidence = "行1\r\n\u{202e}行2".to_owned();
    let question = rig.ask(ask).await;
    let id = question.card.question;
    let evidence = rig.origin.evidence(id).await.unwrap();
    assert_eq!(evidence, "行1\n\u{fffd}行2");
    assert_eq!(
        question.card.evidence.as_bytes(),
        &sha256(evidence.as_bytes())
    );
    rig.send(SourceEvent::Ended {
        source: SourceName::ClaudeHook,
        episode: question.episode,
        how: Closed::AnsweredAtTerminal,
    })
    .await;
    rig.closed().await;
    rig.clock.advance(10 * 60 * 1_000 - 1);
    rig.poke().await;
    assert_eq!(rig.origin.evidence(id).await.unwrap(), evidence);
    rig.clock.advance(1);
    rig.poke().await;
    assert!(is_missing(&rig.origin.evidence(id).await));
}

#[tokio::test]
async fn cut_evidence_needs_presence_to_allow() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let mut ask = approval("a long script");
    ask.evidence = "x".repeat(MAX_EVIDENCE + 1);
    let question = rig.ask(ask).await;
    let choices = &question.card.parts[0].choices;
    assert_eq!(choices[0].need, Level::Presence);
    assert_eq!(choices[1].need, Level::Locked);
    let evidence = rig.origin.evidence(question.card.question).await.unwrap();
    assert!(evidence.len() <= MAX_EVIDENCE);
    assert_eq!(
        question.card.evidence.as_bytes(),
        &sha256(evidence.as_bytes())
    );
}

#[tokio::test]
async fn changes_come_from_the_folder_of_the_question() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let source = SourceName::ClaudeHook;
    let key = AgentKey::Session("s1".to_owned());
    let known = rig.ask_from(source, Some(key.clone()), approval("a")).await;
    let folder = PathBuf::from("/home/me/yebisu");
    for folder in [folder.clone(), "relative".into(), "/x".repeat(4_000).into()] {
        rig.send(SourceEvent::Folder {
            source,
            episode: known.episode,
            folder,
        })
        .await;
    }
    rig.poke().await;
    let changes = rig.origin.changes(known.card.question).await.unwrap();
    assert_eq!(changes.base, "main");
    let expected = Place {
        agent: Some(key),
        folder: Some(folder),
    };
    assert_eq!(rig.terminals.asked.lock().unwrap().as_slice(), [expected]);

    let nowhere = rig.ask(approval("b")).await;
    let result = rig.origin.changes(nowhere.card.question).await;
    assert!(matches!(result, Err(Error::Unsupported(_))));
    let unknown = yebisu_bell_core::id::QuestionId::from_bytes([3; 16]);
    assert!(is_missing(&rig.origin.changes(unknown).await));
}

#[tokio::test]
async fn a_terminal_is_opened_by_the_identifier_of_its_agent() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    let shown = vec![
        seen(pane("w1:p1"), AgentState::Working, true),
        seen(pane("w1:p2"), AgentState::Idle, false),
    ];
    rig.observe(SourceName::Herdr, shown).await;
    let agents = rig.agents().await;
    let (open, closed) = (agents[0].id.clone(), agents[1].id.clone());
    let screen = rig.origin.screen(open.clone(), Some(4), 0).await.unwrap();
    assert_eq!(screen.rev, 5);
    let refused = rig.origin.screen(closed.clone(), None, 0).await;
    assert!(matches!(refused, Err(Error::Unsupported(_))));
    assert!(is_missing(
        &rig.origin.screen("w1:p1".to_owned(), None, 0).await
    ));
    let keys = |keys: &[&str]| Input::Keys(keys.iter().map(|&key| key.to_owned()).collect());
    let refused = rig.origin.input(rig.phone.id, closed, keys(&["y"])).await;
    assert!(matches!(refused, Err(Error::Unsupported(_))));

    // Presses arrive in their order, however quickly they come.
    let mut typing = Vec::new();
    for number in 0..40 {
        let request = rig
            .origin
            .input(rig.phone.id, open.clone(), Input::Text(number.to_string()));
        typing.push(Box::pin(request));
    }
    for request in &mut typing {
        // The first poll sends the request.
        let _ = tokio::time::timeout(Duration::ZERO, request).await;
    }
    while rig.terminals.typed.lock().unwrap().len() < 40 {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let typed: Vec<Input> = rig
        .terminals
        .typed
        .lock()
        .unwrap()
        .iter()
        .map(|(_, input)| input.clone())
        .collect();
    let expected: Vec<Input> = (0..40)
        .map(|number| Input::Text(number.to_string()))
        .collect();
    assert_eq!(typed, expected);

    for bad in [
        keys(&[]),
        keys(&[""]),
        keys(&["x".repeat(33).as_str()]),
        keys(&["a"; 65]),
        keys(&["\u{1b}"]),
        Input::Text(String::new()),
        Input::Text("\u{1b}[2J".to_owned()),
        Input::Text("x".repeat(4_097)),
    ] {
        let refused = rig
            .origin
            .input(rig.phone.id, open.clone(), bad.clone())
            .await;
        assert!(matches!(refused, Err(Error::Unsupported(_))), "{bad:?}");
    }
    assert_eq!(rig.terminals.typed.lock().unwrap().len(), 40);
}

#[tokio::test]
async fn a_stuck_terminal_delays_no_answer() {
    let terminals = FakeTerminals {
        stuck: Some("stuck".to_owned()),
        ..FakeTerminals::default()
    };
    let mut rig = Setup {
        terminals,
        ..Setup::default()
    }
    .start();
    rig.snapshot().await;
    let stuck = vec![seen(pane("stuck"), AgentState::Working, true)];
    rig.observe(SourceName::Herdr, stuck).await;
    let id = rig.agents().await[0].id.clone();
    let mut polls = Vec::new();
    for _ in 0..32 {
        let (origin, id) = (rig.origin.clone(), id.clone());
        polls.push(tokio::spawn(
            async move { origin.screen(id, None, HOUR).await },
        ));
    }
    rig.poke().await;
    // One more than the limit is refused and not kept.
    let refused = loop {
        let one_more = rig.origin.screen(id.clone(), None, HOUR);
        if let Ok(result) = tokio::time::timeout(Duration::from_millis(50), one_more).await {
            break result;
        }
    };
    assert!(matches!(refused, Err(Error::Unsupported(_))));
    let mut question = rig.ask(approval("ls")).await;
    let press = rig.phone.press(&question.card, "c1");
    let (outcome, _) =
        soon(async { tokio::join!(rig.answer(press), take(&mut question, HandOver::Applied)) })
            .await;
    assert_eq!(outcome, Outcome::Applied);

    // Apps that go away give their places back.
    for poll in polls {
        poll.abort();
        let _ = poll.await;
    }
    let free = async {
        loop {
            let one = rig.origin.screen(id.clone(), None, HOUR);
            if tokio::time::timeout(Duration::from_millis(50), one)
                .await
                .is_err()
            {
                break; // It waits again instead of being refused.
            }
        }
    };
    soon(free).await;
}

/// The person at the terminal gets a head start, and the record says so.
#[tokio::test]
async fn a_question_beside_a_person_is_held_for_a_while() {
    let mut rig = Rig::start();
    rig.snapshot().await;
    for attended in [false, true] {
        let episode = rig.episode();
        let (channel, _answer) = tokio::sync::oneshot::channel();
        let channel = Channel::Once(channel);
        let mut event = asked(
            SourceName::ClaudeHook,
            episode,
            None,
            approval("ls"),
            channel,
        );
        if let SourceEvent::Asked { attended: flag, .. } = &mut event {
            *flag = attended;
        }
        rig.send(event).await;
        let OriginEvent::Asked { held_ms, .. } = rig.event().await else {
            panic!("not asked");
        };
        assert_eq!(held_ms, if attended { 20_000 } else { 0 });
    }
    let (temp, _) = rig.end().await;
    let held: Vec<u64> = events(&temp.state())
        .iter()
        .filter_map(|event| match event {
            Event::Wait { held_ms, .. } => Some(*held_ms),
            _ => None,
        })
        .collect();
    assert_eq!(held, [0, 20_000]);
}
