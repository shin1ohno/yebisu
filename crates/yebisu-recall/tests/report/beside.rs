//! Nights that are known from more than their screens: from the records that the
//! agents keep of their sessions, and from Git.

use super::built::{MINUTE, Play, START, clock, night, night_of, reason, row, tapes};
use yebisu_recall::{
    model::{Moment, Origin, Place, Record, TerminalUid},
    report::{
        By, Commit, Fact, FullReport as Report, Outcome, Repositories, Repository, Unread, Why,
        plain,
        session::{self, FactKind, PullAct, Question, Session, TurnEnd},
    },
};

const HOME: &str = "/home/night/project";

/// The record of one session, written line by line.
struct Log(Session);

impl Log {
    fn new(number: u8) -> Self {
        let labels = [
            ("thread", format!("{number:08}-1111-2222-3333-444455556666")),
            ("kind", "session".to_owned()),
        ];
        Self(Session {
            uid: TerminalUid([number; 16]),
            record: Record {
                origin: Origin::ClaudeRecord,
                address: format!("session-{number}"),
                cwd: HOME.to_owned(),
                labels: labels.map(|(key, value)| (key.to_owned(), value)).into(),
                ..Record::default()
            },
            facts: Vec::new(),
        })
    }

    /// A helper that runs inside of a session.
    fn inside(number: u8, of: &Self) -> Self {
        let mut log = Self::new(number);
        log.0.record.parent = Some(of.0.record.address.clone());
        log.0
            .record
            .labels
            .insert("kind".to_owned(), "sub_agent".to_owned());
        log
    }

    /// `second` counts from the beginning of the night.
    fn fact(&mut self, second: u64, kind: FactKind) -> &mut Self {
        self.0.facts.push(session::Fact {
            place: Place {
                uid: self.0.uid,
                at: Moment(START + second * 1000),
                seq: self.0.facts.len() as u64,
            },
            kind,
        });
        self
    }

    fn prompt(&mut self, second: u64, text: &str) -> &mut Self {
        let text = text.to_owned();
        self.fact(second, FactKind::Prompt { text })
    }

    fn said(&mut self, second: u64, text: &str) -> &mut Self {
        let text = text.to_owned();
        self.fact(second, FactKind::Said { text })
    }

    /// A command that took a second.
    fn ran(&mut self, second: u64, text: &str, code: i32, output: &[&str]) -> &mut Self {
        let outcome = match code {
            0 => session::Outcome::Succeeded,
            code => session::Outcome::Failed(Some(code)),
        };
        self.fact(
            second,
            FactKind::Command {
                text: text.to_owned(),
                began: Moment(START + second * 1000 - 1000),
                outcome,
                output: output.iter().map(|row| (*row).to_owned()).collect(),
            },
        )
    }

    fn over(&mut self, second: u64, how: TurnEnd, text: &str) -> &mut Self {
        let text = text.to_owned();
        self.fact(second, FactKind::TurnEnded { turn: 1, how, text })
    }
}

fn with(plays: Vec<Play>, logs: Vec<Log>, git: Repositories) -> Report {
    let mut source = tapes(plays);
    source.sessions = logs.into_iter().map(|log| log.0).collect();
    source.git = git;
    night_of(&mut source)
}

fn text(report: &Report) -> String {
    plain::render(report, 0)
}

fn has(text: &str, wanted: &[&str]) {
    for words in wanted {
        assert!(text.contains(words), "no {words:?} in\n{text}");
    }
}

fn has_not(text: &str, unwanted: &[&str]) {
    for words in unwanted {
        assert!(!text.contains(words), "{words:?} in\n{text}");
    }
}

/// An agent at work from one minute to another, with these last words.
fn agent(address: &str, name: &str, task: &str, words: &str) -> Play {
    let mut play = Play::agent(address, name);
    play.at(1).typed(task).works(1, 9, task).done(words);
    play
}

