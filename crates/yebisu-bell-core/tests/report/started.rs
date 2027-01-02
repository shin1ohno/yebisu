//! Allowed calls that outlast the hand-over: `started`, and what the agent said
//! about them later.

use super::book::{Book, PHONE, question, request};
use serde_json::{Value, json};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    record::{EndedBy, Event, Handed, Proof},
    report::{Broken, Ended, Report, Span, text},
};

/// Asked at 0, allowed after 5 s, seen running 50 ms later, but the lines about
/// that are a second late. `proof` came when the call had ended.
fn long_call(proof: Option<Proof>) -> Book {
    let mut book = Book::hub();
    let seen_ms = book.wall(5_050);
    book.wait(0, 1)
        .answer(5_000, 4_900, 1, 5, PHONE, "notice")
        .commit(5_000, 1, 5, PHONE)
        .hand(6_000, 1, 5, Handed::Started)
        .decide(6_000, 1, 5, PHONE, Outcome::Started)
        .end(6_000, 1, EndedBy::Device, Closed::Answered)
        .event(
            6_000,
            Event::Resumed {
                question: question(1),
                seen_ms,
            },
        );
    if let Some(result) = proof {
        book.event(
            300_000,
            Event::Proved {
                question: question(1),
                request: request(5),
                result,
            },
        );
    }
    book
}

/// Applied, begun without a name, lost.
fn counts(report: &Report) -> (u32, u32, u32) {
    let answers = &report.totals.answers;
    assert_eq!((answers.unknown, answers.unfinished), (0, 0));
    (answers.applied, answers.started, answers.lost)
}

#[test]
fn a_long_call_counts_as_applied_once_the_agent_has_said_so() {
    let book = long_call(Some(Proof::Applied));
    let report = book.report();
    assert_eq!(counts(&report), (1, 0, 0));
    let row = book.row(1);
    assert_eq!(row.outcome, Some(Outcome::Started));
    assert_eq!(
        (row.handed, row.proved),
        (Some(Handed::Started), Some(Proof::Applied))
    );
    // When the agent was seen, not when the line was written.
    assert_eq!(row.resumed, Some(Span::exact(5_050)));
    assert_eq!(report.totals.wait_to_resume.median_ms, Some(5_050));
    assert_eq!(report.totals.answers.surfaces[0].name, "notice");
    assert_eq!(row.ended.unwrap().by, Ended::Device);
    assert!(report.audit.found.is_empty());
    assert!(text(&report).contains("started, applied"));
}

#[test]
fn a_long_call_that_somebody_else_allowed_counts_as_lost() {
    let book = long_call(Some(Proof::Lost));
    let report = book.report();
    assert_eq!(counts(&report), (0, 0, 1));
    assert_eq!(report.totals.press_to_resume.measured, 0);
    let row = book.row(1);
    assert_eq!((row.resumed, row.proved), (None, Some(Proof::Lost)));
    assert_eq!(row.ended.unwrap().by, Ended::Terminal);
    assert_eq!(report.totals.answers.surfaces[0].name, "terminal");
}

#[test]
fn a_long_call_without_a_name_is_neither() {
    let book = long_call(None);
    let report = book.report();
    assert_eq!(counts(&report), (0, 1, 0));
    // Nothing proves that the device was the one, so no time counts for it.
    assert_eq!(report.totals.press_to_resume.measured, 0);
    assert!(report.totals.answers.surfaces.is_empty());
    let row = book.row(1);
    assert_eq!(row.resumed, Some(Span::exact(5_050)));
    assert_eq!(row.ended.unwrap().by, Ended::Device);
}

#[test]
fn a_proof_of_another_press_says_nothing() {
    let mut book = long_call(None);
    book.event(
        9_000,
        Event::Proved {
            question: question(1),
            request: request(6),
            result: Proof::Lost,
        },
    );
    assert_eq!(counts(&book.report()), (0, 1, 0));
}

#[test]
fn a_proof_changes_only_a_started_answer() {
    let mut book = Book::hub();
    book.wait(0, 1)
        .answer(5_000, 4_900, 1, 5, PHONE, "notice")
        .applied(5_000, 1, 5, PHONE)
        .event(
            9_000,
            Event::Proved {
                question: question(1),
                request: request(5),
                result: Proof::Lost,
            },
        );
    assert_eq!(counts(&book.report()), (1, 0, 0));
}

#[test]
fn started_after_the_end_is_a_wrong_answer() {
    let mut book = Book::hub();
    book.wait(0, 1)
        .answer(5_000, 4_900, 1, 5, PHONE, "notice")
        .commit(5_000, 1, 5, PHONE)
        .end(5_001, 1, EndedBy::AgentGone, Closed::Withdrawn)
        .hand(5_010, 1, 5, Handed::Started);
    let audit = book.report().audit;
    assert_eq!(audit.found.len(), 1);
    assert_eq!(audit.found[0].broken, Broken::AfterEnd);
    assert!(audit.found[0].certain);
}

#[test]
fn started_without_a_commit_is_a_wrong_answer() {
    let mut book = Book::hub();
    book.wait(0, 1)
        .answer(5_000, 4_900, 1, 5, PHONE, "notice")
        .decide(5_010, 1, 5, PHONE, Outcome::Started);
    let audit = book.report().audit;
    assert_eq!(audit.found[0].broken, Broken::AppliedWithoutCommit);
}

#[test]
fn the_lines_look_like_the_contract() {
    let book = long_call(Some(Proof::Applied));
    let lines: Vec<Value> = book
        .file()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let find = |event: &str| lines.iter().find(|line| line["event"] == event).unwrap();
    assert_eq!(find("handed_over")["result"], "started");
    assert_eq!(
        find("answer_decided")["outcome"],
        json!({"result": "started"})
    );
    let proved = find("proved");
    assert_eq!(proved["result"], "applied");
    assert_eq!(proved["request"], request(5).to_string());
    assert_eq!(find("resumed")["seen_ms"], book.wall(5_050));
}
