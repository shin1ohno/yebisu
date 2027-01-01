//! Whole nights with known answers, through the real emulator and extractor.
//! What looks like something else is in verdicts.rs, nights with holes are in
//! gaps.rs, and what happens at the limits is in limits.rs.

use super::built::{MINUTE, NIGHT, Play, clock, night, reason, row, statement, tapes};
use yebisu_recall::{
    model::GapCause,
    report::{self, Fact, NamedBy, Outcome, Silence, State, plain},
};

const PASS: &str = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
const FAIL: &str = "test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
const RERUN: &str = "error: test failed, to rerun pass `--lib`";

#[test]
fn a_failure_that_was_fixed_is_not_a_failure() {
    let mut fix = Play::agent("t1", "parser");
    fix.works(1, 20, "Fix the parser")
        .says(&format!("● Bash(cargo test)\n  ⎿  {FAIL}\n     {RERUN}\n"))
        .works(20, 40, "Fix the parser")
        .says(&format!("● Bash(cargo test)\n  ⎿  {PASS}\n"))
        .says("● Bash(git commit -am Fix)\n  ⎿  [main 1a2b3c4] Keep short words\n")
        .says("● Short words are kept now.")
        .status("done", "");
    let report = night(vec![fix]);
    let row = row(&report, "Fix the parser");
    assert_eq!(
        (row.outcome, row.commits, row.named_by),
        (Outcome::Finished, 1, NamedBy::Title)
    );
    assert_eq!(
        reason(row),
        &Fact::Said {
            text: "Short words are kept now.".to_owned()
        }
    );
    assert!(row.facts.iter().any(|one| matches!(
        &one.fact,
        Fact::Tests {
            ok: true,
            passed: Some(12),
            ..
        }
    )));
    assert!(
        row.facts
            .iter()
            .any(|one| one.evidence.quote == "[main 1a2b3c4] Keep short words")
    );
}

/// The same words again are a new result: a run that passes as it did before
/// the failure must still be seen, and one that fails again too.
#[test]
fn a_result_that_repeats_word_for_word_counts_again() {
    for (results, wanted) in [
        (&[PASS, FAIL, PASS][..], Outcome::Finished),
        (&[FAIL, PASS, FAIL], Outcome::Failed),
        (&[PASS, FAIL, PASS, FAIL, PASS], Outcome::Finished),
        (&[FAIL, FAIL], Outcome::Failed),
    ] {
        // Once on one screen, once with more than a screen in between.
        for rows in [0, 60] {
            let mut fix = Play::agent("t1", "parser");
            fix.works(1, 20, "Fix the parser");
            for (at, result) in results.iter().enumerate() {
                let minute = 20 + 20 * at as u64;
                fix.at(minute)
                    .says(&format!("● Bash(cargo test)\n  ⎿  {result}\n"));
                (0..rows).for_each(|row| {
                    fix.says(&format!("     Compiling part{row} of {at}"));
                });
                fix.works(minute, minute + 19, "Fix the parser");
            }
            fix.says("● Short words are kept now.").status("done", "");
            let report = night(vec![fix]);
            assert_eq!(
                row(&report, "Fix the parser").outcome,
                wanted,
                "{results:?}, {rows} rows between"
            );
        }
    }
}

#[test]
fn done_with_failing_tests_is_a_failure_with_both_quotes() {
    let mut store = Play::agent("t1", "store");
    store
        .works(1, 20, "Add the store")
        .says(&format!(
            "● Bash(cargo test)\n  ⎿  {FAIL}\n     {RERUN}\n\n● The store is ready to use."
        ))
        .status("done", "");
    let report = night(vec![store]);
    let row = row(&report, "Add the store");
    assert_eq!(row.outcome, Outcome::Failed);
    assert!(matches!(
        reason(row),
        Fact::Tests {
            ok: false,
            failed: Some(1),
            ..
        }
    ));
    assert_eq!(statement(row, 0).evidence.quote, FAIL);
    assert_eq!(
        statement(row, 1).evidence.quote,
        "The store is ready to use."
    );
}

