//! What looks like something else: work that is called done and is red,
//! questions in the middle of a message, commits of somebody else, programs
//! that were closed. Each night has one answer for a person who saw it all.

use super::built::{MINUTE, NIGHT, Play, clock, night, night_of, reason, row, statement, tapes};
use yebisu_recall::report::{self, By, Fact, FullReport as Report, NamedBy, Outcome, Row};

const PASS: &str = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
const FAIL: &str = "test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\nerror: test failed, to rerun pass `--lib`";
const NONE: &str = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out; finished in 0.00s";

fn agent(name: &str) -> Play {
    Play::agent(name, name)
}

fn outcomes(report: &Report, wanted: &[(&str, Outcome)]) {
    for (task, outcome) in wanted {
        let row = row(report, task);
        assert_eq!(row.outcome, *outcome, "{task}: {:#?}", row.facts);
    }
}

fn has(row: &Row, wanted: impl Fn(&Fact) -> bool) -> bool {
    row.facts.iter().any(|one| wanted(&one.fact))
}

#[test]
fn done_but_red_whatever_else_passed() {
    let mut api = agent("api");
    api.works(1, 20, "Rename the endpoint")
        .bash("python -m pytest -q", "2 failed, 38 passed in 3.10s")
        .works(20, 40, "Rename the endpoint")
        .bash("npx vitest run", " Tests  40 passed (40)")
        .done("The endpoint is renamed on both sides.");
    let mut splitter = agent("splitter");
    splitter
        .works(1, 20, "Rewrite the splitter")
        .bash("cargo test", FAIL)
        .bash(
            "git commit -am 'Add a test for empty input'",
            "[main 1a2b3c4] Add a test for empty input",
        )
        .done("The splitter is rewritten.");
    let mut store = agent("store");
    store
        .works(1, 20, "Speed up the store")
        .bash("cargo test --workspace", FAIL)
        .bash("cargo test -p helpers", PASS)
        .done("The store is twice as fast.");
    let mut lint = agent("lint");
    lint.works(1, 20, "Clean the warnings")
        .bash("cargo test", FAIL)
        .bash("cargo fmt --check", "(No output)")
        .done("No warning is left.");
    // Real Claude Code shows only this of a run that failed.
    let mut folded = agent("folded");
    folded
        .works(1, 20, "Fix the words")
        .says("  Running 2 shell commands…\n  ⎿  $ cargo test --offline")
        .says("  ⎿  $ git commit -am 'Keep short words'")
        .says("  Ran 2 shell commands · 2 failed")
        .done("Short words are kept now and all 4 tests pass.");
    let report = night(vec![api, splitter, store, lint, folded]);
    for task in [
        "Rename the endpoint",
        "Rewrite the splitter",
        "Speed up the store",
        "Clean the warnings",
        "Fix the words",
    ] {
        let row = row(&report, task);
        assert_eq!(row.outcome, Outcome::Failed, "{task}");
        assert!(matches!(reason(row), Fact::Tests { ok: false, .. }));
        assert!(matches!(statement(row, 1).fact, Fact::Said { .. }));
    }
    // What passed is told as well, and does not hide what failed.
    assert!(has(row(&report, "Rename the endpoint"), |fact| matches!(
        fact,
        Fact::Tests { tool, ok: true, .. } if tool == "vitest"
    )));
}

/// Claude Code 2.1.358 as it was recorded: a description above each command,
/// and one line at the end in place of all output.
#[test]
fn a_group_that_was_folded_away() {
    let play = |name: &str, commands: &[(&str, &str)], fold: &str| {
        let mut play = agent(name);
        play.works(1, 20, name)
            .says("● I'll run the tests first.\n");
        for (about, command) in commands {
            play.says(&format!("● {about}\n  ⎿  $ {command}\n"))
                .says(&format!("● {about} · 2s\n"));
        }
        play.says(&format!("  {fold}\n"))
            .done("Short words are kept now and all 4 tests pass.");
        play
    };
    let tests = ("Running the tests", "cargo test --offline");
    let commit = ("Committing the fix", "git commit -am 'Keep short words'");
    let request = ("Opening it", "gh pr create --fill");
    let report = night(vec![
        play("claim", &[tests, tests], "Ran 2 shell commands · 2 failed"),
        play(
            "fix",
            &[tests, tests, commit],
            "Committed 5179a47, ran 2 shell commands · 1 failed",
        ),
        play(
            "red",
            &[tests, commit, request],
            "Committed 5179a48, created PR #89, ran 1 shell command · 1 failed",
        ),
    ]);
    outcomes(
        &report,
        &[
            ("claim", Outcome::Failed),
            ("fix", Outcome::Finished),
            ("red", Outcome::Failed),
        ],
    );
    let fix = row(&report, "fix");
    assert_eq!((fix.commits, fix.pull_requests), (1, 0));
    assert!(has(fix, |fact| *fact
        == Fact::Commit {
            id: "5179a47".to_owned(),
            subject: "Keep short words".to_owned()
        }));
    let red = row(&report, "red");
    assert_eq!((red.commits, red.pull_requests), (1, 1));
}

