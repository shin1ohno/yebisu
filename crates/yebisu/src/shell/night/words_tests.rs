use super::*;
use crate::{recordings::test_support::some, shell::night::fake};
use yebisu_recall::{
    model::{Place, TerminalUid},
    report::{Evidence, NamedBy, Why, plain},
};

const ZONE: Zone = Zone::Fixed(540);
const CAUSES: [GapCause; 10] = [
    GapCause::BeforeRecording,
    GapCause::RecorderDown,
    GapCause::LinkLost,
    GapCause::CoreRestarted,
    GapCause::FellBehind,
    GapCause::StorageFull,
    GapCause::Paused,
    GapCause::HostDown,
    GapCause::Unexplained,
    GapCause::ScreensOnly,
];

/// One of every fact, and each of its wordings.
fn facts() -> Vec<Fact> {
    let tests = |ok, passed, failed| Fact::Tests {
        tool: "cargo".into(),
        ok,
        passed,
        failed,
        suites: 1,
    };
    let unwatched = |back, why, helpers: &[&str], said: &str| Fact::Unwatched {
        from: fake::at(10),
        to: fake::at(95),
        back,
        why,
        said: said.into(),
        helpers: helpers.iter().map(|name| (*name).to_owned()).collect(),
    };
    let blocked = |kind: Option<&str>, said: &str| Fact::Blocked {
        kind: kind.map(Into::into),
        said: said.into(),
    };
    let mut facts = vec![
        unwatched(true, Silence::Waited, &["a"], ""),
        unwatched(false, Silence::Failed, &["a", "b", "c"], "limit"),
        unwatched(true, Silence::Idle, &[], ""),
        unwatched(true, Silence::Hung, &[], ""),
        unwatched(true, Silence::Ended, &[], ""),
        unwatched(true, Silence::Unknown, &[], ""),
        blocked(Some("permission"), "write a file"),
        blocked(Some("question"), ""),
        blocked(Some("auth"), "sign in"),
        blocked(None, ""),
        tests(true, Some(0), None),
        tests(true, Some(9), Some(0)),
        tests(false, None, Some(3)),
        tests(false, None, None),
    ];
    facts.extend([
        Fact::Asks {
            question: "どちらにしますか".into(),
            choices: Vec::new(),
        },
        Fact::Asks {
            question: "Proceed?".into(),
            choices: vec!["Yes".into(), "No".into()],
        },
        Fact::Error { said: "E1".into() },
        Fact::Limit { said: "5 h".into() },
        Fact::Exited { code: 101 },
        Fact::Closed { code: 0 },
        Fact::Ended {
            signal: Some(9),
            reason: "killed".into(),
        },
        Fact::Ended {
            signal: None,
            reason: "server_stop".into(),
        },
        Fact::Interrupted,
        Fact::RanAgain {
            command: "just test".into(),
        },
        Fact::Build {
            tool: "cargo".into(),
            ok: true,
            errors: None,
        },
        Fact::Build {
            tool: "cargo".into(),
            ok: false,
            errors: Some(1),
        },
        Fact::Build {
            tool: "cargo".into(),
            ok: false,
            errors: None,
        },
        Fact::Commit {
            id: String::new(),
            subject: "fix".into(),
        },
        Fact::Commit {
            id: "abc1234".into(),
            subject: String::new(),
        },
        Fact::Commit {
            id: "abc1234".into(),
            subject: "fix".into(),
        },
        Fact::Commit {
            id: "abc1234..def5678".into(),
            subject: String::new(),
        },
        Fact::PullRequest {
            url: "https://example.com/1".into(),
            merged: true,
        },
        Fact::PullRequest {
            url: "https://example.com/1".into(),
            merged: false,
        },
        Fact::Said {
            text: "## **All** done with `make`".into(),
        },
        Fact::Said {
            text: "The list is sorted. …+9".into(),
        },
        Fact::SaidNotDone {
            text: "One is left".into(),
        },
        Fact::Done,
        Fact::Idle,
        Fact::Returned,
        Fact::Working {
            doing: "day 5".into(),
            progress: Some(68),
        },
        Fact::Working {
            doing: String::new(),
            progress: None,
        },
        Fact::Silent {
            since: fake::at(3),
            whole: true,
        },
        Fact::Silent {
            since: fake::at(3),
            whole: false,
        },
        Fact::Other,
    ]);
    facts
}