/// Two agents got the same task at the same time in the same folder. Only what they
/// said tells their records apart, and one that nobody saw belongs to neither.
#[test]
fn a_record_belongs_to_the_terminal_that_showed_its_words() {
    let task = "Make the import read both formats";
    let first = "Semicolons are read now, and the old files as before.";
    let second = "I took the format from the first row of each file.";
    let mut logs = vec![Log::new(1), Log::new(2), Log::new(3)];
    logs[0]
        .prompt(61, task)
        .said(540, second)
        .over(541, TurnEnd::Finished, "");
    logs[1]
        .prompt(61, task)
        .said(540, first)
        .over(541, TurnEnd::Finished, "");
    logs[2]
        .prompt(61, "Something else in another window")
        .said(540, "It was done where nobody recorded it.");
    let report = with(
        vec![
            agent("t1", "one", task, first),
            agent("t2", "two", task, second),
        ],
        logs,
        Repositories::default(),
    );
    let whose = |number: u8| {
        let uid = TerminalUid([number; 16]);
        let record = report.beside.records.iter().find(|one| one.record == uid);
        let uid = record.and_then(|one| one.uid)?;
        let lane = report.lanes.iter().find(|lane| lane.uid == uid);
        lane.map(|lane| lane.terminal.clone())
    };
    assert_eq!(whose(1).as_deref(), Some("two"));
    assert_eq!(whose(2).as_deref(), Some("one"));
    assert_eq!(whose(3), None);
    has(
        &text(&report),
        &[
            "* read as well, and matched: two (by 2 of 2 sentences), one (by 2 of 2 sentences)\n",
            "* sessions that no recorded terminal showed: project 22:01 to 22:09\n",
        ],
    );
}

/// A screen has the end of a long message, the record has all of it.
#[test]
fn closing_words_are_told_whole() {
    let rows: Vec<String> = (1..60).map(|at| format!("- part {at} is moved")).collect();
    let words = format!(
        "The store is split into parts.\n\n**Breaking change:** the old loader is gone.\n\n{}\n\nI haven't pushed it.",
        rows.join("\n")
    );
    let task = "Split the store";
    let mut log = Log::new(1);
    log.prompt(61, task)
        .said(540, &words)
        .over(541, TurnEnd::Finished, "");
    let report = with(
        vec![agent("t1", "store", task, &words)],
        vec![log],
        Repositories::default(),
    );
    let row = row(&report, task);
    let said = |wanted: &str| {
        let fact = |one: &&yebisu_recall::report::Statement| matches!(&one.fact, Fact::Said { text } if text.contains(wanted));
        let found = row.facts.iter().find(fact);
        found.map(|one| (one.evidence.by, one.evidence.quote.is_empty()))
    };
    // What has left the screen is told by the record, and opens the same moment.
    assert_eq!(
        said("the old loader is gone"),
        Some((By::Record, true)),
        "{row:?}"
    );
    assert_eq!(
        said("I haven't pushed it."),
        Some((By::Screen, false)),
        "{row:?}"
    );
}

/// The output was folded away and the words are careful: the exit code tells.
#[test]
fn a_command_ends_as_its_record_says() {
    let task = "印刷の余白を直して";
    let words = "余白を 12mm にそろえました。";
    let cases: [(i32, &[&str], Outcome); 3] = [
        (
            101,
            &[
                "test margins ... FAILED",
                "test result: FAILED. 8 passed; 1 failed; 0 ignored",
            ],
            Outcome::Failed,
        ),
        (101, &[], Outcome::Failed),
        (
            0,
            &["test result: ok. 9 passed; 0 failed; 0 ignored"],
            Outcome::Finished,
        ),
    ];
    for (code, output, outcome) in cases {
        let mut log = Log::new(1);
        log.prompt(61, task)
            .ran(300, "cargo test", code, output)
            .said(540, words)
            .over(541, TurnEnd::Finished, "");
        let report = with(
            vec![agent("t1", "print", task, words)],
            vec![log],
            Repositories::default(),
        );
        let row = row(&report, task);
        assert_eq!(row.outcome, outcome, "{code} {output:?}");
        let tests = row
            .facts
            .iter()
            .find(|one| matches!(one.fact, Fact::Tests { .. }));
        let tests = tests.unwrap_or_else(|| panic!("no tests in {row:?}"));
        assert_eq!(tests.evidence.by, By::Record);
        if !output.is_empty() && code != 0 {
            has(
                &text(&report),
                &["Tests that fail at the end: print (margins)\n"],
            );
        }
    }
}