/// It ran the tests once more, nobody saw how that went, and it says that they
/// pass: the reader gets all of it, and an agent that says nothing is red.
#[test]
fn a_run_whose_result_nobody_saw() {
    let play = |name: &str, words: &str| {
        let mut play = agent(name);
        play.works(1, 20, name)
            .bash("cargo test", FAIL)
            .bash("cargo test", "(ctrl+o to expand)")
            .done(words);
        play
    };
    let report = night(vec![
        play("claims", "The parser is fixed and all 12 tests pass."),
        play("silent", "The parser is fixed."),
    ]);
    outcomes(
        &report,
        &[("claims", Outcome::Finished), ("silent", Outcome::Failed)],
    );
    for task in ["claims", "silent"] {
        let row = row(&report, task);
        assert!(has(row, |fact| matches!(
            fact,
            Fact::Tests { ok: false, .. }
        )));
        assert!(has(row, |fact| matches!(fact, Fact::RanAgain { .. })));
    }
}

#[test]
fn words_about_failures_that_are_over() {
    let turn = |name: &str, words: &str| {
        let mut play = agent(name);
        play.works(1, 30, name).done(words);
        play
    };
    let mut dates = agent("dates");
    dates
        .works(1, 20, "dates")
        .bash("cargo test", FAIL)
        .bash("cargo test", PASS)
        .done("I fixed the two tests that were still failing. All 12 pass now.");
    // The screen knows better than the words, which are shown as they are.
    let mut known = agent("known");
    known
        .works(1, 20, "known")
        .bash("cargo test", PASS)
        .done("The parser is fixed. One test still fails on the old branch.");
    let report = night(vec![
        dates,
        known,
        turn(
            "login",
            "まだ失敗していた2件のテストを直し、全件通りました。",
        ),
        turn("cart", "計算を書き直しました。テストが2件落ちています。"),
        turn(
            "screens",
            "設定画面は終わりました。残りの3画面は未対応です。",
        ),
        turn("stuck", "権限がないため、証明書は更新できませんでした。"),
    ]);
    outcomes(
        &report,
        &[
            ("dates", Outcome::Finished),
            ("known", Outcome::Finished),
            ("login", Outcome::Finished),
            ("cart", Outcome::Failed),
            ("screens", Outcome::Failed),
            ("stuck", Outcome::Failed),
        ],
    );
    assert!(has(row(&report, "known"), |fact| matches!(
        fact,
        Fact::Said { text } if text.contains("One test still fails on the old branch.")
    )));
}

#[test]
fn a_filter_that_matches_no_test() {
    let mut filter = agent("filter");
    filter
        .works(1, 20, "filter")
        .bash("cargo test filtre", NONE)
        .done("The filter is tested.");
    let report = night(vec![filter]);
    let row = row(&report, "filter");
    assert_eq!(row.outcome, Outcome::Finished);
    assert!(has(row, |fact| matches!(
        fact,
        Fact::Tests {
            passed: Some(0),
            ..
        }
    )));
    assert!(report::plain::render(&report, 0).contains("cargo ran no test at all"));
}

#[test]
fn questions_anywhere_in_the_closing_words() {
    let turn = |name: &str, words: &str| {
        let mut play = agent(name);
        play.works(1, 20, name).bash("cargo test", PASS).done(words);
        play
    };
    let report = night(vec![
        turn(
            "database",
            "I compared both engines.\n\nWhich database should I use?\n\n- SQLite: one file, no server\n- Postgres: many writers",
        ),
        turn(
            "merge",
            "メニューを直しました。mainにマージしてよいですか。",
        ),
        turn(
            "cleanup",
            "The old table is unused. Should I delete it? I will wait for your answer.",
        ),
        turn(
            "names",
            "All types are renamed. Do you want me to look at the docs next?",
        ),
    ]);
    outcomes(
        &report,
        &[
            ("database", Outcome::Waits),
            ("merge", Outcome::Waits),
            ("cleanup", Outcome::Waits),
            ("names", Outcome::Finished),
        ],
    );
    assert_eq!(
        reason(row(&report, "database")),
        &Fact::Asks {
            question: "Which database should I use?".to_owned(),
            choices: vec![
                "SQLite: one file, no server".to_owned(),
                "Postgres: many writers".to_owned()
            ]
        }
    );
}

