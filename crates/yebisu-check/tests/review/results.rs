//! Whether every item of a section got its result.
use super::story::{Story, Want, event, story, table};
use serde_json::json;
use yebisu_check::{
    event::Event,
    result::{Environment, Status, items},
    review::scope,
};

/// The items of `record` on the iPad.
fn about(record: &str) -> Vec<&'static str> {
    let all = scope::all().unwrap_or_else(|error| panic!("{error}"));
    let scope = all
        .get(record)
        .unwrap_or_else(|| panic!("no scope {record}"));
    scope.ipad.iter().map(String::as_str).collect()
}

fn set(mut story: Story, status: Status, why: &str) -> Story {
    let kept = story.kept();
    kept.claims[0].status = status;
    kept.claims[0].why = why.into();
    kept.items = items(&kept.claims);
    story
}

const COMPLETE: &str = "results_complete:dc-p3/8.5";
const DECIDED: &str = "results_decided:dc-p3/8.5";

#[test]
fn every_item_has_a_dated_result_from_a_device() {
    let all = about("dc-p3/8.5");
    assert_eq!(all.len(), 2, "{all:?}");
    let done = |status| story(&all).ends(status);
    let on = |change: fn(&mut yebisu_check::result::Kept)| {
        let mut story = done(Status::Pass);
        change(story.kept());
        story
    };
    table(
        COMPLETE,
        vec![
            (
                "passed",
                Want::Good,
                "2 items: 2 passed",
                done(Status::Pass),
            ),
            (
                "failed, with a reason",
                Want::Good,
                "2 failed",
                done(Status::Fail),
            ),
            (
                "not seen is a result",
                Want::Good,
                "2 not observed",
                done(Status::NotObserved),
            ),
            (
                "not possible, with a reason",
                Want::Good,
                "2 not possible",
                done(Status::NotPossible),
            ),
            (
                "failed for no reason",
                Want::Bad,
                "no reason",
                set(done(Status::Fail), Status::Fail, ""),
            ),
            (
                "not possible for no reason",
                Want::Bad,
                "no reason",
                set(done(Status::Fail), Status::NotPossible, ""),
            ),
            (
                "one is missing",
                Want::Open,
                "1 have no result yet",
                on(|kept| {
                    kept.items.pop();
                }),
            ),
            (
                "one is asked by nobody",
                Want::Open,
                "1 are asked by no gesture",
                story(&all[..1]).ends(Status::Pass),
            ),
            (
                "none is asked",
                Want::Open,
                "asks for none",
                story(&["x/1.1"]).ends(Status::Pass),
            ),
            (
                "a Simulator",
                Want::Bad,
                "a Simulator say nothing",
                on(|kept| kept.build.environment = Environment::Simulator),
            ),
            (
                "a host test",
                Want::Bad,
                "a host test say nothing",
                on(|kept| kept.build.environment = Environment::HostTest),
            ),
            (
                "no date",
                Want::Bad,
                "no date",
                on(|kept| kept.started.clear()),
            ),
            (
                "no build",
                Want::Bad,
                "do not name",
                on(|kept| kept.build.commit.clear()),
            ),
            ("no file", Want::Open, "no results yet", {
                let mut one = done(Status::Pass);
                one.results = None;
                one
            }),
        ],
    );
}

/// "Not observed" is no actual result.
#[test]
fn an_actual_result_is_a_pass_or_a_failure() {
    let all = about("dc-p3/8.5");
    let done = |status| story(&all).ends(status);
    table(
        DECIDED,
        vec![
            ("passed", Want::Good, "2 passed", done(Status::Pass)),
            ("failed", Want::Good, "2 failed", done(Status::Fail)),
            (
                "not seen",
                Want::Open,
                "2 are neither",
                done(Status::NotObserved),
            ),
            (
                "not possible",
                Want::Open,
                "2 are neither",
                done(Status::NotPossible),
            ),
        ],
    );
}