#[test]
fn what_stopped_a_turn_is_known_from_the_record() {
    let task = "Draw the chart";
    let stopped = |how, text: &str| {
        let mut play = Play::agent("t1", "chart");
        play.at(1)
            .typed(task)
            .works(1, 9, task)
            .says("● The axes are drawn, next come the bars.\n")
            .status("idle", "");
        let mut log = Log::new(1);
        log.prompt(61, task)
            .said(530, "The axes are drawn, next come the bars.")
            .over(541, how, text);
        with(vec![play], vec![log], Repositories::default())
    };
    let report = stopped(TurnEnd::Interrupted, "");
    let one = row(&report, task);
    assert_eq!(
        (one.outcome, reason(one)),
        (Outcome::Stopped, &Fact::Interrupted)
    );
    has(
        &text(&report),
        &["    said: The axes are drawn, next come the bars.\n"],
    );
    let limit = "You've hit your weekly limit · resets Jan 1";
    let report = stopped(TurnEnd::Limit, limit);
    let one = row(&report, task);
    let said = limit.to_owned();
    assert_eq!(
        (one.outcome, reason(one)),
        (Outcome::Failed, &Fact::Limit { said })
    );
}

/// The last words only remind of a question that was asked in full before.
#[test]
fn an_earlier_question_is_told_with_its_ways() {
    for (asked, reminder) in [
        (
            "Should the totals be rounded per line, or only at the end?",
            "The labels are done. The rounding is still waiting for your decision.",
        ),
        (
            "端数は行ごとに丸めますか、それとも合計だけを丸めますか。",
            "ラベルは直しました。端数の件は、まだご判断をお待ちしています。判断が必要なこと: 端数の丸めかたです。",
        ),
    ] {
        let task = "Look after the two jobs";
        let mut play = Play::agent("t1", "lead");
        play.at(1)
            .typed(task)
            .works(1, 5, task)
            .done(&format!("The two reports disagree by one cent.\n\n{asked}"))
            .at(20)
            .typed("<hc>t3 labels exited (exit 0). Last lines:\n  ok</hc>")
            .works(20, 21, task)
            .done(reminder);
        let report = night(vec![play]);
        let row = row(&report, task);
        assert_eq!(row.outcome, Outcome::Waits, "{row:?}");
        let questions: Vec<&str> = row
            .facts
            .iter()
            .filter_map(|one| match &one.fact {
                Fact::Asks { question, .. } => Some(question.as_str()),
                _ => None,
            })
            .collect();
        assert!(questions.contains(&asked), "{questions:?}");
        // What a person answered is no question any more.
        let mut play = Play::agent("t1", "lead");
        play.at(1)
            .typed(task)
            .works(1, 5, task)
            .done(asked)
            .at(20)
            .typed("At the end. And write the labels anew")
            .works(20, 21, task)
            .done("The labels are written anew. Should I push them?");
        assert!(!text(&night(vec![play])).contains(asked));
    }
}

/// What a helper inside of the session ran is the work of the session.
#[test]
fn helpers_of_a_session_work_for_it() {
    let task = "Check all the links";
    let words = "All links are checked, and two were dead.";
    let mut log = Log::new(1);
    log.prompt(61, task)
        .said(540, words)
        .over(541, TurnEnd::Finished, "");
    let mut helper = Log::inside(2, &log);
    helper
        .prompt(100, "Check the links of chapter two and tell me")
        .ran(
            200,
            "pytest -q",
            1,
            &[
                "FAILED tests/test_links.py::test_dead - assert 2 == 0",
                "1 failed, 3 passed in 0.10s",
            ],
        )
        .said(210, "Shall I delete the dead ones?");
    let report = with(
        vec![agent("t1", "links", task, words)],
        vec![log, helper],
        Repositories::default(),
    );
    let row = row(&report, task);
    assert!(
        matches!(
            reason(row),
            Fact::Tests {
                ok: false,
                failed: Some(1),
                ..
            }
        ),
        "{row:?}"
    );
    // What it asks is asked of the agent that started it.
    assert!(!text(&report).contains("dead ones"), "{}", text(&report));
}