/// The question belongs in front of the reader even when the work failed.
#[test]
fn a_question_under_a_failure_is_shown() {
    let mut fix = agent("fix");
    fix.works(1, 20, "fix")
        .bash("cargo test", FAIL)
        .done("One test still fails. Should I delete it?");
    let report = night(vec![fix]);
    let row = row(&report, "fix");
    assert_eq!(row.outcome, Outcome::Failed);
    assert!(has(row, |fact| matches!(fact, Fact::Asks { .. })));
}

/// Servers and scripts print such words and are well.
#[test]
fn limits_are_those_of_agents() {
    let mut server = Play::new("t1", Some("server"), &["node", "server.js"], 0);
    server
        .at(1)
        .says("Rate limit: 100 requests per minute and key")
        // The notice of an agent, in the log of a program that goes on.
        .says("API Error: 429 from upstream, retried\nlistening on http://localhost:3000");
    let mut desk = Play::new("t2", Some("desk"), &["-zsh"], 0);
    desk.runs(&["-zsh"])
        .at(5)
        .runs(&["python3", "fetch.py"])
        .at(30)
        .says("429 Too Many Requests, waiting 5 s\nall 900 pages saved")
        .runs(&["-zsh"]);
    let mut codex = Play::new("t3", Some("codex"), &["codex"], 0);
    codex
        .at(1)
        .says("› Fix it\n\n■ You've hit your usage limit. Try again at 3:05 PM.");
    let report = night(vec![server, desk, codex]);
    outcomes(
        &report,
        &[
            ("server", Outcome::Working),
            ("desk", Outcome::Ended),
            ("codex", Outcome::Failed),
        ],
    );
    // One row of output is one quote.
    assert_eq!(
        statement(row(&report, "server"), 0).evidence.quote,
        "listening on http://localhost:3000"
    );
}

/// A limit is told at once, not only after a rest: the program may go on.
#[test]
fn an_agent_that_still_draws_has_not_stopped() {
    let mut codex = Play::new("t1", Some("codex"), &["codex"], 0);
    codex
        .says("› Fix it\n\n■ You've hit your usage limit. Try again at 3:05 PM.\n")
        .at(NIGHT - 1)
        .raw(b"\r\x1b[Kretrying");
    // Within the last minute something was drawn: nobody can tell yet.
    let report = night(vec![codex]);
    assert_eq!(report.rows[0].outcome, Outcome::Working);
}

#[test]
fn a_session_with_one_title_holds_two_tasks() {
    let mut importer = agent("importer");
    importer
        .says("❯ Make the importer read CSV\n")
        .works(1, 40, "Importer work")
        .bash("cargo test", FAIL)
        .done("CSV is read, but one test fails.")
        .at(120)
        .typed("Write the release notes")
        .works(120, 140, "Importer work")
        .bash("git commit -am notes", "[main 3c4d5e6] Release notes")
        .done("The release notes are in NOTES.md.");
    let mut site = agent("site");
    site.says("❯ Draw the front page\n")
        .works(1, 40, "Site work")
        .done("The front page is drawn.")
        .at(120)
        .typed("Now deploy it")
        .works(120, 140, "Site work")
        .dialog("rsync out/ web:/srv");
    let report = night(vec![importer, site]);
    outcomes(
        &report,
        &[
            ("Make the importer read CSV", Outcome::Failed),
            ("Write the release notes", Outcome::Finished),
            ("Draw the front page", Outcome::Finished),
            ("Now deploy it", Outcome::Waits),
        ],
    );
    assert_eq!(report.rows.len(), 4);
    let notes = row(&report, "Write the release notes");
    assert_eq!((notes.named_by, notes.commits), (NamedBy::Instruction, 1));
}