#[test]
fn only_an_unanswered_question_waits() {
    let mut open = Play::agent("t1", "publish");
    open.works(1, 30, "Publish").dialog("npm publish");
    let mut answered = Play::agent("t2", "tag");
    answered
        .works(1, 30, "Tag")
        .dialog("git tag v1")
        .at(50)
        .raw(b"\x1b[2J\x1b[H")
        .works(50, 60, "Tag")
        .says("● Tagged v1.")
        .status("done", "");
    let report = night(vec![open, answered]);
    let publish = row(&report, "Publish");
    assert_eq!(
        (publish.outcome, publish.until.0 / MINUTE),
        (Outcome::Waits, clock(30).0 / MINUTE)
    );
    assert_eq!(
        reason(publish),
        &Fact::Blocked {
            kind: Some("permission".to_owned()),
            said: "approve Bash: npm publish".to_owned()
        }
    );
    assert_eq!(
        statement(publish, 0).evidence.quote,
        "Do you want to proceed?"
    );
    assert_eq!(row(&report, "Tag").outcome, Outcome::Finished);
    assert_eq!(report.counts.waits, 1);
}

/// It asked before the night and nothing has moved since: no entry at all
/// lies inside the night.
#[test]
fn a_question_from_the_evening_still_waits() {
    let mut old = Play::agent("t1", "publish");
    old.works(0, 2, "Publish").dialog("npm publish");
    let mut tapes = tapes(vec![old]);
    let report =
        report::full(&mut tapes, clock(60), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    let row = row(&report, "publish");
    assert_eq!(row.outcome, Outcome::Waits);
    assert_eq!(statement(row, 0).evidence.quote, "Do you want to proceed?");
    assert_eq!(report.lanes[0].spans[0].0, State::Waits);
}

/// What was over before the night is no news in the morning after it.
#[test]
fn work_of_the_evening_before_is_not_reported_again() {
    let mut reports = Play::agent("t1", "docs");
    reports
        .works(0, 5, "Write the docs")
        .says("● Written.")
        .status("done", "");
    let mut silent = Play::new("t2", Some("codex"), &["codex"], 0);
    silent.at(3).says("• The parser keeps short words now.");
    let mut gone = Play::new("t3", Some("build"), &["make"], 0);
    gone.at(3).says("made it").ends(Some(0), None, "exited");
    let mut tapes = tapes(vec![reports, silent, gone]);
    let report =
        report::full(&mut tapes, clock(60), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (report.rows.len(), report.dropped),
        (0, 0),
        "{:?}",
        report.rows
    );
    // The two that still exist have a lane; the third had ended.
    assert_eq!(report.lanes.len(), 2);
}

#[test]
fn a_closing_question_waits_and_an_offer_does_not() {
    let turn = |address: &str, name: &str, words: &str| {
        let mut play = Play::agent(address, name);
        play.works(1, 10, name)
            .says("● Bash(git commit -am x)\n  ⎿  [main 1a2b3c4] Work\n")
            .says(words)
            .status("done", "");
        play
    };
    let report = night(vec![
        turn(
            "t1",
            "merge",
            "● 画面を直しました。mainにマージしてよいですか？",
        ),
        turn(
            "t2",
            "extra",
            "● The parser is fixed. Want me to look at the docs too?",
        ),
    ]);
    let merge = row(&report, "merge");
    assert_eq!(merge.outcome, Outcome::Waits);
    assert_eq!(
        reason(merge),
        &Fact::Asks {
            question: "mainにマージしてよいですか？".to_owned(),
            choices: Vec::new()
        }
    );
    assert_eq!(row(&report, "extra").outcome, Outcome::Finished);
}

#[test]
fn how_a_terminal_ended_decides_by_what_it_was_doing() {
    let mut accepted = Play::agent("t1", "review");
    accepted
        .works(1, 20, "Review")
        .says("● No bug found.")
        .status("done", "")
        .at(60)
        .ends(None, Some(1), "killed");
    let mut cut = Play::agent("t2", "bench");
    cut.works(1, 90, "Bench").ends(None, Some(1), "killed");
    let mut crash = Play::agent("t3", "crawl");
    crash
        .works(1, 9, "Crawl")
        .says("Traceback (most recent call last):\nRuntimeError: no mirrors")
        .ends(Some(1), None, "exited");
    let mut limit = Play::agent("t4", "index");
    let words = "You've hit your session limit · resets 3am (Asia/Tokyo)";
    limit
        .works(1, 9, "Index")
        .says(&format!("  ⎿  {words}"))
        .status("error", words)
        .at(400)
        .ends(None, Some(1), "killed");
    let report = night(vec![accepted, cut, crash, limit]);
    assert_eq!(row(&report, "Review").outcome, Outcome::Finished);
    let bench = row(&report, "Bench");
    assert_eq!(
        (bench.outcome, bench.until.0 / MINUTE),
        (Outcome::Stopped, clock(90).0 / MINUTE)
    );
    let crawl = row(&report, "Crawl");
    assert_eq!(
        (crawl.outcome, reason(crawl)),
        (Outcome::Failed, &Fact::Exited { code: 1 })
    );
    assert_eq!(
        statement(crawl, 0).evidence.quote,
        "RuntimeError: no mirrors"
    );
    let index = row(&report, "Index");
    assert_eq!(
        (index.outcome, reason(index)),
        (
            Outcome::Failed,
            &Fact::Limit {
                said: words.to_owned()
            }
        )
    );
    assert_eq!(index.until.0 / MINUTE, clock(9).0 / MINUTE);
}

#[test]
fn one_terminal_can_hold_several_tasks() {
    let mut clock_agent = Play::agent("t1", "clock");
    clock_agent
        .says("❯ Test the clock at midnight\n")
        .works(1, 20, "")
        .says("● Midnight works.")
        .status("done", "")
        .at(60)
        .says("\n❯ Add time zones\n")
        .works(60, 80, "")
        .says(&format!(
            "● Bash(cargo test)\n  ⎿  {FAIL}\n     {RERUN}\n\n● Two zones are missing."
        ))
        .status("done", "");
    let report = night(vec![clock_agent]);
    let first = row(&report, "Test the clock at midnight");
    assert_eq!(
        (first.outcome, first.named_by),
        (Outcome::Finished, NamedBy::Instruction)
    );
    assert_eq!(row(&report, "Add time zones").outcome, Outcome::Failed);
    assert_eq!(report.rows.len(), 2);
}

/// The next turn takes up the failure of the one before: one task, one
/// outcome, whatever the person typed.
#[test]
fn a_turn_that_mends_the_one_before_is_the_same_task() {
    let mut agent = Play::agent("t1", "fix");
    agent
        .says("❯ Fix the parser\n")
        .works(1, 20, "")
        .says(&format!(
            "● Bash(cargo test)\n  ⎿  {FAIL}\n     {RERUN}\n\n● One test is left."
        ))
        .status("done", "")
        .at(60)
        .says("\n❯ And the last test, please\n")
        .works(60, 80, "")
        .says(&format!(
            "● Bash(cargo test)\n  ⎿  {PASS}\n\n● All of them pass."
        ))
        .status("done", "");
    let report = night(vec![agent]);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].outcome, Outcome::Finished);
}