fn commit(second: u64, id: &str, subject: &str) -> Commit {
    Commit {
        at: Moment(START + second * 1000),
        id: id.to_owned(),
        subject: subject.to_owned(),
        branch: "main".to_owned(),
        merged: true,
        ..Commit::default()
    }
}

fn repository(commits: Vec<Commit>) -> Repositories {
    Repositories {
        all: vec![Repository {
            folder: HOME.to_owned(),
            main: "main".to_owned(),
            remote: true,
            count: commits.len() as u32,
            commits,
            ..Repository::default()
        }],
        places: vec![(HOME.to_owned(), 0)],
        ..Repositories::default()
    }
}

/// The agent names a commit that it amended afterwards, and counts more than there
/// are. Git knows better.
#[test]
fn commits_are_those_of_git() {
    let task = "Write the parser anew";
    for words in [
        "The parser is new, committed as 1a2b3c4. That makes twelve commits today.",
        "パーサーを書き直し、1a2b3c4 でコミットしました。コミットは12件です。",
    ] {
        let mut amended = commit(300, "5d6e7f8", "Read the header first");
        amended.was = vec!["1a2b3c4".to_owned()];
        let git = repository(vec![amended, commit(400, "9a8b7c6", "Drop the old parser")]);
        let report = with(vec![agent("t1", "parser", task, words)], Vec::new(), git);
        let row = row(&report, task);
        assert_eq!((row.commits, report.counts.commits), (2, 2));
        let made: Vec<(&str, By)> = row
            .facts
            .iter()
            .filter_map(|one| match &one.fact {
                Fact::Commit { id, .. } => Some((id.as_str(), one.evidence.by)),
                _ => None,
            })
            .collect();
        assert_eq!(made, [("9a8b7c6", By::Git), ("5d6e7f8", By::Git)]);
        has(
            &text(&report),
            &[
                "\n2 commits: parser 2\n",
                "    committed on main, not pushed: 5d6e7f8 (1a2b3c4 before it was amended) Read the header first; 9a8b7c6 Drop the old parser\n",
                "* project (parser): 2 commits on main, not pushed\n",
            ],
        );
    }
}

/// Two agents share a folder. The record of each says which command made which
/// commit; where nothing says it, nobody gets it.
#[test]
fn a_commit_goes_to_whose_command_made_it() {
    let words = [
        "The header is read first.",
        "The footer is gone from every page.",
    ];
    let plays = || {
        vec![
            agent("t1", "head", "Read the header", words[0]),
            agent("t2", "foot", "Drop the footer", words[1]),
        ]
    };
    let mut head = Log::new(1);
    head.prompt(61, "Read the header")
        .ran(301, "git commit -qm 'Read the header first'", 0, &[])
        .said(540, words[0]);
    let mut foot = Log::new(2);
    foot.prompt(61, "Drop the footer")
        .ran(350, "python3 -m http.server --help", 0, &[])
        .said(540, words[1]);
    let git = || {
        repository(vec![
            commit(300, "5d6e7f8", "Read the header first"),
            commit(420, "9a8b7c6", "By a person in an editor"),
        ])
    };
    let report = with(plays(), vec![head, foot], git());
    assert_eq!(row(&report, "Read the header").commits, 1);
    assert_eq!(row(&report, "Drop the footer").commits, 0);
    assert_eq!(report.counts.commits, 2);
    has(
        &text(&report),
        &[
            "2 commits: head 1, 1 by nobody that was recorded; none from foot\n",
            "2 commits on main, not pushed; 1 of them by nobody that was recorded\n",
        ],
    );
    // Without records both were at work, and nobody knows whose they are.
    let report = with(plays(), Vec::new(), git());
    has(
        &text(&report),
        &[
            "2 commits, 2 by nobody that was recorded; none from head, foot\n",
            "2 commits on main, not pushed; made by nobody that was recorded\n",
        ],
    );
}