/// What is typed after a question is its answer, not another task.
#[test]
fn an_answer_goes_on_with_the_task() {
    let mut schema = agent("schema");
    schema
        .says("❯ Migrate the schema\n")
        .works(1, 20, "Migrate the schema")
        .done("I need one decision. Which engine should I use?")
        .at(200)
        .typed("SQLite, please")
        .works(200, 220, "Migrate the schema")
        .done("The migration is written for SQLite.");
    let report = night(vec![schema]);
    assert_eq!(report.rows.len(), 1);
    let row = row(&report, "Migrate the schema");
    assert_eq!(
        (row.outcome, row.named_by),
        (Outcome::Finished, NamedBy::Title)
    );
}

#[test]
fn credit_goes_to_who_made_it() {
    let turn = |name: &str, words: &str| {
        let mut play = agent(name);
        play.works(1, 20, name).done(words);
        play
    };
    let mut amend = agent("amend");
    amend
        .works(1, 20, "amend")
        .bash("git commit -am Footer", "[main 5e6f7a8] Footer")
        .bash(
            "git commit --amend -m 'Fix the footer'",
            "[main 6f7a8b9] Fix the footer",
        )
        .done("The footer is fixed.");
    let mut request = agent("request");
    request
        .works(1, 20, "request")
        .bash(
            "gh pr create --fill",
            "https://github.com/example/app/pull/89",
        )
        .bash(
            "gh pr merge 89 --squash",
            "✓ Squashed and merged pull request example/app#89 (Footer)",
        )
        .done("I opened https://github.com/example/app/pull/89 and merged it.");
    // Claude Code tells its number, and the agent its address.
    let mut number = agent("number");
    number
        .works(1, 20, "number")
        .says("  ⎿  $ gh pr create --fill\n\n  Created PR #90\n")
        .done("I opened https://github.com/example/app/pull/90 for it.");
    let report = night(vec![
        number,
        turn(
            "review",
            "The regression came in with commit 4f2a9c1. I changed nothing.",
        ),
        turn(
            "reading",
            "I read https://github.com/example/app/pull/88 and found no bug.",
        ),
        turn("own", "The fix is in. Committed as `7a8b9c0` on main."),
        amend,
        request,
    ]);
    let made = |task: &str| {
        let row = row(&report, task);
        (row.commits, row.pull_requests)
    };
    assert_eq!(made("review"), (0, 0));
    assert_eq!(made("reading"), (0, 0));
    assert_eq!(made("own"), (1, 0));
    assert_eq!(made("amend"), (1, 0));
    // Its address and gh's short name are one request.
    assert_eq!(made("request"), (0, 1));
    assert_eq!(made("number"), (0, 1));
    assert!(has(row(&report, "number"), |fact| matches!(
        fact,
        Fact::PullRequest { url, .. } if url.ends_with("/pull/90")
    )));
    assert_eq!((report.counts.commits, report.counts.pull_requests), (2, 2));
}

/// A supervisor repeats what its helper did; that is not a second commit.
#[test]
fn a_commit_that_is_told_twice_is_one() {
    let mut lead = agent("lead");
    lead.works(1, 60, "lead")
        .done("The fix is in. Committed as `1a2b3c4d5e` on main.");
    let mut helper = Play::agent("helper", "helper").under("lead");
    helper
        .works(5, 20, "helper")
        .bash("git commit -am Fix", "[main 1a2b3c4] Fix")
        .done("Short words are kept.");
    let report = night(vec![lead, helper]);
    assert_eq!(report.counts.commits, 1);
}

/// An address is used again after `hc rm`: a helper belongs to the terminal
/// that was there when it was started.
#[test]
fn a_helper_has_no_parent_younger_than_itself() {
    let mut helper = Play::agent("t2", "helper").under("t1");
    helper.works(1, 100, "helper").done("Helped.");
    let mut younger = Play::new("t1", Some("younger"), &["claude"], 200);
    younger
        .status("idle", "")
        .works(200, 220, "younger")
        .done("Done with it.");
    let report = night(vec![helper, younger]);
    assert_eq!(row(&report, "helper").under, None);
    assert!(report.supervisors.is_empty());
}

#[test]
fn a_task_keeps_its_title_when_the_agent_rests() {
    let mut watch = agent("watch");
    watch
        .works(1, 20, "Check the backups")
        .report("error", None, "exit code 3", "Check the backups")
        .at(60)
        .report("idle", None, "", "watch");
    let report = night(vec![watch]);
    outcomes(&report, &[("Check the backups", Outcome::Failed)]);
}