/// The gesture that asks has no result of its own yet, and waits for none.
#[test]
fn what_the_asking_gesture_settles_is_left_out() {
    let all = about("dc-p3/8.5");
    let mut story = story(&all[..1]);
    story.catalog["gestures"][1]["claims"][0]["items"] = json!([all[1]]);
    table(
        COMPLETE,
        vec![("its own", Want::Good, "1 items", story.ends(Status::Pass))],
    );
}

#[test]
fn the_whole_session_has_its_results() {
    let name = "results_complete:dc-p0p1/p1.16";
    table(
        name,
        vec![
            (
                "all",
                Want::Good,
                "1 items: 1 passed, 0 failed",
                story(&["x/1.1"]).ends(Status::Pass),
            ),
            ("one is missing", Want::Open, "no result yet", {
                let mut one = story(&["x/1.1"]).ends(Status::Pass);
                one.kept().items.clear();
                one
            }),
        ],
    );
}

/// dc-157 writes each result before the next step, and a failure has a picture.
#[test]
fn a_result_comes_before_the_next_gesture() {
    let name = "results_complete:dc-157/pre.1";
    let all = about("dc-157/pre.1");
    let done = |status| story(&all).ends(status);
    let picture = |mut story: Story, before_the_end: bool| {
        let end = story.events.len() - usize::from(before_the_end);
        let taken = json!({"k": "picture", "by": "system"});
        story.events.insert(end, event(taken));
        story
    };
    table(
        name,
        vec![
            ("in order", Want::Good, "passed", done(Status::Pass)),
            ("written later", Want::Bad, "before one had its result", {
                let mut one = done(Status::Pass);
                one.kept().claims[0].ms = 100_000;
                one
            }),
            (
                "the next one's events",
                Want::Bad,
                "before one had its result",
                {
                    let mut one = done(Status::Pass);
                    one.kept().claims[0].events.1 += 1;
                    one
                },
            ),
            (
                "a failure without a picture",
                Want::Bad,
                "no picture",
                done(Status::Fail),
            ),
            (
                "a failure with its picture",
                Want::Good,
                "failed",
                picture(done(Status::Fail), true),
            ),
            (
                "a picture of the next gesture",
                Want::Bad,
                "no picture",
                picture(done(Status::Fail), false),
            ),
        ],
    );
}

/// What a missing network or a missing machine left open says so.
#[test]
fn what_was_not_available_has_its_reason() {
    let name = "results_complete:dc-p11-154/154-8.2";
    let all = about("dc-p11-154/154-8.2");
    let done = || story(&all).ends(Status::NotObserved);
    table(
        name,
        vec![
            ("a reason", Want::Good, "not observed", done()),
            (
                "none",
                Want::Bad,
                "no reason",
                set(done(), Status::NotObserved, ""),
            ),
        ],
    );
}

/// A menu that iPadOS did not end in the one way the items are about.
#[test]
fn what_could_not_be_produced_is_not_passed() {
    let name = "results_complete:dc-152-p15/12.8";
    let all = about("dc-152-p15/12.8");
    assert_eq!(all.len(), 3, "{all:?}");
    let menu =
        json!({"k": "menu", "name": "edit", "items": [], "ended": "switch_left_no_responder"});
    let done = |status| story(&all).ends(status);
    let produced = |status| {
        let mut one = story(&all);
        one.events.push(event(menu.clone()));
        one.ends(status)
    };
    table(
        name,
        vec![
            (
                "not seen",
                Want::Good,
                "3 not observed",
                done(Status::NotObserved),
            ),
            (
                "passed although it never came",
                Want::Bad,
                "passed without",
                done(Status::Pass),
            ),
            ("it came", Want::Good, "3 passed", produced(Status::Pass)),
            (
                "it came and failed",
                Want::Good,
                "3 failed",
                produced(Status::Fail),
            ),
        ],
    );
    assert!(matches!(event(menu), Event::Menu { .. }));
}
