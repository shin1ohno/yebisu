//! Answers over a link, whatever the network and the programs do meanwhile.
//! Real processes: a hub, satellites, agents' hooks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use link_support::{Asking, Fleet, finishing, told, way::Mode, way::Way};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use yebisu_bell_core::{answer::Answer, card::Card};

/// A press on the choice that allows or denies.
fn press(fleet: &Fleet, card: &Card, choice: &str, number: u8) -> Answer {
    link_support::press(&fleet.phone, card, choice, number)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_answer_reaches_the_agent_that_asked() {
    let fleet = Fleet::new(&["mini", "studio", "laptop"]).await;
    let states = fleet.satellites.iter().chain([&fleet.hub]);
    let mut asking = Vec::new();
    for (number, site) in states.enumerate() {
        let command = format!("echo {number}");
        asking.push((
            Asking::new(&site.host.state(), &command),
            command,
            site.id(),
        ));
    }
    let mut waiting = Vec::new();
    for (number, (asking, command, host)) in asking.into_iter().enumerate() {
        let card = fleet.card(&command).await;
        assert_eq!(card.host, host);
        let (evidence, bearer) = (
            format!("/v1/questions/{}", card.question),
            &fleet.phone.token,
        );
        let evidence = fleet.phone.client.get(&evidence, bearer).await.ok();
        assert!(evidence["evidence"].as_str().unwrap().contains(&command));
        let choice = if number % 2 == 0 { "allow" } else { "deny" };
        let seed = u8::try_from(number).unwrap() + 1;
        let answer = press(&fleet, &card, choice, seed);
        let (result, taken) = tokio::join!(told(&fleet, &answer), finishing(asking));
        assert_eq!((result.as_str(), taken.is()), ("applied", Some(choice)));
        // A copy hears the same and does nothing.
        assert_eq!(fleet.phone.answer(&answer).await["result"], "applied");
        waiting.push(card);
    }
    // The hub's record alone has the way of every question.
    for card in &waiting {
        fleet.gone(card.question).await;
        for event in ["wait", "resolved"] {
            let lines = || fleet.hub.lines(event, card.question);
            http_support::eventually(event, || !lines().is_empty()).await;
            assert_eq!(lines().len(), 1, "{event}");
        }
        let wait = &fleet.hub.lines("wait", card.question)[0];
        assert_eq!(
            (&wait["host"], &wait["source"]),
            (&json!(card.host), &json!("claude_hook"))
        );
    }
    let (report, _) = fleet.hub.host.json("report");
    assert_eq!(report["questions"], 4, "{report}");
    assert_eq!(report["audit"]["wrong"], 0, "{report}");
}

/// What the way over another host adds to the time a person waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_costs_milliseconds() {
    let fleet = Fleet::new(&["mini"]).await;
    let (mut shown, mut taken) = (Vec::new(), Vec::new());
    for number in 0..20 {
        let command = format!("echo {number}-");
        let asked = Instant::now();
        let asking = Asking::new(&fleet.satellites[0].host.state(), &command);
        let card = fleet.card(&command).await;
        shown.push(asked.elapsed().as_millis());
        let answer = press(&fleet, &card, "allow", number);
        let pressed = Instant::now();
        let agent = async {
            let decided = finishing(asking).await;
            (decided, pressed.elapsed().as_millis())
        };
        let (result, (decided, after)) = tokio::join!(told(&fleet, &answer), agent);
        assert_eq!((result.as_str(), decided.is()), ("applied", Some("allow")));
        taken.push(after);
    }
    for (what, times) in [
        ("asked to shown", &mut shown),
        ("pressed to taken", &mut taken),
    ] {
        times.sort_unstable();
        eprintln!("{what}: median {} ms, longest {} ms", times[10], times[19]);
        // Generous: four cores, other tests beside it.
        assert!(times[10] < 1_000, "{what}: {times:?}");
    }
}

