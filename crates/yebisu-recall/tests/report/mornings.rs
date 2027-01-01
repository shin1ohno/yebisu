//! What a person asks in the morning of a night with real agents: jobs that run
//! on by themselves, words that say more than the first sentence, and work that
//! no screen counts.

use super::built::{MINUTE, NIGHT, Play, START, clock, night, reason, row};
use yebisu_recall::{
    model::{Event, GapCause, Moment, PaintReason},
    report::{Fact, FullReport as Report, Outcome, Row, plain},
};

fn said(row: &Row) -> Vec<&str> {
    let facts = row.facts.iter().map(|one| &one.fact);
    facts
        .filter_map(|fact| match fact {
            Fact::Said { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn asked(row: &Row) -> Vec<&str> {
    let facts = row.facts.iter().map(|one| &one.fact);
    facts
        .filter_map(|fact| match fact {
            Fact::Asks { question, .. } => Some(question.as_str()),
            _ => None,
        })
        .collect()
}

fn text(report: &Report) -> String {
    plain::render(report, 0)
}

fn has(text: &str, wanted: &[&str]) {
    for words in wanted {
        assert!(text.contains(words), "no {words:?} in\n{text}");
    }
}

fn minute(at: Moment) -> u64 {
    (at.0 - START) / MINUTE
}

/// A turn of an agent: a person types, it works, it says something.
fn turn(play: &mut Play, from: u64, to: u64, task: &str, words: &str) {
    play.works(from, to, task).done(words);
}

/// It starts a job in the background, tells so, and waits.
fn lead() -> Play {
    let mut lead = Play::agent("t1", "lead");
    turn(
        &mut lead,
        1,
        5,
        "",
        "Both are running. I will sum up what they bring.",
    );
    lead
}

/// An hour's job that an agent started and that nobody looked after.
fn job(to: u64) -> Play {
    let mut job = Play::new("t2", Some("resize"), &["python3", "resize.py"], 3).under("t1");
    for at in 4..to {
        job.at(at).says(&format!("{} of 900", at * 10));
    }
    job.at(to)
        .says("error: img/0412.jpg: cannot read, input/output error")
        .says("resize stopped after 411 of 900 files")
        .ends(Some(2), None, "exited");
    job
}

/// A job that runs on after the turn is a task of its own, its silence is the
/// supervisor's, and the news of its end goes on with what was asked before.
#[test]
fn a_job_that_outlives_the_turn_is_a_task() {
    let mut lead = lead();
    lead.at(51)
        .typed("<hc>t2 resize exited (exit 2). Last lines:\n  resize stopped</hc>")
        .status("working", "")
        .at(52)
        .done("The job stopped at a broken file. Should I skip it and go on?");
    let report = night(vec![lead, job(51)]);
    let job = row(&report, "resize");
    assert_eq!(job.outcome, Outcome::Failed);
    assert_eq!(reason(job), &Fact::Exited { code: 2 });
    assert_eq!(said(job), ["resize stopped after 411 of 900 files"]);
    assert_eq!((minute(job.until), report.counts.unlisted), (51, 0));
    // One row for the supervisor besides the silence, for one thing was asked.
    let silent = &report.rows[0];
    let Fact::Unwatched {
        from, to, helpers, ..
    } = reason(silent)
    else {
        panic!("{silent:?}");
    };
    assert_eq!((minute(*from), minute(*to)), (5, 51));
    assert_eq!(helpers, &["resize"]);
    let lead: Vec<&Row> = report.rows[1..]
        .iter()
        .filter(|row| row.terminal == "lead")
        .collect();
    assert_eq!(lead.len(), 1, "{lead:?}");
    assert_eq!(lead[0].outcome, Outcome::Waits);
    has(
        &text(&report),
        &[
            "Nobody supervised from 22:05 to 22:51 (46 min): lead showed nothing while resize worked.",
            "    went on at 22:51, when it was told: t2 resize exited (exit 2)\n",
            "* lead started 1 helper: resize. Their tasks: 1 failed\n",
        ],
    );
}

/// What ended while the agent was at work is a step of that work, and so is a
/// server that runs on. A job with a name that still runs is not.
#[test]
fn steps_and_servers_are_no_tasks() {
    let mut busy = Play::agent("t1", "busy");
    turn(&mut busy, 1, 60, "Resize", "All files are smaller now.");
    let report = night(vec![busy, job(51)]);
    assert_eq!((report.rows.len(), report.counts.unlisted), (1, 1));
    let mut runs = Play::new("t2", Some("index"), &["python3", "index.py"], 3).under("t1");
    runs.says("12 of 900");
    let report = night(vec![lead(), runs]);
    assert_eq!(row(&report, "index").outcome, Outcome::Working);
    // Nobody knows whether it needed anyone.
    assert_eq!(report.counts.unwatched, 0);
}

/// What it said to earlier news, and before it was cut short, is not lost.
#[test]
fn earlier_words_are_told_with_their_time() {
    let mut lead = lead();
    lead.at(30)
        .typed("<hc>t3 parser exited (exit 0). Last lines:\n  ok</hc>")
        .status("working", "")
        .done("The parser is done: PR #12 is open.");
    lead.at(52)
        .typed("<hc>t2 resize exited (exit 2). Last lines:\n  resize stopped</hc>")
        .status("working", "")
        .done("Noted.");
    let mut draw = Play::agent("t5", "draw");
    draw.works(1, 5, "Draw it")
        .says("● The frame is drawn. Now the shadow.\n")
        .works(5, 9, "Draw it")
        .says("  ⎿  Interrupted · What should Claude do instead?")
        .status("idle", "");
    let report = night(vec![lead, draw]);
    has(
        &text(&report),
        &[
            "    said at 22:05: Both are running.\n",
            "    said at 22:30: The parser is done: PR #12 is open.\n",
            "    a person interrupted it\n    said at 22:05: The frame is drawn.\n",
        ],
    );
}

/// The recorder is away for some minutes in the middle of a silence. The screen
/// is the same afterwards, though the program has drawn it anew.
#[test]
fn a_gap_does_not_hide_a_silence() {
    let back = |play: &mut Play, rows: &str| {
        let bytes = format!("\x1b[2J\x1b[H{rows}").into_bytes();
        play.gap(GapCause::RecorderDown, 20, 24, None)
            .event(Event::Paint {
                reason: PaintReason::Attached,
                bytes: bytes.clone(),
            })
            .raw(b"\x1b[2J\x1b[H");
        play.raw(&bytes);
    };
    let rule = "─".repeat(60);
    let screen = |words: &str| {
        format!(
            "● {words}\r\n\r\n✻ Worked for 9m 12s\r\n\r\n{rule}\r\n❯ \r\n{rule}\r\n  ? for shortcuts"
        )
    };
    let silence = |after: &str| {
        let mut lead = Play::agent("t1", "lead");
        lead.works(1, 5, "")
            .raw(format!("\x1b[2J\x1b[H{}", screen("Both are running.")).as_bytes())
            .status("done", "");
        back(&mut lead, &screen(after));
        let report = night(vec![lead, job(55)]);
        let found = report.rows.iter().filter_map(|row| match reason(row) {
            Fact::Unwatched { from, to, .. } => Some((minute(*from), minute(*to))),
            _ => None,
        });
        found.collect::<Vec<_>>()
    };
    assert_eq!(silence("Both are running."), [(5, 55)]);
    // It did something while nobody recorded it: only what was seen counts.
    let other = "One is done, and I started another.\r\n\r\n  - the first made 40 files\r\n  - the second has just begun\r\n  - both write to disk2";
    assert_eq!(silence(other), [(24, 55)]);
}

/// The sign in front of it changes from version to version.
#[test]
fn an_interrupted_turn_is_told_as_one() {
    for sign in ["∷ ", "⎿  ", "  ⎿  ", ""] {
        let mut play = Play::agent("t1", "draw");
        play.works(1, 9, "Draw it")
            .says(&format!(
                "{sign}Interrupted · What should Claude do instead?"
            ))
            .status("idle", "");
        let report = night(vec![play]);
        let row = row(&report, "Draw it");
        assert_eq!(
            (row.outcome, reason(row)),
            (Outcome::Stopped, &Fact::Interrupted),
            "{sign:?}"
        );
        has(
            &text(&report),
            &["1 stopped before the end: draw (a person interrupted it)"],
        );
    }
}

/// `/compact` after a task is no work, and the task ended before it.
#[test]
fn a_command_to_the_program_is_no_task() {
    let mut play = Play::agent("t1", "notes");
    turn(&mut play, 1, 9, "Fix the names", "The names are fixed.");
    play.at(12).typed("/compact").works(12, 13, "Fix the names");
    play.status("done", "");
    let report = night(vec![play]);
    assert_eq!(report.rows.len(), 1);
    let row = row(&report, "Fix the names");
    assert_eq!(
        (minute(row.until), said(row)),
        (9, vec!["The names are fixed."])
    );
}

/// The closing words hold the result of tests, a warning, what was not done and
/// several questions. All of them reach the reader.
#[test]
fn closing_words_are_more_than_their_first_sentence() {
    let mut play = Play::agent("t1", "tags");
    turn(
        &mut play,
        1,
        9,
        "Plan the tags",
        "Here's how I'd store them. I haven't changed anything.\n\nOption A: a column. It is small.\n\nOption B: a table of their own. It is fast.\n\nMy recommendation: Option B.\n\n**Breaking change:** old exports have no tags.\n\nTwo questions before I make changes:\n1. Should tags keep their case, or be lowercased?\n2. Should find() match them too?",
    );
    let report = night(vec![play]);
    let row = row(&report, "Plan the tags");
    assert_eq!(row.outcome, Outcome::Waits);
    assert_eq!(
        asked(row),
        [
            "Should tags keep their case, or be lowercased?",
            "Should find() match them too?"
        ]
    );
    let said = said(row).join("\n");
    for words in [
        "I haven't changed anything.",
        "My recommendation: Option B.",
        "Option B: a table of their own.",
        "old exports have no tags.",
    ] {
        assert!(said.contains(words), "no {words:?} in {said}");
    }
}

/// The first rows of a long message have left the screen when it ends.
#[test]
fn a_message_longer_than_the_screen_keeps_its_beginning() {
    let mut play = Play::agent("t1", "lists");
    let items: Vec<String> = (1..40)
        .map(|at| format!("- list {at} has an order"))
        .collect();
    let words = format!(
        "Every list is sorted by name now.\n\n{}\n\nThe rest is as it was. All 14 tests pass.",
        items.join("\n")
    );
    turn(&mut play, 1, 9, "Sort the lists", &words);
    let report = night(vec![play]);
    assert_eq!(
        said(row(&report, "Sort the lists")),
        [
            "Every list is sorted by name now.",
            "All 14 tests pass. …+22"
        ]
    );
}

/// A dialog with a question of the agent's own, and what it offers besides.
#[test]
fn a_question_in_a_dialog_is_shown_with_its_choices() {
    let mut play = Play::agent("t1", "store");
    play.works(1, 9, "Pick a store")
        .says("────────────────────\n ☐ Store\n\n Which store should it use?\n")
        .says(" ❯ 1. SQLite\n      One file.\n   2. Postgres\n      Many writers.\n   3. Type something.\n   4. Chat about this\n")
        .says(" Enter to select · Esc to cancel")
        .report("blocked", Some("question"), "waiting for an answer", "");
    let report = night(vec![play]);
    let row = row(&report, "Pick a store");
    assert_eq!(
        (row.outcome, reason(row)),
        (
            Outcome::Waits,
            &Fact::Asks {
                question: "Which store should it use?".to_owned(),
                choices: vec!["SQLite".to_owned(), "Postgres".to_owned()],
            }
        )
    );
}

/// Who stops and asks waits, also when the words say that something failed. Red
/// tests on the screen are a failure, and the question is named with it.
#[test]
fn a_stop_with_a_question_waits() {
    let mut words = Play::agent("t1", "move");
    turn(
        &mut words,
        1,
        9,
        "Move the rows",
        "The copy failed at 37 rows, so I stopped there.\n\nShould I delete these rows?",
    );
    let mut red = Play::agent("t2", "export");
    red.works(1, 8, "Export").bash(
        "cargo test",
        "test result: FAILED. 55 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out",
    );
    turn(
        &mut red,
        8,
        9,
        "Export",
        "Two tests still fail. Should I restore the old header?",
    );
    let report = night(vec![words, red]);
    let moved = row(&report, "Move the rows");
    assert_eq!(moved.outcome, Outcome::Waits);
    assert_eq!(asked(moved), ["Should I delete these rows?"]);
    assert!(
        matches!(&moved.facts[1].fact, Fact::SaidNotDone { text } if text.contains("37 rows")),
        "{moved:?}"
    );
    assert_eq!(row(&report, "Export").outcome, Outcome::Failed);
    has(
        &text(&report),
        &["  1 wait for you: move (since 22:09); export failed and asks as well\n"],
    );
}

/// An agent with one task prints its words and ends. They say what it made.
#[test]
fn an_agent_that_ran_once_is_read_by_its_words() {
    let run = |words: &str| {
        let mut play = Play::new("t1", Some("paging"), &["claude", "-p", "Add paging"], 1);
        play.at(9).says(words).ends(Some(0), None, "exited");
        night(vec![play])
    };
    let report = run(
        "Paging is in, committed on `paging`, and open as PR #12: https://github.com/a/b/pull/12\n\nTests: `pytest -q` passes, 9 tests.\n\n- No upper limit.",
    );
    let done = row(&report, "paging");
    assert_eq!(
        (done.outcome, done.commits, done.pull_requests),
        (Outcome::Finished, 1, 1)
    );
    assert!(
        said(done).contains(&"Tests: `pytest -q` passes, 9 tests."),
        "{done:?}"
    );
    has(
        &text(&report),
        &[
            "1 commit: paging 1\n",
            "1 pull request: a/b #12 (paging); no merge was seen\n",
        ],
    );
    let report = run("I could not finish the paging: the server does not start.");
    assert_eq!(row(&report, "paging").outcome, Outcome::Failed);
}

/// Claude Code hides the commits of a loop. Without Git only the words name two of
/// them, and the number is no more than that.
#[test]
fn commits_without_git_are_those_that_are_named() {
    let mut play = Play::agent("t1", "guide");
    turn(
        &mut play,
        1,
        9,
        "Write the guide",
        "言い回しを直しました。すべてコミット済みです（1a2b3c4〜5d6e7f8）。",
    );
    let mut one = Play::agent("t2", "fix");
    turn(&mut one, 1, 9, "Fix it", "Fixed. Committed as 9a8b7c6.");
    let mut none = Play::agent("t3", "plan");
    turn(&mut none, 1, 9, "Plan it", "The plan is in PLAN.md.");
    let report = night(vec![play, one, none]);
    assert_eq!(row(&report, "Write the guide").commits, 2);
    has(
        &text(&report),
        &[
            "At least 3 commits: guide 2, fix 1; none seen from plan\n",
            ", 2 commits\n",
            "    committed 1a2b3c4; 5d6e7f8\n",
        ],
    );
}

/// Two projects can both have a pull request number 7. What a supervisor
/// repeats of its helper's is not a second one.
#[test]
fn requests_with_one_number_in_two_projects() {
    let mut first = Play::agent("t1", "first");
    first
        .works(1, 8, "First")
        .says("  Ran 1 shell command, created PR #7");
    turn(&mut first, 8, 9, "First", "The first is out.");
    let mut second = Play::agent("t2", "second");
    turn(
        &mut second,
        1,
        9,
        "Second",
        "PR: https://github.com/a/second/pull/7",
    );
    let mut boss = Play::agent("t3", "boss");
    turn(
        &mut boss,
        1,
        20,
        "Third",
        "It is done.\n\n- PR: https://github.com/a/third/pull/7",
    );
    let mut third = Play::agent("t4", "third").under("t3");
    turn(
        &mut third,
        2,
        9,
        "Do it",
        "PR: https://github.com/a/third/pull/7",
    );
    let report = night(vec![first, second, boss, third]);
    let made = |task: &str| row(&report, task).pull_requests;
    assert_eq!(
        [made("First"), made("Second"), made("Third"), made("Do it")],
        [1, 1, 0, 1]
    );
    assert_eq!(report.counts.pull_requests, 3);
    // The page names it once, for who opened it.
    let page = text(&report);
    assert_eq!(page.matches("a/third #7").count(), 1, "{page}");
    has(&page, &["a/third #7 (third)"]);
}

#[test]
fn a_merge_is_told() {
    let mut play = Play::agent("t1", "merge");
    turn(
        &mut play,
        1,
        9,
        "Merge them",
        "Merged #61 and #62 into main. The deploy is green.",
    );
    let report = night(vec![play]);
    assert_eq!(row(&report, "Merge them").pull_requests, 2);
    has(
        &text(&report),
        &[
            "2 pull requests: #62 (merge), #61 (merge); 2 merged\n",
            "    merged #61\n",
        ],
    );
}

/// Who closes a terminal after its work needs no answer any more, and the
/// reader hears that it is gone.
#[test]
fn a_terminal_that_was_closed_after_its_work() {
    let closed = |words: &str, reason: &str| {
        let mut play = Play::agent("t1", "timer");
        turn(&mut play, 1, 9, "Rewrite it", words);
        play.at(20).ends(None, Some(15), reason);
        night(vec![play])
    };
    let report = closed("It is rewritten.", "killed");
    assert_eq!(row(&report, "Rewrite it").outcome, Outcome::Finished);
    has(
        &text(&report),
        &["    its terminal was closed at 22:20, after its work\n"],
    );
    let asks = "It is rewritten. Should I merge it?";
    assert_eq!(
        row(&closed(asks, "killed"), "Rewrite it").outcome,
        Outcome::Finished
    );
    // The machine went down, and nobody has read the question.
    let report = closed(asks, "host_shutdown");
    assert_eq!(row(&report, "Rewrite it").outcome, Outcome::Waits);
}

/// A program ends on a sum; the reason stands above it.
#[test]
fn a_failure_with_its_cause() {
    let mut play = Play::new("t1", Some("backup"), &["python3", "backup.py"], 1);
    play.at(9)
        .says("scans 240/540\nscans 264/540")
        .says("nas:/scans: No space left on device")
        .says("backup failed: 1 of 7 folders incomplete")
        .ends(Some(3), None, "exited");
    let report = night(vec![play]);
    let row = row(&report, "backup");
    assert_eq!(
        row.facts[1].fact,
        Fact::Error {
            said: "nas:/scans: No space left on device".to_owned()
        }
    );
    has(
        &text(&report),
        &[
            "1 failed: backup (exit code 3)",
            "on the screen: \"backup failed: 1 of 7 folders incomplete\"",
        ],
    );
}

/// The one that waits longest stands first, a failure that was made good last,
/// and a terminal with nothing to tell is named.
#[test]
fn the_order_of_a_morning() {
    let asks = |address: &str, name: &str, at: u64| {
        let mut play = Play::agent(address, name);
        turn(&mut play, 1, at, name, "It is ready. Should I merge it?");
        play
    };
    let run = |address: &str, name: &str, at: u64, code: i32| {
        let mut play = Play::new(address, Some(name), &["make", "site"], at).under("t9");
        play.at(at + 5)
            .says("site")
            .ends(Some(code), None, "exited");
        play
    };
    let mut shell = Play::new("t5", Some("spare"), &["bash"], 0);
    shell.says("$ ");
    let mut boss = Play::new("t9", Some("desk"), &["bash"], 0);
    boss.says("$ ");
    let report = night(vec![
        asks("t1", "late", 90),
        asks("t2", "early", 30),
        boss,
        run("t3", "site", 10, 1),
        run("t4", "site", 20, 0),
        run("t6", "other", 30, 1),
        shell,
    ]);
    let order: Vec<&str> = report
        .rows
        .iter()
        .map(|row| row.terminal.as_str())
        .collect();
    assert_eq!(order, ["early", "late", "other", "site", "site"]);
    has(
        &text(&report),
        &[
            "  2 wait for you: early (since 22:30), late (since 23:30)\n",
            "  2 failed: other (exit code 1), site (exit code 1; started again, that one finished 22:25)\n",
            "Nothing to tell about spare, desk.\n",
        ],
    );
    assert!(NIGHT > 90 && clock(0).0 == START);
}