fn supervisor(silent: (u64, u64), last: impl FnOnce(&mut Play)) -> Play {
    let mut lead = Play::agent("t1", "lead");
    lead.works(1, silent.0, "Release");
    last(&mut lead);
    if silent.1 < NIGHT {
        lead.at(silent.1)
            .raw(b"\x1b[2J\x1b[H")
            .works(silent.1, NIGHT, "Release");
    }
    lead
}

fn helper(from: u64, to: u64) -> Play {
    let mut play = Play::agent("t2", "docs").under("t1");
    play.works(from, to, "Write the docs")
        .says("● Written.")
        .status("done", "");
    play
}

#[test]
fn supervision_that_stopped_is_the_first_row() {
    let lead = supervisor((60, 200), |lead| {
        lead.dialog("git push");
    });
    let report = night(vec![lead, helper(10, 300)]);
    let first = &report.rows[0];
    assert_eq!(
        (first.outcome, first.terminal.as_str()),
        (Outcome::Unwatched, "lead")
    );
    let Fact::Unwatched {
        from,
        to,
        back,
        why,
        said,
        helpers,
    } = reason(first)
    else {
        panic!("{first:?}");
    };
    assert_eq!(
        (from.0 / MINUTE, to.0 / MINUTE),
        (clock(60).0 / MINUTE, clock(200).0 / MINUTE)
    );
    assert_eq!(
        (*back, *why, helpers.as_slice()),
        (true, Silence::Waited, &["docs".to_owned()][..])
    );
    assert_eq!(said, "approve Bash: git push");
    assert_eq!(
        statement(first, 0).evidence.quote,
        "Do you want to proceed?"
    );
    assert_eq!(report.counts.unwatched, 1);
    let supervisor = &report.supervisors[0];
    assert_eq!(
        (supervisor.terminal.as_str(), supervisor.counts.finished),
        ("lead", 1)
    );
    // The helper's row and lane name their supervisor.
    assert_eq!(row(&report, "Write the docs").under, Some(first.uid));
    assert_eq!(report.lanes[1].under, Some(first.uid));
}