/// A folder that Git may not be asked about: what was seen counts, and the page says
/// so.
#[test]
fn a_folder_without_git_is_named() {
    let git = Repositories {
        unread: vec![Unread {
            folder: HOME.to_owned(),
            why: Why::Gone,
        }],
        ..Repositories::default()
    };
    let play = agent(
        "t1",
        "notes",
        "Sort them",
        "Sorted by date. Committed as 1a2b3c4.",
    );
    let report = with(vec![play], Vec::new(), git);
    has(
        &text(&report),
        &[
            "At least 1 commit: notes 1\n",
            "* not asked about /home/night/project: the folder is gone\n",
        ],
    );
}

/// One that the owner excluded counts the same, and has no name on the page. One that
/// only a command names may never have been there.
#[test]
fn an_excluded_folder_is_only_counted() {
    let git = Repositories {
        excluded: [HOME, "/home/night/never"].map(str::to_owned).to_vec(),
        ..Repositories::default()
    };
    let play = agent(
        "t1",
        "notes",
        "Sort them",
        "Sorted by date. Committed as 1a2b3c4.",
    );
    let report = with(vec![play], Vec::new(), git);
    let text = text(&report);
    has(
        &text,
        &[
            "At least 1 commit: notes 1\n",
            "* not asked about 1 folder that you excluded\n",
        ],
    );
    has_not(&text, &[HOME, "never"]);
    let json = serde_json::to_string(&report).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        json.contains("\"excluded\":1") && !json.contains(HOME),
        "{json}"
    );
}

/// What is changed and in no commit is told, for an agent that was stopped leaves it.
#[test]
fn work_that_was_not_committed() {
    let mut git = repository(Vec::new());
    git.all[0].changed = vec!["src/exif.py".to_owned()];
    git.all[0].changes = 1;
    git.all[0].new = 2;
    let mut play = Play::agent("t1", "exif");
    play.works(1, 9, "Rewrite it")
        .says("  ⎿  Interrupted · What should Claude do instead?")
        .status("idle", "");
    has(
        &text(&with(vec![play], Vec::new(), git)),
        &[
            "* project (exif): no commit; 1 file changed and not committed: src/exif.py; 2 new files not in Git\n",
        ],
    );
}

/// A pull request that the record says was merged or opened.
#[test]
fn pull_requests_of_a_record() {
    let task = "Ship the two branches";
    let words = "Both branches are out of the way now.";
    let url = "https://github.com/a/b/pull/7";
    let mut log = Log::new(1);
    log.prompt(61, task)
        .fact(
            300,
            FactKind::PullRequest {
                pull: url.to_owned(),
                act: PullAct::Created,
            },
        )
        .fact(
            400,
            FactKind::PullRequest {
                pull: url.to_owned(),
                act: PullAct::Merged,
            },
        )
        .fact(
            450,
            FactKind::PullRequest {
                pull: "https://github.com/a/b/pull/3".to_owned(),
                act: PullAct::Named,
            },
        )
        .said(540, words);
    let report = with(
        vec![agent("t1", "ship", task, words)],
        vec![log],
        Repositories::default(),
    );
    assert_eq!(report.counts.pull_requests, 1);
    has(
        &text(&report),
        &["1 pull request: a/b #7 (ship); 1 merged\n"],
    );
}

/// A dialog of the agent's own that was answered.
#[test]
fn a_wait_that_was_answered_is_told() {
    let mut play = Play::agent("t1", "links");
    play.works(1, 5, "Fix the links")
        .dialog("./link.sh --all")
        .at(11)
        .status("working", "")
        .works(11, 15, "Fix the links")
        .done("The links are fixed.");
    let report = night(vec![play]);
    assert_eq!(row(&report, "Fix the links").outcome, Outcome::Finished);
    assert_eq!(report.beside.answered.len(), 1);
    has(
        &text(&report),
        &[
            "    waited 6 min for permission, 22:05 to 22:11, and got it: approve Bash: ./link.sh --all\n",
        ],
    );
    let _ = Question::default();
}