fn row(outcome: Outcome) -> Row {
    Row {
        outcome,
        uid: TerminalUid([1; 16]),
        task: "task".into(),
        named_by: NamedBy::Title,
        terminal: "terminal".into(),
        program: "claude".into(),
        under: None,
        from: fake::at(1),
        until: fake::at(60),
        not_before: None,
        unknown_since: None,
        commits: 0,
        pull_requests: 0,
        facts: Vec::new(),
    }
}

fn evidence(quote: &str, by: By) -> Evidence {
    Evidence {
        place: Place {
            uid: TerminalUid([1; 16]),
            at: fake::at(2),
            seq: 2,
        },
        quote: quote.into(),
        by,
    }
}

fn rendered(row: Row) -> String {
    plain::render(
        &Report {
            from: fake::FROM,
            to: fake::NOW,
            rows: vec![row],
            ..Report::default()
        },
        540,
    )
}

/// The app and the recorder's command line say the same in the same words.
#[test]
fn every_fact_is_worded_as_in_the_plain_report() {
    for one in facts() {
        let mut task = row(Outcome::Finished);
        task.facts = vec![Statement {
            fact: one.clone(),
            evidence: evidence("", By::Screen),
        }];
        // Words from long before the end are told with their time, which the app
        // shows with every fact.
        task.until = fake::at(2);
        // The app has room to say what the sign means.
        let plain = rendered(task).replace("…+9", "… 9 more");
        // A time or a quote follows only where it tells more than the words.
        let said = format!("    {}", fact(&one, ZONE));
        let whole = [format!("{said}\n"), format!("{said} (")];
        assert!(
            whole.iter().any(|said| plain.contains(said)),
            "{said:?} is not in\n{plain}"
        );
    }
}

#[test]
fn headings_and_times_are_those_of_the_plain_report() {
    for outcome in [
        Outcome::Unwatched,
        Outcome::Waits,
        Outcome::Failed,
        Outcome::Stopped,
        Outcome::Ended,
        Outcome::Finished,
        Outcome::Working,
        Outcome::Other,
    ] {
        for unknown in [false, true] {
            let mut task = row(outcome);
            task.unknown_since = unknown.then(|| fake::at(50));
            task.not_before = (outcome == Outcome::Finished).then(|| fake::at(40));
            let unknown = task.is_unknown();
            let time = when(&task, ZONE);
            let plain = rendered(task);
            let heading = format!("\n{}{}\n", heading(outcome, unknown), order(outcome));
            assert!(plain.contains(&heading), "{heading:?}\n{plain}");
            assert!(plain.contains(&format!(", {time}")), "{time:?}\n{plain}");
        }
    }
}

#[test]
fn gaps_are_worded_as_in_the_plain_report() {
    for cause in CAUSES {
        let one = Missing {
            cause,
            from: fake::at(5),
            to: fake::at(25),
            stretches: 3,
            ms: 600_000,
            lines: Some(4),
            uids: Vec::new(),
        };
        let report = Report {
            missing: vec![one.clone()],
            ..Report::default()
        };
        let (what, whose) = missing(&one, &|uid| uid.to_string(), ZONE);
        let plain = plain::render(&report, 540);
        assert!(plain.contains(why_missing(cause)), "{plain}");
        let whose = whose.unwrap_or_default();
        assert!(plain.contains(&whose), "{whose:?}\n{plain}");
        assert!(what.contains("3 gaps of 10 min in all"), "{what}");
        assert_eq!(
            gaps(&report).as_deref(),
            Some("Not everything was recorded: 3 gaps")
        );
    }
    assert_eq!(gaps(&Report::default()), None);
}