#[test]
fn silence_is_only_a_row_when_it_matters() {
    let none =
        |report: report::FullReport| assert_eq!(report.counts.unwatched, 0, "{:?}", report.rows);
    // Shorter than half an hour.
    none(night(vec![supervisor((60, 85), |_| {}), helper(10, 300)]));
    // The helper had finished shortly after.
    none(night(vec![supervisor((60, 200), |_| {}), helper(10, 80)]));
    // Not recorded is not silent: nobody can tell.
    let blind = supervisor((60, 200), |lead| {
        lead.gap(GapCause::RecorderDown, 61, 199, None);
    });
    none(night(vec![blind, helper(10, 300)]));
    // A server that the agent left running needs nobody.
    let mut lead = Play::agent("t1", "lead");
    lead.works(1, 10, "Start the server")
        .says("● It runs.")
        .status("done", "");
    let mut server = Play::new("t2", None, &["bun", "dev"], 5).under("t1");
    server.says("listening on 3000");
    let report = night(vec![lead, server]);
    assert_eq!(
        (
            report.rows.len(),
            report.lanes.len(),
            report.counts.unlisted
        ),
        (1, 1, 1)
    );
    none(report);
}

#[test]
fn a_supervisor_that_ended_left_its_helpers_alone() {
    let mut lead = Play::agent("t1", "lead");
    lead.works(1, 60, "Release").ends(Some(0), None, "exited");
    let report = night(vec![lead, helper(10, 300)]);
    let first = &report.rows[0];
    assert!(
        matches!(
            reason(first),
            Fact::Unwatched {
                why: Silence::Ended,
                back: false,
                ..
            }
        ),
        "{first:?}"
    );
    assert_eq!(
        (first.from.0 / MINUTE, first.until.0 / MINUTE),
        (clock(60).0 / MINUTE, clock(300).0 / MINUTE)
    );
}

/// `hc run cargo test` runs in a terminal of its own, and its result is the
/// agent's.
#[test]
fn commands_of_an_agent_count_as_its_work() {
    let mut agent = Play::agent("t1", "fix");
    agent.works(1, 20, "Fix the parser");
    let mut tests = Play::new("t2", None, &["cargo", "test"], 10).under("t1");
    tests
        .at(11)
        .says(&format!("{FAIL}\n{RERUN}"))
        .ends(Some(101), None, "exited");
    agent
        .at(21)
        .says("● The parser is fixed.")
        .status("done", "");
    let report = night(vec![agent, tests]);
    assert_eq!(
        (
            report.rows.len(),
            report.counts.terminals,
            report.counts.unlisted
        ),
        (1, 1, 1)
    );
    let row = row(&report, "Fix the parser");
    assert_eq!(row.outcome, Outcome::Failed);
    // The evidence opens the terminal in which the tests ran.
    assert_ne!(statement(row, 0).evidence.place.uid, row.uid);
}