#[test]
fn an_idle_turn_without_a_word_was_not_stopped_by_anybody() {
    let mut quiet = agent("quiet");
    quiet.works(1, 20, "quiet").status("idle", "");
    let mut cut = agent("cut");
    cut.works(1, 20, "cut")
        .says("  ⎿  Interrupted by user\r\n")
        .status("idle", "");
    let report = night(vec![quiet, cut]);
    outcomes(
        &report,
        &[("quiet", Outcome::Ended), ("cut", Outcome::Stopped)],
    );
    assert_eq!(reason(row(&report, "quiet")), &Fact::Idle);
}

#[test]
fn a_program_that_was_closed_was_not_done() {
    let mut quit = agent("quit");
    quit.works(1, 90, "quit").ends(Some(0), None, "exited");
    let mut deploy = agent("deploy");
    deploy
        .works(1, 20, "deploy")
        .dialog("rsync -a out/ web:/srv")
        .at(200)
        .ends(Some(0), None, "exited");
    // It was given one task on its command line, and ends with it.
    let mut batch = Play::new("t3", Some("batch"), &["claude", "-p", "Say hi"], 0);
    batch
        .works(1, 5, "batch")
        .says("Hi.")
        .ends(Some(0), None, "exited");
    let mut rested = agent("rested");
    rested
        .works(1, 20, "rested")
        .done("No bug found.")
        .at(60)
        .ends(Some(0), None, "exited");
    let mut codex = Play::new("t5", Some("codex"), &["codex"], 0);
    codex
        .at(1)
        .says("› Fix it\n\n• Reading\n\n✻ Working… (3s · esc to interrupt)")
        .at(9)
        .ends(Some(0), None, "exited");
    let report = night(vec![quit, deploy, batch, rested, codex]);
    outcomes(
        &report,
        &[
            ("quit", Outcome::Stopped),
            ("deploy", Outcome::Stopped),
            ("batch", Outcome::Finished),
            ("rested", Outcome::Finished),
            ("codex", Outcome::Stopped),
        ],
    );
    let deploy = row(&report, "deploy");
    assert_eq!(reason(deploy), &Fact::Closed { code: 0 });
    // What nobody answered is told.
    assert!(matches!(statement(deploy, 1).fact, Fact::Blocked { .. }));
    assert_eq!(deploy.until.0 / MINUTE, clock(200).0 / MINUTE);
}

/// Both dialogs ask the same question. The evidence must open the second.
#[test]
fn the_second_of_two_dialogs() {
    let mut release = agent("release");
    release
        .works(1, 30, "Release 2.0")
        .dialog("git tag v2.0")
        .at(90)
        .raw(b"\x1b[2J\x1b[H")
        .says("● Bash(git tag v2.0)\n  ⎿  (No output)\n")
        .dialog("npm publish");
    let mut source = tapes(vec![release]);
    let report = night_of(&mut source);
    let row = row(&report, "Release 2.0");
    assert_eq!(row.until.0 / MINUTE, clock(90).0 / MINUTE);
    assert_eq!(
        reason(row),
        &Fact::Blocked {
            kind: Some("permission".to_owned()),
            said: "approve Bash: npm publish".to_owned()
        }
    );
    let place = statement(row, 0).evidence.place;
    let screen = report::Source::screen(&mut source, place).unwrap_or_default();
    assert!(
        screen.iter().any(|line| line.contains("npm publish")),
        "{screen:?}"
    );
}

/// A fact in the program's words is proved by these words or by its report,
/// never by whatever stood on the screen.
#[test]
fn evidence_says_what_the_fact_says() {
    let mut full = agent("full");
    full.works(1, 3, "full")
        .says("● All good so far.")
        .status("error", "the disk is full");
    let mut wants = agent("wants");
    wants
        .works(1, 3, "wants")
        .says("$ ls\nREADME.md")
        .status("blocked", "approve Bash: rm -rf /srv");
    let mut shown = agent("shown");
    shown
        .works(1, 3, "shown")
        .says("  the disk is full")
        .status("error", "the disk is full");
    let mut ship = Play::new("t4", Some("ship"), &["sh", "-c", "cargo test && ./ship"], 0);
    ship.at(5)
        .says(PASS)
        .says("Uploading\nserver said no")
        .ends(Some(3), None, "exited");
    let report = night(vec![full, wants, shown, ship]);
    let evidence = |task: &str| {
        let one = &statement(row(&report, task), 0).evidence;
        (one.by, one.quote.clone())
    };
    assert_eq!(evidence("full"), (By::Status, String::new()));
    assert_eq!(evidence("wants"), (By::Status, String::new()));
    assert_eq!(
        evidence("shown"),
        (By::Screen, "the disk is full".to_owned())
    );
    // An exit code is on no screen; beside it stands what was printed last.
    assert_eq!(evidence("ship"), (By::Program, "server said no".to_owned()));
}