/// The way breaks after every possible number of pieces of an answer: before
/// it leaves, inside it, before the result, after it. Nobody is ever told
/// anything untrue.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_cut_at_any_point_of_an_answer_tells_the_truth() {
    let mut results = Vec::new();
    for halve in [false, true] {
        let mut fleet = Fleet::new(&["mini"]).await;
        // A way that breaks inside a piece needs another proxy.
        if halve {
            let way = Way::with(fleet.address, true).await;
            let config = link_support::satellite_config("mini", way.address);
            let site = &mut fleet.satellites[0];
            std::fs::write(site.host.state().join("config.toml"), config).unwrap();
            site.stop("TERM");
            site.start();
            fleet.ways[0] = way;
            fleet.connected().await;
        }
        for pieces in 0..7 {
            let command = format!("echo {pieces}");
            let asking = Asking::new(&fleet.satellites[0].host.state(), &command);
            let hook = asking.hook.pid();
            let agent = tokio::spawn(finishing(asking));
            let card = fleet.card(&command).await;
            // The lines of the question and their receipt have passed.
            tokio::time::sleep(Duration::from_millis(150)).await;
            let number = u8::try_from(pieces).unwrap() + 1 + if halve { 100 } else { 0 };
            let answer = press(&fleet, &card, "allow", number);
            fleet.ways[0].cut_after(pieces);
            let telling = told(&fleet, &answer);
            // The network is back while the person still waits, or not.
            let back = pieces % 2 == 0;
            let heal = async {
                let began = Instant::now();
                while !fleet.ways[0].is_cut() && began.elapsed() < Duration::from_secs(1) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                if back {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    fleet.ways[0].set(Mode::Open);
                }
            };
            let (result, ()) = tokio::join!(telling, heal);
            fleet.ways[0].set(Mode::Open);
            fleet.reachable(0, true).await;
            // The same press again never changes its result.
            assert_eq!(told(&fleet, &answer).await, result);
            match result.as_str() {
                "applied" => assert_eq!(agent.await.unwrap().is(), Some("allow")),
                // Then nothing may have happened, now or later, and the person
                // can still answer otherwise.
                "host_unreachable" => {
                    assert!(!agent.is_finished());
                    let second = press(&fleet, &card, "deny", number + 50);
                    assert_eq!(told(&fleet, &second).await, "applied");
                    assert_eq!(agent.await.unwrap().is(), Some("deny"));
                }
                // May have been applied. Whatever happened, it was that answer.
                "unknown" => {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    if !agent.is_finished() {
                        link_support::answer_at_terminal(hook);
                    }
                    let taken = agent.await.unwrap();
                    assert!(
                        matches!(taken.is(), None | Some("allow")),
                        "{:?}",
                        taken.is()
                    );
                }
                other => panic!("{pieces} pieces: {other}"),
            }
            fleet.gone(card.question).await;
            results.push((halve, pieces, back, result));
        }
        let handed = |line: &Value| line["event"] == "handed_over";
        let mut lines = fleet.satellites[0].host.record();
        lines.retain(handed);
        let mut questions: Vec<_> = lines
            .iter()
            .map(|line| line["question"].to_string())
            .collect();
        let all = questions.len();
        questions.sort();
        questions.dedup();
        assert_eq!(questions.len(), all, "one question, one hand-over");
    }
    eprintln!("{results:?}");
    let count = |word: &str| results.iter().filter(|(.., result)| result == word).count();
    assert!(
        count("applied") > 0 && count("applied") < results.len(),
        "{results:?}"
    );
}