#[test]
fn programs_that_report_nothing() {
    let mut passed = Play::new("t1", Some("nightly"), &["cargo", "test"], 0);
    passed.at(5).says(PASS).ends(Some(0), None, "exited");
    let mut failed = Play::new(
        "t2",
        Some("lint"),
        &["sh", "-c", "cd app && npm run lint"],
        0,
    );
    failed
        .at(5)
        .says("✖ 3 problems (3 errors, 0 warnings)")
        .ends(Some(1), None, "exited");
    let mut asks = Play::new("t3", Some("cleanup"), &["sh", "-c", "rm -ri old"], 0);
    asks.at(5).raw(b"Remove 214 recordings? [y/N] ");
    let mut runs = Play::new("t4", Some("sync"), &["rsync", "-a", "a", "b"], 0);
    for minute in 0..NIGHT {
        runs.at(minute).says(&format!("file {minute}"));
    }
    let report = night(vec![passed, failed, asks, runs]);
    let nightly = row(&report, "nightly");
    assert_eq!(
        (nightly.outcome, nightly.program.as_str()),
        (Outcome::Finished, "cargo test")
    );
    assert_eq!(reason(nightly), &Fact::Exited { code: 0 });
    let lint = row(&report, "lint");
    assert_eq!(
        (lint.outcome, lint.program.as_str()),
        (Outcome::Failed, "cd app && npm run lint")
    );
    let cleanup = row(&report, "cleanup");
    assert_eq!(
        (cleanup.outcome, cleanup.until.0 / MINUTE),
        (Outcome::Waits, clock(5).0 / MINUTE)
    );
    assert_eq!(
        statement(cleanup, 0).evidence.quote,
        "Remove 214 recordings? [y/N]"
    );
    assert_eq!(row(&report, "sync").outcome, Outcome::Working);
}

#[test]
fn programs_under_a_shell() {
    let mut shell = Play::new("t1", Some("desk"), &["-zsh"], 0);
    shell
        .runs(&["-zsh"])
        .at(10)
        .runs(&["cargo", "test"])
        .says(&format!("{FAIL}\n{RERUN}"))
        .at(12)
        .runs(&["-zsh"])
        .at(20)
        .runs(&["cargo", "test", "-p", "a"])
        .at(23)
        .says(PASS)
        .runs(&["-zsh"])
        .at(30)
        .runs(&["ls"])
        .says("a.txt")
        .runs(&["-zsh"])
        .at(40)
        .runs(&["rsync", "-a", "a", "b"])
        .at(60)
        .says("sent 3 bytes")
        .runs(&["-zsh"]);
    let report = night(vec![shell]);
    // Both runs of the tests are one task. The second ran one package, and
    // what had failed in the first was not in it.
    let tests: Vec<(Outcome, usize)> = report
        .rows
        .iter()
        .filter(|row| row.task.starts_with("cargo test"))
        .map(|row| (row.outcome, row.facts.len()))
        .collect();
    assert_eq!(tests, [(Outcome::Failed, 2)]);
    // Nothing says how it went, so neither does the report.
    let sync = row(&report, "rsync -a a b");
    assert_eq!(
        (sync.outcome, reason(sync)),
        (Outcome::Ended, &Fact::Returned)
    );
    assert_eq!(statement(sync, 0).evidence.quote, "sent 3 bytes");
    assert_eq!((report.counts.unlisted, report.counts.ended), (1, 1));
}

#[test]
fn a_whole_run_under_a_shell_makes_a_part_good() {
    let mut shell = Play::new("t1", Some("desk"), &["-zsh"], 0);
    shell
        .runs(&["-zsh"])
        .at(10)
        .runs(&["cargo", "test", "-p", "a"])
        .says(&format!("{FAIL}\n{RERUN}"))
        .at(12)
        .runs(&["-zsh"])
        .at(20)
        .runs(&["cargo", "test"])
        .at(23)
        .says(PASS)
        .runs(&["-zsh"]);
    let report = night(vec![shell]);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].outcome, Outcome::Finished);
}

#[test]
fn an_agent_that_never_reports_is_read_from_its_screen() {
    let codex = |address: &str, name: &str, end: &str| {
        let mut play = Play::new(address, Some(name), &["codex", "--no-daemon"], 0);
        play.at(1)
            .says("› Fix the parser\n\n• Ran cargo test\n  └ running 12 tests\n");
        play.at(9).says(end);
        play
    };
    let footer = "\n› Ask Codex to do anything\n\n  gpt-codex medium · 83% left";
    let report = night(vec![
        codex(
            "t1",
            "one",
            &format!("• The parser keeps short words now.\n{footer}"),
        ),
        codex(
            "t2",
            "two",
            "  Would you like to run the following command?\n\n  $ npm publish\n\n› 1. Yes, proceed (y)\n  2. No (esc)\n\n  Press enter to confirm or esc to cancel",
        ),
        codex(
            "t3",
            "three",
            &format!("■ You've hit your usage limit. Try again at 3:05 PM.\n{footer}"),
        ),
    ]);
    assert_eq!(row(&report, "one").outcome, Outcome::Finished);
    assert_eq!(row(&report, "two").outcome, Outcome::Waits);
    let three = row(&report, "three");
    assert_eq!(three.outcome, Outcome::Failed);
    assert!(matches!(reason(three), Fact::Limit { .. }));
}

