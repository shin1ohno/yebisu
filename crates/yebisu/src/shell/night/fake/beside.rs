//! The made-up night as a recorder of 2027 tells it: closing words point by point,
//! and beside the tasks what Git and the agents' own records say.
use super::{MINUTE, at, report, statement, uid};
use yebisu_recall::{
    model::{GapCause, Place},
    report::{
        Answered, Beside, By, Commit, Evidence, Fact, FullReport, Joined, Missing, Repository,
        Statement, Unread, Why,
    },
};

/// The task with the most to say, `billing`: its number and its row.
pub(super) const TALKER: u8 = 8;
pub(crate) const TALKER_ROW: usize = 7;
/// When it was done.
const DONE: u64 = 131;

/// What an agent says at its end, in points; nine more are only in the recording.
const CLOSING: [&str; 6] = [
    "Invoices now round **half to even**, in `billing/round.rs`, and the change is in #408.",
    "Every total of last year was worked out again: 12,480 invoices, and none moved by more than a cent.",
    "Breaking change: `Invoice::total` returns `Money` and no longer `f64`.",
    "I did not touch the import of 2019, for its amounts have three decimals.",
    "返金の端数は、これまでどおり切り捨てています。",
    "The nightly job has to be started once by hand. …+9",
];

/// The facts of `billing`: 13 of them.
pub(super) fn talk(mut facts: Vec<Statement>) -> Vec<Statement> {
    for text in CLOSING {
        let text = text.to_owned();
        facts.push(statement(TALKER, DONE, Fact::Said { text }, ""));
    }
    for (minute, id, subject) in [
        (130, "c3c3c3c", "Describe the rounding in the handbook"),
        (128, "b2b2b2b", "Return Money from Invoice::total"),
        (120, "a1a1a1a", "Round half to even"),
    ] {
        let (id, subject) = (id.into(), subject.into());
        let mut made = statement(TALKER, minute, Fact::Commit { id, subject }, "");
        made.evidence.by = By::Git;
        facts.push(made);
    }
    let mut tests = statement(
        TALKER,
        60,
        Fact::Tests {
            tool: "cargo".into(),
            ok: false,
            passed: Some(187),
            failed: Some(1),
            suites: 1,
        },
        "",
    );
    tests.evidence.by = By::Record;
    facts.push(tests);
    let ended = Fact::Ended {
        signal: None,
        reason: "killed".into(),
    };
    facts.push(statement(TALKER, DONE + 1, ended, ""));
    facts
}

fn commit(minute: u64, id: &str, subject: &str, branch: &str, by: Option<u8>) -> Commit {
    Commit {
        at: at(minute),
        id: id.into(),
        subject: subject.into(),
        branch: branch.into(),
        pushed: true,
        by: by.map(uid),
        ..Commit::default()
    }
}

/// Terminal 2 waited twelve minutes for a permission before it waited again.
fn answered() -> Answered {
    Answered {
        uid: uid(2),
        from: at(40),
        to: at(52),
        kind: Some("permission".into()),
        said: "approve Bash: just migrate".into(),
        evidence: Evidence {
            place: Place {
                uid: uid(2),
                at: at(52),
                seq: 52,
            },
            quote: "just migrate".into(),
            by: By::Status,
        },
    }
}

fn record(number: u8, known: bool) -> Joined {
    Joined {
        record: uid(number + 100),
        folder: format!("/home/dev/work{number}"),
        from: at(10),
        to: at(70),
        uid: known.then(|| uid(number)),
        by_id: number == TALKER,
        shown: if known { 9 } else { 0 },
        of: 11,
    }
}

fn beside() -> Beside {
    let talker = Some(TALKER);
    let amended = Commit {
        was: vec!["0a0a0a0".into()],
        merged: true,
        ..commit(120, "a1a1a1a", "Round half to even", "rounding", talker)
    };
    let second = Commit {
        merged: true,
        ..commit(
            128,
            "b2b2b2b",
            "Return Money from Invoice::total",
            "rounding",
            talker,
        )
    };
    let third = Commit {
        pushed: false,
        ..commit(
            130,
            "c3c3c3c",
            "Describe the rounding in the handbook",
            "main",
            talker,
        )
    };
    let app = Repository {
        folder: "/home/dev/app".into(),
        main: "main".into(),
        remote: true,
        commits: vec![
            amended,
            second,
            third,
            commit(200, "d4d4d4d", "Bump the version", "main", None),
        ],
        count: 4,
        tags: vec!["v2.1.0".into()],
        changed: vec!["Cargo.lock".into()],
        changes: 1,
        terminals: vec![uid(2), uid(TALKER)],
        ..Repository::default()
    };
    let quiet = Repository {
        folder: "/home/dev/notes".into(),
        main: "main".into(),
        terminals: vec![uid(7)],
        ..Repository::default()
    };
    Beside {
        repositories: vec![app, quiet],
        unread: vec![Unread {
            folder: "/home/dev/scratch".into(),
            why: Why::Gone,
        }],
        excluded: 2,
        answered: vec![answered()],
        records: vec![record(2, true), record(TALKER, true), record(50, false)],
        omitted_beside: 0,
    }
}

pub(crate) fn full() -> FullReport {
    let mut report = report();
    let talker = &mut report.rows[TALKER_ROW];
    talker.facts = talk(std::mem::take(&mut talker.facts));
    talker.commits = 3;
    let lead = &mut report.rows[0];
    lead.facts.push(statement(
        1,
        230,
        Fact::Said {
            text: "<hc>t2 api-tests waits for a permission".into(),
        },
        "",
    ));
    // Herdr 1 was only looked at, and two terminals began before anybody listened.
    report.missing.extend([
        Missing {
            cause: GapCause::ScreensOnly,
            from: at(44),
            to: at(71),
            stretches: 1,
            ms: 27 * MINUTE,
            lines: None,
            uids: vec![uid(11)],
        },
        Missing {
            cause: GapCause::BeforeRecording,
            from: at(0),
            to: at(1),
            stretches: 2,
            ms: 20,
            lines: None,
            uids: vec![uid(4), uid(8)],
        },
    ]);
    let beside = beside();
    FullReport { report, beside }
}
