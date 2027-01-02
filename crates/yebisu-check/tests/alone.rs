//! Gestures the app does alone: they end by themselves, with whatever was
//! found, and what was measured goes into the result.
use serde_json::{Value, json};
use yebisu_check::{
    catalog::{Catalog, Program},
    event::{Event, Placement, Rect},
    result::{ClaimResult, Status, items},
    session::{Session, Standing},
};

fn catalog(alone: bool, checks: &[Value]) -> yebisu_check::Result<Catalog> {
    let claims = checks.iter().enumerate().map(|(number, check)| {
        json!({"items": [format!("a/{number}")], "say": "x", "source": "auto", "checks": [check]})
    });
    let gesture = json!({"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 20,
        "alone": alone, "claims": claims.collect::<Vec<_>>()});
    let next = json!({"id": "next", "stage": "s", "title": "n", "steps": ["x"], "seconds": 5,
        "claims": [{"items": ["n/1"], "say": "x", "source": "hand",
            "checks": [{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]}]});
    let text = json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [gesture, next]});
    Catalog::parse(&text.to_string())
}

fn session(alone: bool, checks: &[Value]) -> Session {
    Session::new(
        catalog(alone, checks).unwrap_or_else(|error| panic!("{error}")),
        0,
    )
}

fn auto(name: &str, ok: bool, open: bool) -> Event {
    Event::Auto {
        name: name.into(),
        ok,
        detail: format!("found {name}"),
        open,
    }
}

fn named(name: &str) -> Value {
    json!({"check": "auto", "name": name})
}

fn statuses(session: &Session) -> Vec<Status> {
    session.results().iter().map(|claim| claim.status).collect()
}

#[test]
fn it_ends_by_itself_with_whatever_was_found() {
    let mut session = session(true, &[named("one"), named("two"), named("three")]);
    session.push(auto("one", true, false), 100);
    session.push(auto("two", false, false), 110);
    assert!(!session.tick(5000), "one check has not answered");
    session.push(auto("three", false, true), 6000);
    assert_eq!(session.standing(), Standing::Failed);
    assert!(session.tick(6001), "every check has its answer");
    assert_eq!(
        statuses(&session),
        [Status::Pass, Status::Fail, Status::NotObserved],
        "nothing to judge is no failure and no pass"
    );
    let [passed, failed, open] = session.results() else {
        panic!("three claims")
    };
    let note = |claim: &ClaimResult| claim.notes.first().map(|note| note.value.clone());
    assert_eq!(note(passed), Some(json!("found one")), "what it measured");
    assert_eq!(items(session.results())[0].notes, passed.notes);
    assert!(failed.notes.is_empty() && open.notes.is_empty());
    assert_eq!(
        (failed.why.as_str(), open.why.as_str()),
        ("found two", "found three")
    );
}

/// The owner has to see that, and decides what becomes of it.
#[test]
fn a_gesture_that_is_not_alone_waits_with_its_failure() {
    let mut session = session(false, &[named("one")]);
    session.push(auto("one", false, false), 100);
    assert!(!session.tick(60_000));
    session.push(auto("one", true, false), 60_100);
    assert!(session.tick(62_000));
}

/// A check that never answers holds nobody up for longer than was planned.
#[test]
fn its_time_is_over_at_the_planned_end() {
    let mut session = session(true, &[named("one"), named("two")]);
    session.push(auto("one", true, false), 100);
    assert!(!session.tick(29_900));
    assert!(session.tick(30_000));
    assert_eq!(statuses(&session), [Status::Pass, Status::NotObserved]);
}

/// Another check may change its mind while the picture still moves.
#[test]
fn a_check_of_the_record_is_final_at_the_end_only() {
    let language = json!({"check": "is", "fact": "language", "value": "ja-JP",
        "given": {"is": "keyboard"}});
    let keyboard = |language: &str| Event::Keyboard {
        placement: Placement::Docked,
        frame: Rect::default(),
        hardware: false,
        language: Some(language.into()),
    };
    let mut one = session(true, std::slice::from_ref(&language));
    one.push(keyboard("en-US"), 100);
    assert!(!one.tick(2500), "it may still come right");
    one.push(keyboard("ja-JP"), 2600);
    assert!(one.tick(4000));
    assert_eq!(statuses(&one), [Status::Pass]);
    let mut other = session(true, &[language]);
    other.push(keyboard("en-US"), 100);
    assert!(
        !other.tick(29_000),
        "silence failed it, and its time is not over"
    );
    assert!(other.tick(30_000));
    assert_eq!(statuses(&other), [Status::Fail]);
}