#[test]
fn work_that_shows_nothing_is_marked() {
    let mut upload = Play::agent("t1", "upload");
    upload.works(1, 30, "Upload");
    let report = night(vec![upload]);
    let row = row(&report, "Upload");
    assert_eq!(row.outcome, Outcome::Working);
    assert!(row.facts.iter().any(|one| {
        matches!(one.fact, Fact::Silent { since, whole: true } if since.0 / MINUTE == clock(30).0 / MINUTE)
    }));
}

#[test]
fn gaps_are_never_left_out() {
    let mut plays: Vec<Play> = (0..5)
        .map(|at| {
            let mut play = Play::agent(&format!("t{at}"), &format!("agent{at}"));
            play.gap(GapCause::RecorderDown, 100, 110, None);
            play.gap(GapCause::LinkLost, 200, 201, Some(0));
            play
        })
        .collect();
    plays[0].gap(GapCause::FellBehind, 300, 301, Some(40));
    // An entry that is missing altogether.
    plays[1].at(310).says("before").at(320).says("after");
    let hole = plays[1].tape.entries.len() - 1;
    plays[1].tape.entries[hole].seq += 3;
    let report = night(plays);
    let causes: Vec<(GapCause, usize)> = report
        .missing
        .iter()
        .map(|one| (one.cause, one.uids.len()))
        .collect();
    assert_eq!(
        causes,
        [
            (GapCause::RecorderDown, 5),
            (GapCause::FellBehind, 1),
            (GapCause::Unexplained, 1)
        ]
    );
    assert_eq!(report.missing[1].lines, Some(40));
    assert_eq!(report.missing[2].from.0 / MINUTE, clock(310).0 / MINUTE);
    assert!(
        report.lanes[0]
            .spans
            .iter()
            .any(|span| span.0 == State::Gap)
    );
}

#[test]
fn many_gaps_are_summed_up_by_cause() {
    let mut play = Play::agent("t1", "noisy");
    for at in 0..60 {
        play.gap(GapCause::FellBehind, at * 8, at * 8 + 1, Some(10));
    }
    let report = night(vec![play]);
    assert_eq!(report.missing.len(), 1);
    let all = &report.missing[0];
    assert_eq!(
        (all.stretches, all.ms, all.lines),
        (60, 60 * MINUTE, Some(600))
    );
}

#[test]
fn the_page_reads_from_top_to_bottom() {
    let lead = supervisor((60, 200), |lead| {
        lead.dialog("git push");
    });
    let mut publish = Play::agent("t3", "publish").under("t1");
    publish.works(1, 30, "Publish").dialog("npm publish");
    let report = night(vec![lead, helper(10, 300), publish]);
    let wanted = "\
1970-01-01 22:00 to 06:00 (8 h 00 min), 3 terminals
  1 wait for you: publish (since 22:30)
  0 failed
  0 stopped before the end
  1 finished: docs
  1 still working: lead
Nobody supervised from 23:00 to 01:20 (2 h 20 min): lead showed nothing while docs worked.
0 commits
0 pull requests
No gap in the recording.

NOBODY SUPERVISED
* lead (claude), 23:00 to 01:20 (2 h 20 min)
    showed nothing for 2 h 20 min while docs worked: it waited for a person (approve Bash: git push) (on the screen: \"Do you want to proceed?\")

WAITS FOR YOU, the longest first
* publish: Publish (claude) under lead, since 22:30
    wants permission: approve Bash: npm publish

FINISHED
* docs: Write the docs (claude) under lead, 22:10 to 03:00 (4 h 50 min)
    said: Written.

STILL WORKING
* lead: Release (claude), since 22:01
    at work: Thinking… (16770s)
    waited 2 h 20 min for permission, 23:00 to 01:20, and got it: approve Bash: git push

SUPERVISORS
* lead started 2 helpers: docs, publish. Their tasks: 1 wait, 1 finished
";
    assert_eq!(plain::render(&report, 0), wanted);
}
