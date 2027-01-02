//! The checks of the app alone that read the session back: each passes on an
//! ordinary session, fails on the fault it is there for, and stays open while
//! there is nothing to judge.
mod gestures;
mod place;
mod results;
mod runs;
mod story;
mod told;
use story::{Want, story, table};
use yebisu_check::{result::Status, review::knows};

#[test]
fn a_name_that_says_nothing_is_refused() {
    for good in [
        "kind:dc-linkhold/D1.,dc-linkhold/D2.",
        "arranged:link=h1+frame=h1+tabs=h1:3+mark=h1/t1+did=h1:shell cat+agent=h1:p1:working",
        "delays:h1b/p1=10",
        "host_prefix:h2=ctrl-a",
        "host_hello:h1",
        "key_row:pager",
        "results_complete:dc-p4/12.1",
        "kept:version",
        "image_sent:2600x2600",
        "quiet:h1,h2",
        "reports_follow:h1",
    ] {
        assert_eq!(knows(good), Some(Ok(())), "{good}");
    }
    for bad in [
        "kind:",
        "kind:dc-linkhold",
        "arranged:link=work",
        "arranged:drawn",
        "arranged:tabs=h1:0",
        "delays:h1/p1=0",
        "host_prefix:h2",
        "host_hello:saved",
        "key_row:mirror",
        "results_complete:dc-p4/4.3",
        "kept:owner",
        "image_sent:0x5",
        "quiet:h1,saved",
        "reports_follow:",
    ] {
        assert!(matches!(knows(bad), Some(Err(_))), "{bad}");
    }
    assert_eq!(knows("log"), None);
    assert_eq!(knows("no_such:x/1"), None);
}

/// Nobody did it, nobody asks for it, or nobody finished it: no pass, and no
/// failure either.
#[test]
fn what_nobody_did_stays_open() {
    let rows = [
        "commit",
        "composed",
        "empty_start",
        "hold_kind",
        "hold_size",
        "keyboard",
        "kind",
        "language",
        "only_practice",
        "copies",
        "destinations",
        "devices",
        "only_prepared",
        "prefix",
        "protocol",
        "receipts",
        "report_all",
        "restored",
        "sdk",
        "settings",
        "started",
        "date",
        "herdr2",
        "model",
        "reports_on",
        "settings_state",
        "system",
        "trip_kind",
        "trip_links",
        "trip_log",
        "trip_phases",
        "trip_policy",
        "trip_times",
        "whole_to",
    ];
    for row in rows {
        let name = format!("{row}:x/1.");
        let begun = story(&["x/1.1"]);
        let unfinished = {
            let mut one = begun.clone().ends(Status::Pass);
            one.results = None;
            one
        };
        table(
            &name,
            vec![
                (
                    "another item",
                    Want::Open,
                    "no gesture asks",
                    story(&["x/2.1"]).ends(Status::Pass),
                ),
                ("not finished", Want::Open, "was done", unfinished),
                (
                    "not possible",
                    Want::Open,
                    "was done",
                    begun.clone().ends(Status::NotPossible),
                ),
                (
                    "not observed",
                    Want::Open,
                    "was done",
                    begun.ends(Status::NotObserved),
                ),
            ],
        );
    }
}

/// A gesture of the app alone settles items of the same step and is no run of it.
#[test]
fn what_the_app_does_alone_is_no_run_of_a_step() {
    let mut story = story(&["x/1.1"]).ends(Status::Pass);
    let check = serde_json::json!([{"check": "auto", "name": "x"}]);
    story.catalog["gestures"][0]["claims"][0]["source"] = "auto".into();
    story.catalog["gestures"][0]["claims"][0]["checks"] = check;
    table(
        "kind:x/1.",
        vec![("alone", Want::Open, "no gesture asks", story)],
    );
}
