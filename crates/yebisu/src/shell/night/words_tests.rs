use super::*;
use crate::shell::night::fake;
use yebisu_recall::{
    model::{Place, TerminalUid},
    report::{NamedBy, Statement, plain},
};

const ZONE: Zone = Zone::Fixed(540);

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
        let plain = rendered(task);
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
    for cause in [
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
    ] {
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
        assert!(plain.contains(&whose), "{whose:?}\n{plain}");
        assert!(what.contains("3 gaps of 10 min in all"), "{what}");
        assert_eq!(
            gaps(&report).as_deref(),
            Some("Not everything was recorded: 3 gaps")
        );
    }
    assert_eq!(gaps(&Report::default()), None);
}

#[test]
fn a_quote_is_not_said_twice() {
    let said = "exit code 101";
    assert_eq!(proof(said, &evidence("exit code 101", By::Screen)), None);
    assert_eq!(
        proof(said, &evidence("error: E1", By::Screen)).as_deref(),
        Some("“error: E1”")
    );
    assert_eq!(
        proof(said, &evidence("", By::Status)).as_deref(),
        Some("by its own report")
    );
    assert_eq!(
        proof(said, &evidence("❯", By::Program)).as_deref(),
        Some("on the screen: “❯”")
    );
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