/// The try-it page words the same report in Japanese, in `web/recall/page/words.js`.
#[test]
fn the_page_has_words_for_all_of_it() {
    const PAGE: &str = include_str!("../../../../../web/recall/page/words.js");
    let name = |value: serde_json::Value| match value {
        serde_json::Value::String(name) => name,
        value => some(value["is"].as_str()).to_owned(),
    };
    let value =
        |of: serde_json::Result<serde_json::Value>| name(of.unwrap_or_else(|e| panic!("{e}")));
    for one in facts().iter().filter(|one| **one != Fact::Other) {
        let fact = value(serde_json::to_value(one));
        assert!(PAGE.contains(&format!("\n    {fact}: (")), "{fact}");
    }
    let causes = CAUSES.map(|cause| value(serde_json::to_value(cause)));
    let whys = [Why::Gone, Why::NoGit, Why::Unreadable].map(|why| value(serde_json::to_value(why)));
    let sources = [By::Status, By::Record, By::Git].map(|by| value(serde_json::to_value(by)));
    for word in causes.iter().chain(&whys).chain(&sources) {
        assert!(PAGE.contains(&format!(" {word}: \"")), "{word}");
    }
}

/// Terminals that were recorded a moment after they began are no gap to worry about.
#[test]
fn late_starts_share_a_line_and_are_no_gap() {
    for stretches in [1, 2] {
        let one = Missing {
            cause: GapCause::BeforeRecording,
            from: fake::at(5),
            to: fake::at(5),
            stretches,
            ms: 20,
            lines: None,
            uids: vec![TerminalUid([1; 16]); stretches as usize],
        };
        let (what, whose) = missing(&one, &|uid| uid.to_string(), ZONE);
        let report = Report {
            missing: vec![one],
            ..Report::default()
        };
        let plain = plain::render(&report, 540);
        assert!(plain.contains(&format!("* {what}\n")), "{what:?}\n{plain}");
        assert_eq!((whose, gaps(&report)), (None, None));
    }
}

/// What commits there are when Git does not tell them, and how a program ended.
#[test]
fn the_other_lines_of_a_task_are_those_of_the_plain_report() {
    let commit = |id: &str, subject: &str| Fact::Commit {
        id: id.into(),
        subject: subject.into(),
    };
    let made = [
        commit("c3", "three"),
        commit("", "two"),
        commit("a1", ""),
        commit("", ""),
    ];
    for all in [3, 7] {
        let mut task = row(Outcome::Finished);
        task.commits = all;
        let facts = [Fact::Done].into_iter().chain(made.clone());
        let statement = |fact| Statement {
            fact,
            evidence: evidence("", By::Screen),
        };
        task.facts = facts.map(statement).collect();
        let line = commits(&made.iter().collect::<Vec<_>>(), all).join("; ");
        let plain = rendered(task);
        assert!(
            plain.contains(&format!("    {line}\n")),
            "{line:?}\n{plain}"
        );
    }
    let ends = [
        Fact::Exited { code: 0 },
        Fact::Ended {
            signal: None,
            reason: "killed".into(),
        },
    ];
    for end in ends {
        let mut task = row(Outcome::Finished);
        let line = some(left(&end, fake::at(2), ZONE));
        task.facts = [Fact::Done, end]
            .map(|fact| Statement {
                fact,
                evidence: evidence("", By::Screen),
            })
            .into();
        let plain = rendered(task);
        assert!(
            plain.contains(&format!("    {line}\n")),
            "{line:?}\n{plain}"
        );
    }
    assert_eq!(left(&Fact::Done, fake::at(2), ZONE), None);

    let mut lead = row(Outcome::Unwatched);
    let heard = "<hc>t2 waits for you";
    lead.facts = vec![Statement {
        fact: Fact::Said { text: heard.into() },
        evidence: evidence("", By::Screen),
    }];
    let line = went_on(heard, fake::at(2), ZONE);
    let plain = rendered(lead);
    assert!(
        plain.contains(&format!("    {line}\n")),
        "{line:?}\n{plain}"
    );
}