/// 32 minutes of silence, of which the recorder missed three. The same screen before
/// and after it says that nothing happened, and the page says what was not recorded.
#[test]
fn a_silence_is_as_long_as_the_clock_says() {
    use yebisu_recall::model::{Event, GapCause, PaintReason};
    let rule = "─".repeat(60);
    let screen = format!(
        "\x1b[2J\x1b[H● Both are running, and I wait.\r\n\r\n✻ Worked for 3m 2s\r\n\r\n{rule}\r\n❯ \r\n{rule}\r\n  ? for shortcuts"
    );
    let lead = |until: u64| {
        let mut lead = Play::agent("t1", "lead");
        lead.works(1, 4, "")
            .raw(screen.as_bytes())
            .status("done", "");
        lead.gap(GapCause::RecorderDown, 20, 23, None)
            .event(Event::Paint {
                reason: PaintReason::Attached,
                bytes: screen.clone().into_bytes(),
            });
        lead.at(until)
            .typed("<hc>t2 links exited (exit 0). Last lines:\n  ok</hc>")
            .works(until, until + 1, "")
            .done("The links are done.");
        lead
    };
    let helper = |until: u64| {
        let mut play = Play::agent("t2", "links").under("t1");
        play.works(3, 20, "Check them")
            .gap(GapCause::RecorderDown, 20, 23, None)
            .works(23, until, "Check them")
            .done("Checked.");
        play
    };
    let report = night(vec![lead(36), helper(36)]);
    has(
        &text(&report),
        &[
            "Nobody supervised from 22:04 to 22:36 (32 min, 3 min of it not recorded): lead showed nothing while links worked.\n",
        ],
    );
    // A helper that was done as the silence began is not what ran meanwhile.
    let mut done = Play::agent("t3", "names").under("t1");
    done.works(3, 4, "Name them").done("Named.");
    let report = night(vec![lead(36), helper(36), done]);
    has(
        &text(&report),
        &["lead showed nothing while links worked.\n"],
    );
    // A shorter one is no alarm, and its length is told all the same.
    let report = night(vec![lead(29), helper(29)]);
    assert_eq!(report.counts.unwatched, 0);
    has(
        &text(&report),
        &[
            "No 30 minutes without supervision were seen while helpers worked; the longest rest was 25 min of lead, 22:04 to 22:29.\n",
        ],
    );
}

/// Who admits a slip on the way and then passes has not failed; who says that the
/// tests still fail has.
#[test]
fn a_slip_that_was_made_good_is_no_failure() {
    for (words, outcome) in [
        (
            "The export works, and the suite passes.\n\nOne slip: my first push went up with two tests still failing. I repaired that in a second one.",
            Outcome::Finished,
        ),
        (
            "書き出しは直り、テストはすべて通ります。\n\n途中で一度、テストが落ちたまま push してしまいました。",
            Outcome::Finished,
        ),
        (
            "The export works. All other tests pass, but two tests still fail.",
            Outcome::Failed,
        ),
        (
            "書き出しは直りました。ほかのテストは通ります。2件が失敗しています。",
            Outcome::Failed,
        ),
    ] {
        let report = night(vec![agent("t1", "export", "Repair the export", words)]);
        assert_eq!(
            row(&report, "Repair the export").outcome,
            outcome,
            "{words}"
        );
    }
}

/// A failure that the reader knows of does not undo the work. It is named at the top.
#[test]
fn a_failure_that_was_expected() {
    let task = "Add a limit";
    let words =
        "The limit is in. tests/clock.rs fails on `midnight`, as you said. I left it alone.";
    let mut log = Log::new(1);
    log.prompt(61, task)
        .ran(
            300,
            "cargo test",
            101,
            &[
                "test midnight ... FAILED",
                "test result: FAILED. 8 passed; 1 failed; 0 ignored",
            ],
        )
        .said(540, words);
    let report = with(
        vec![agent("t1", "limit", task, words)],
        vec![log],
        Repositories::default(),
    );
    assert_eq!(row(&report, task).outcome, Outcome::Finished);
    has(
        &text(&report),
        &[
            "Tests that fail at the end: limit (midnight)\n",
            "cargo tests failed: 1 failed, 8 passed",
            "tests/clock.rs fails on midnight, as you said.",
        ],
    );
    // Without the record nobody saw the run, and the page says whose words it has.
    for words in [
        words,
        "上限を入れました。tests/clock.rs は想定どおり失敗しています。触っていません。",
    ] {
        let report = night(vec![agent("t1", "limit", task, words)]);
        assert_eq!(row(&report, task).outcome, Outcome::Finished, "{words}");
        has(
            &text(&report),
            &["Tests that fail at the end: limit (said so)\n"],
        );
    }
}