/// A network that stands still tells nobody. The hub notices within 15 seconds,
/// and an answer that comes through later is not applied: its person has long
/// been told that nothing is known.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_link_is_known_as_dead_and_its_late_answer_does_nothing() {
    let fleet = Fleet::new(&["mini"]).await;
    let mut asking = Asking::new(&fleet.satellites[0].host.state(), "echo late");
    let card = fleet.card("echo late").await;
    fleet.ways[0].set(Mode::Frozen);
    let began = Instant::now();
    let answer = press(&fleet, &card, "allow", 1);
    let (result, took) = tokio::join!(told(&fleet, &answer), fleet.reachable(0, false));
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert!(began.elapsed() < Duration::from_secs(25));
    // The phone waits 20 seconds at the hub and then may ask again.
    assert!(
        ["unknown", "undecided"].contains(&result.as_str()),
        "{result}"
    );
    let hub = fleet.satellites[0].status()["hub"].clone();
    assert_eq!(hub["state"], "down", "the satellite knows it too: {hub}");
    // Nothing is queued: now an answer is refused at once.
    let second = press(&fleet, &card, "deny", 2);
    let asked = Instant::now();
    assert_eq!(told(&fleet, &second).await, "host_unreachable");
    assert!(asked.elapsed() < Duration::from_secs(2));

    fleet.ways[0].set(Mode::Open);
    fleet.reachable(0, true).await;
    assert_eq!(told(&fleet, &answer).await, "unknown");
    assert_eq!(told(&fleet, &second).await, "host_unreachable");
    assert!(asking.waits(), "neither answer was applied");
    let third = press(&fleet, &card, "deny", 3);
    let (result, taken) = tokio::join!(told(&fleet, &third), finishing(asking));
    assert_eq!((result.as_str(), taken.is()), ("applied", Some("deny")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_outlives_its_hub() {
    let mut fleet = Fleet::new(&["mini"]).await;
    let first = Asking::new(&fleet.satellites[0].host.state(), "echo first");
    let done = fleet.card("echo first").await;
    let answer = press(&fleet, &done, "deny", 1);
    let (result, _taken) = tokio::join!(told(&fleet, &answer), finishing(first));
    assert_eq!(result, "applied");
    let asking = Asking::new(&fleet.satellites[0].host.state(), "echo second");
    let card = fleet.card("echo second").await;

    for signal in ["TERM", "KILL"] {
        fleet.hub.stop(signal);
        let late = Asking::new(&fleet.satellites[0].host.state(), &format!("echo {signal}"));
        fleet.hub.start();
        fleet.phone.sign_in().await;
        let began = Instant::now();
        fleet.connected().await;
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(fleet.card("echo second").await, card, "the same question");
        // One that was asked while the hub was away is there too.
        let while_away = fleet.card(&format!("echo {signal}")).await;
        let answer = press(&fleet, &while_away, "deny", signal.as_bytes()[0]);
        let (result, taken) = tokio::join!(told(&fleet, &answer), finishing(late));
        assert_eq!((result.as_str(), taken.is()), ("applied", Some("deny")));
        let lines = || fleet.hub.lines("wait", while_away.question);
        http_support::eventually("its line at the hub", || !lines().is_empty()).await;
    }
    // What was decided before is remembered.
    assert_eq!(told(&fleet, &answer).await, "applied");
    let answer = press(&fleet, &card, "allow", 9);
    let (result, taken) = tokio::join!(told(&fleet, &answer), finishing(asking));
    assert_eq!((result.as_str(), taken.is()), ("applied", Some("allow")));

    let resolved = || fleet.hub.lines("resolved", card.question);
    http_support::eventually("the end at the hub", || !resolved().is_empty()).await;
    for event in ["wait", "resolved"] {
        assert_eq!(fleet.hub.lines(event, card.question).len(), 1, "{event}");
    }
    let (report, _) = fleet.hub.host.json("report");
    assert_eq!(
        (&report["questions"], &report["audit"]["wrong"]),
        (&json!(4), &json!(0)),
        "{report}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_ends_with_the_run_of_its_satellite() {
    let mut fleet = Fleet::new(&["mini"]).await;
    for (number, signal) in [(1, "TERM"), (2, "KILL")] {
        let command = format!("echo {signal}");
        let asking = Asking::new(&fleet.satellites[0].host.state(), &command);
        let card = fleet.card(&command).await;
        fleet.satellites[0].stop(signal);
        assert_eq!(
            finishing(asking).await.is(),
            None,
            "it stays at the terminal"
        );
        let answer = press(&fleet, &card, "allow", number);
        if signal == "KILL" {
            // Nobody has said how it ended, so it is still shown.
            fleet
                .until("the link to be down", |state| {
                    state["hosts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|host| host["reachable"] == false)
                })
                .await;
            let state = fleet.phone.state().await;
            assert_eq!(state["cards"][0]["question"], json!(card.question));
            assert_eq!(told(&fleet, &answer).await, "host_unreachable");
        }
        fleet.satellites[0].start();
        fleet.connected().await;
        fleet.gone(card.question).await;
        let again = press(&fleet, &card, "allow", number + 10);
        let result = told(&fleet, &again).await;
        assert!(
            ["withdrawn", "unknown_question"].contains(&result.as_str()),
            "{result}"
        );
        let resolved = || fleet.hub.lines("resolved", card.question);
        http_support::eventually("the end at the hub", || !resolved().is_empty()).await;
        assert_eq!(resolved()[0]["by"], "agent_gone");
    }
}