#[test]
fn a_quote_is_not_said_twice() {
    let exited = |quote: &str, by| Statement {
        fact: Fact::Exited { code: 101 },
        evidence: evidence(quote, by),
    };
    let said = "exit code 101";
    let proof = |one: Statement| proof(said, &one, true);
    assert_eq!(proof(exited("exit code 101", By::Screen)), None);
    for (quote, by, expected) in [
        ("error: E1", By::Screen, "“error: E1”"),
        ("", By::Status, "by its own report"),
        ("", By::Record, "by the agent's own record"),
        ("", By::Git, "by Git"),
        ("❯", By::Program, "on the screen: “❯”"),
        ("❯", By::Other, "on the screen: “❯”"),
        (
            "❯",
            By::Record,
            "by the agent's own record; on the screen: “❯”",
        ),
    ] {
        assert_eq!(proof(exited(quote, by)).as_deref(), Some(expected));
    }
    // A closed block leaves out where else it stands.
    for (quote, by, expected) in [
        ("", By::Git, None),
        ("❯", By::Record, Some("on the screen: “❯”")),
        ("", By::Status, Some("by its own report")),
    ] {
        let short = super::proof(said, &exited(quote, by), false);
        assert_eq!(short.as_deref(), expected);
    }
}

/// The same facts as in the plain report need no words from the screen.
#[test]
fn a_quote_that_only_repeats_the_numbers_is_left_out() {
    for one in facts() {
        let quote = "words on the screen";
        let statement = Statement {
            fact: one.clone(),
            evidence: evidence(quote, By::Screen),
        };
        // Closing words and commits are told without the screen's.
        let apart = matches!(one, Fact::Said { .. } | Fact::Commit { .. });
        let mut task = row(Outcome::Finished);
        task.facts = vec![statement.clone()];
        let plain = rendered(task).contains(quote);
        let said = fact(&one, ZONE);
        let app = proof(&said, &statement, false).is_some();
        assert!(app == plain || apart, "{one:?}");
    }
}

#[test]
fn times_are_the_reader_s() {
    assert_eq!(fake::ZONE.clock(fake::NOW), "07:02");
    assert_eq!(ZONE.clock(fake::NOW), "16:02");
    assert_eq!(
        fake::ZONE.period(fake::FROM, fake::NOW),
        "Thu 24 Dec 23:30 to Fri 07:02 (7 h 32 min)"
    );
    assert_eq!(fake::ZONE.near(fake::at(100), fake::NOW), "01:10");
    assert_eq!(fake::ZONE.near(fake::FROM, fake::NOW), "24 Dec 23:30");
    assert_eq!(fake::ZONE.near(Moment(0), fake::NOW), "1 Jan 1970 00:00");
    // A moment no calendar has does not stop the screen.
    assert_eq!(fake::ZONE.clock(Moment(u64::MAX)), "?");
    assert_eq!(Zone::Fixed(i32::MAX).clock(fake::NOW), "?");
}

#[test]
fn text_from_a_host_cannot_act_on_the_reader() {
    assert_eq!(clean("a\u{1b}[31m\u{202e}b\nc\u{200f}\u{feff}"), "a[31mb c");
    let long = clean(&"あ".repeat(5_000));
    assert_eq!(long.chars().count(), MAX_SHOWN + 1);
    assert!(long.ends_with('…'));
    assert_eq!(sentence("exit code 1"), "Exit code 1");
    assert_eq!(sentence("空き"), "空き");
    assert_eq!(sentence(""), "");
}

#[test]
fn sizes_and_ages_are_short() {
    assert_eq!(bytes(0), "0.0 KB");
    assert_eq!(bytes(4_100_000), "4.1 MB");
    assert_eq!(bytes(16_500_000), "16 MB");
    assert_eq!(bytes(u64::MAX), "1844674407 GB");
    assert_eq!(ago(30_000), "just now");
    assert_eq!(ago(3 * 3_600_000), "3 h 00 min ago");
    assert_eq!(ago(5 * 86_400_000), "5 days ago");
}