/// `make` under a shell: it says so when it fails, and a shell never does.
#[test]
fn a_build_under_a_shell_without_an_error() {
    use yebisu_recall::model::{Event, GapCause};
    let build = |typed: &str, rows: &str, gap: bool| {
        let mut play = Play::new("t1", Some("site"), &["bash"], 0);
        play.raw(format!("~/site$ {typed}\r\n").as_bytes())
            .runs(&["make"])
            .at(2)
            .says("cc -c page.c")
            .at(4)
            .says(rows);
        if gap {
            play.gap(GapCause::RecorderDown, 5, 7, None);
        }
        play.at(9)
            .says("cc -o site page.o\n\nreal\t8m0.311s\nuser\t7m50.000s\nsys\t0m4.100s");
        play.event(Event::Foreground(None)).raw(b"~/site$ ");
        night(vec![play])
    };
    let report = build("time make", "cc -c foot.c", false);
    let row = &report.rows[0];
    assert_eq!(row.outcome, Outcome::Finished, "{}", text(&report));
    has(
        &text(&report),
        &["    make built it (on the screen: \"real    8m0.311s\")\n"],
    );
    for (typed, rows, gap, outcome) in [
        (
            "make",
            "make: *** [Makefile:3: page.o] Error 1",
            false,
            Outcome::Failed,
        ),
        // Its errors went where nobody sees them, or nobody looked.
        ("make 2>err.log", "cc -c foot.c", false, Outcome::Ended),
        ("make", "cc -c foot.c", true, Outcome::Ended),
    ] {
        let report = build(typed, rows, gap);
        assert_eq!(report.rows[0].outcome, outcome, "{typed} {rows}");
    }
}

/// An agent that was killed in the middle of its work: what it was at.
#[test]
fn a_killed_agent_tells_how_far_it_came() {
    let mut play = Play::agent("t1", "snooze");
    play.at(1)
        .report(
            "working",
            None,
            "Reading the tests of the timer",
            "Add a snooze",
        )
        .says("● I'll read the code first.\n")
        .ends(None, Some(9), "killed");
    let report = with(vec![play], Vec::new(), repository(Vec::new()));
    let one = row(&report, "Add a snooze");
    assert_eq!(one.outcome, Outcome::Stopped);
    has(
        &text(&report),
        &[
            ", 22:01 to 22:01 (0 s)\n",
            "    at work: Reading the tests of the timer (by its own report)\n",
            "* no commit and nothing changed: project\n",
        ],
    );
    assert!(clock(1).0 > START && MINUTE > 0);
}

/// Everything that is beside the recordings is untrusted, and the page stays small
/// and clean whatever it says.
#[test]
fn hostile_records_and_repositories() {
    let evil = "\u{1b}]52;c;aGk=\u{7}\u{202e}x".repeat(200);
    let task = format!("Do {evil}");
    let mut log = Log::new(1);
    for at in 0..2_000 {
        log.prompt(at, &task)
            .said(at, &evil)
            .ran(
                at + 2,
                &format!("git commit -m '{evil}' && cd {evil}"),
                1,
                &[&evil],
            )
            .over(at, TurnEnd::Limit, &evil);
    }
    log.0.record.cwd = evil.clone();
    let mut git = repository(
        (0..5_000)
            .map(|at| {
                let mut one = commit(at, &format!("{at:07x}"), &evil);
                one.branch = evil.clone();
                one.was = vec![evil.clone(); 3];
                one
            })
            .collect(),
    );
    git.all[0].changed = vec![evil.clone(); 50];
    git.all[0].tags = vec![evil.clone(); 50];
    let report = with(
        vec![agent("t1", "x", "Do it", "Done with it.")],
        vec![log],
        git,
    );
    let json = serde_json::to_string(&report).unwrap_or_else(|e| panic!("{e}"));
    assert!(json.len() <= 120 << 10, "{}", json.len());
    has_not(&json, &["\\u001b", "\\u0007", "\u{202e}"]);
    has_not(&text(&report), &["\u{1b}", "\u{7}", "\u{202e}"]);
}