#[test]
fn nothing_of_the_owners_runs_alone() {
    let refused = |change: fn(&mut Value)| {
        let mut text = serde_json::to_value(
            catalog(true, &[named("one")]).unwrap_or_else(|error| panic!("{error}")),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        change(&mut text["gestures"][0]);
        Catalog::parse(&text.to_string())
            .err()
            .map(|error| error.to_string())
    };
    assert_eq!(refused(|_| {}), None);
    let hand = refused(|gesture| {
        gesture["claims"][0]["source"] = json!("hand");
        gesture["claims"][0]["checks"] =
            json!([{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]);
    });
    assert!(hand.is_some_and(|why| why.contains("needs the owner")));
    let long = refused(|gesture| gesture["seconds"] = json!(600));
    assert!(long.is_some_and(|why| why.contains("too long")));
}

/// Each claim the app settles alone in the shipped catalog rests on every check it
/// names: with one that failed, found nothing to judge or never answered there is
/// no pass. That each check can fail is shown where it is made: `tests/review` for
/// those of the record, the `auto_*_tests` of yebisu for the others, `tests/breaks`
/// for the ones that are no check of the app.
#[test]
fn every_shipped_claim_rests_on_all_its_checks() {
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let alone = catalog.gestures.iter().filter(|gesture| gesture.alone);
    let mut claims = 0;
    for gesture in alone {
        let of = catalog.select(|one| one.id == gesture.id);
        let names = |claim: &yebisu_check::catalog::Claim| -> Vec<String> {
            let checks = claim.checks.iter().filter_map(|check| match check {
                yebisu_check::checks::Check::Auto { name } => Some(name.clone()),
                _ => None,
            });
            checks.collect()
        };
        for (number, claim) in gesture.claims.iter().enumerate() {
            claims += 1;
            let mine = names(claim);
            assert!(!mine.is_empty() || claim.checks.len() > 1 || gesture.claims.len() > 1);
            for wrong in &mine {
                for fault in ["failed", "open", "silent"] {
                    let mut session = Session::new(of.clone(), 0);
                    for name in gesture.claims.iter().flat_map(names) {
                        match fault {
                            _ if name != *wrong => session.push(auto(&name, true, false), 10),
                            "failed" => session.push(auto(&name, false, false), 10),
                            "open" => session.push(auto(&name, false, true), 10),
                            _ => continue,
                        };
                    }
                    session.close(None);
                    let status = session.results()[number].status;
                    let wanted = if fault == "failed" {
                        status == Status::Fail
                    } else {
                        status != Status::Pass
                    };
                    assert!(
                        wanted,
                        "{}: {:?} is {status:?} with {wrong} {fault}",
                        gesture.id, claim.items
                    );
                }
            }
        }
    }
    assert!(claims > 100, "{claims}");
}

/// Rule 4: silence is a failure. Nobody stands by to say that nothing came, so the
/// planned time says it.
#[test]
fn what_never_came_is_a_failure() {
    let program = Program::shipped().unwrap_or_else(|error| panic!("{error}"));
    let [hour, mac] = ["hour", "mac"].map(|id| {
        let session = program.session(id).map(|one| one.catalog.clone());
        session.unwrap_or_else(|| panic!("no session {id}"))
    });
    let status_of = |id: &str, late: u64, answered: bool| {
        // What is about the Mac is in its own session only.
        let catalog = if id == "alone.returns" { &mac } else { &hour };
        let of = catalog.select(|one| one.id == id);
        let gesture = of.gestures[0].clone();
        let mut session = Session::new(of, 0);
        for claim in gesture.claims.iter().filter(|_| answered) {
            for check in &claim.checks {
                if let yebisu_check::checks::Check::Auto { name } = check {
                    session.push(auto(name, true, false), 10);
                }
            }
        }
        let end = u64::from(gesture.seconds) * 1000 + late;
        assert_eq!(session.tick(end), late > 0, "{id}");
        if late == 0 {
            session.end();
        }
        let items = items(session.results());
        move |item: &str| {
            let found = items.iter().find(|one| one.item == item);
            found.map_or_else(|| panic!("no {item}"), |one| one.status)
        }
    };
    for (id, item) in [
        ("alone.image", "dc-log-p8/p8-5.2"),
        ("alone.key", "dc-p2/3.2"),
        ("alone.returns", "dc-panes-enter/enter-1.1"),
        ("alone.reports", "dc-r5r6/r6-4.1"),
    ] {
        assert_eq!(status_of(id, 11_000, true)(item), Status::Fail, "{item}");
        // The owner ended the session first, or the app had no answer.
        let early = status_of(id, 0, true)(item);
        assert_eq!(early, Status::NotObserved, "{item}");
    }
    // Without an image nobody saw how the app moves meanwhile.
    let image = status_of("alone.image", 11_000, true);
    assert_eq!(image("dc-log-p8/p8-5.3"), Status::NotObserved);
    let silent = status_of("alone.key", 11_000, false);
    assert_eq!(
        silent("dc-p2/3.3"),
        Status::NotObserved,
        "no check answered"
    );
}