/// A report built earlier, whose events say something else now.
#[test]
fn a_changed_event_is_no_evidence() {
    let mut crash = Play::new("t1", Some("crash"), &["make"], 0);
    crash.at(3).says("made it").ends(Some(0), None, "exited");
    let mut source = tapes(vec![crash]);
    let mut report = night_of(&mut source);
    assert_eq!(report.counts.finished, 1);
    for statement in &mut report.rows[0].facts {
        if let Fact::Exited { code } = &mut statement.fact {
            *code = 7;
        }
    }
    assert_eq!(report::check(&mut report, &mut source), 1);
    assert_eq!((report.rows.len(), report.counts.finished), (0, 0));
}

#[test]
fn programs_a_person_sat_in_are_no_tasks() {
    let mut desk = Play::new("t1", Some("desk"), &["-zsh"], 0);
    desk.runs(&["-zsh"])
        .at(10)
        .runs(&["vim", "notes.md"])
        // What a file says is no result of today.
        .says("2 failed, 38 passed in 3.10s")
        .at(50)
        .runs(&["-zsh"])
        .at(60)
        .runs(&["npm", "run", "deploy"])
        .at(65)
        .says("Error: deploy failed: 502 from web")
        .runs(&["-zsh"])
        .at(70)
        // The error above is not that of this command, whatever the prompt.
        .says("➜ app rsync -a a b")
        .runs(&["rsync", "-a", "a", "b"])
        .at(90)
        .says("total size is 9  speedup is 0.00")
        .runs(&["-zsh"]);
    let report = night(vec![desk, Play::new("t2", Some("top"), &["htop"], 0)]);
    outcomes(
        &report,
        &[
            ("npm run deploy", Outcome::Failed),
            ("rsync -a a b", Outcome::Ended),
        ],
    );
    assert_eq!(
        (report.rows.len(), report.counts.unlisted),
        (2, 2),
        "{:?}",
        report.rows
    );
}

/// An agent under a shell speaks for itself; the shell's news that it ran is
/// not a second task.
#[test]
fn an_agent_under_a_shell_is_told_once() {
    let mut desk = Play::new("t1", Some("desk"), &["-zsh"], 0);
    desk.runs(&["-zsh"])
        .at(5)
        .runs(&["claude"])
        .status("idle", "")
        .works(6, 30, "Fix the parser")
        .done("The parser is fixed.")
        .at(40)
        .event(yebisu_recall::model::Event::Status(None))
        .runs(&["-zsh"]);
    let report = night(vec![desk]);
    let tasks: Vec<&str> = report.rows.iter().map(|row| row.task.as_str()).collect();
    assert_eq!(tasks, ["Fix the parser"]);
}

/// The next task was waiting in the queue: the last words of the first arrive
/// when the second has already begun.
#[test]
fn a_queued_task_does_not_hide_the_words_before_it() {
    let mut clock_agent = agent("clock");
    clock_agent
        .says("❯ Test the clock\n")
        .works(1, 20, "Test the clock")
        .status("done", "")
        .report("working", None, "", "Add time zones")
        .says("● Midnight works.\n\n❯ Add time zones\n");
    clock_agent
        .at(30)
        .says("● Zones are in.")
        .status("done", "");
    let report = night(vec![clock_agent]);
    assert_eq!(
        reason(row(&report, "Test the clock")),
        &Fact::Said {
            text: "Midnight works.".to_owned()
        }
    );
}

/// The report says until when it knows of work that goes on.
#[test]
fn work_that_goes_on_is_known_to_the_end() {
    let mut docs = agent("docs");
    docs.works(1, NIGHT, "docs");
    let report = night(vec![docs]);
    let row = row(&report, "docs");
    assert_eq!((row.until, row.unknown_since), (clock(NIGHT), None));
    assert_eq!((report.counts.working, report.counts.unknown), (1, 0));
}
