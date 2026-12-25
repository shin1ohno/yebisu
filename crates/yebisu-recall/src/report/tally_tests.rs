use super::*;

/// Reads lines as the marks of one terminal: `$ ` starts a command, `= 3 1`
/// folds three of which one failed.
fn tally(lines: &[&str]) -> Tally {
    let mut tally = Tally::default();
    lines
        .iter()
        .enumerate()
        .for_each(|(at, line)| feed(&mut tally, 1, line, at));
    tally
}

fn feed(tally: &mut Tally, terminal: u8, line: &str, at: usize) {
    let uid = TerminalUid([terminal; 16]);
    if let Some(command) = line.strip_prefix("$ ") {
        let command = Command::read(command, "/home/night/app");
        tally.command(uid, &Arc::new(command), at);
        return;
    }
    if let Some(folded) = line.strip_prefix("= ") {
        let mut counts = folded.split(' ').filter_map(|word| word.parse().ok());
        let (ran, failed) = (counts.next(), counts.next());
        tally.folded(uid, ran.unwrap_or(0), failed.unwrap_or(0), at);
        return;
    }
    let detail = runs::detail(line);
    let target = matches!(detail, Some(Detail::Target(_)));
    if let Some(detail) = detail.iter().find(|_| !target) {
        tally.detail(uid, detail);
    }
    if let Some(mut summary) = runs::summary(line) {
        summary.last |= line == "FAIL";
        tally.push(uid, &summary, at);
    }
    if let Some(detail) = detail.iter().find(|_| target) {
        tally.detail(uid, detail);
    }
}

fn fails(lines: &[&str]) -> bool {
    tally(lines).failing().next().is_some()
}

fn failing(tally: &Tally) -> &Run {
    tally
        .failing()
        .next()
        .unwrap_or_else(|| panic!("nothing fails"))
}

const PASS: &str =
    "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
const FAIL: &str = "test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
const NONE: &str =
    "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
const RERUN: &str = "error: test failed, to rerun pass `--lib`";
const BUILT: &str = "Finished `test` profile [unoptimized + debuginfo] target(s) in 0.04s";
const BROKEN: &str = "error: could not compile `a` (lib) due to 1 previous error";
const PYTEST_RED: &str = "2 failed, 38 passed in 3.10s";
const PYTEST_OK: &str = "40 passed in 3.10s";
const VITEST_OK: &str = "Tests  40 passed (40)";

#[test]
fn one_run_adds_up_and_fails_when_any_part_does() {
    let passed = tally(&[BUILT, PASS, PASS, NONE]);
    let run = passed.passing().unwrap_or_else(|| panic!("passing"));
    assert_eq!((run.passed, run.suites, run.line), (Some(10), 3, 1));
    // `--no-fail-fast` goes on after the failure.
    let failed = tally(&[BUILT, PASS, FAIL, NONE, "error: 1 target failed:"]);
    let run = failing(&failed);
    assert_eq!((run.passed, run.failed, run.line), (Some(8), Some(1), 2));
}

#[test]
fn a_later_run_makes_an_earlier_failure_good() {
    assert!(!fails(&[BUILT, FAIL, RERUN, BUILT, PASS]));
    assert!(!fails(&[FAIL, RERUN, PASS]));
    assert!(fails(&[BUILT, PASS, BUILT, FAIL, RERUN]));
    // A build that works again does not mean that the tests pass.
    assert!(fails(&[BUILT, FAIL, RERUN, BUILT]));
    assert!(fails(&[BROKEN]));
    assert!(!fails(&[BROKEN, BUILT]));
    assert!(!fails(&["$ cargo test", BROKEN, "$ cargo test", BUILT, PASS]));
    // The same command twice may be one line to the extractor.
    assert!(!fails(&["$ cargo test", FAIL, RERUN, PASS]));
}

/// Tests that pass elsewhere say nothing about those that failed.
#[test]
fn another_run_does_not() {
    for lines in [
        &["$ pytest -q", PYTEST_RED, "$ npx vitest run", VITEST_OK][..],
        &["$ cargo test", BROKEN, "$ pytest", PYTEST_OK],
        &["$ cargo test --workspace", FAIL, RERUN, "$ cargo test -p helpers", PASS],
        &["$ cargo test", FAIL, RERUN, "$ cargo test filtre", NONE],
        // One command with two runs: the second does not repeat the first.
        &["$ cargo test -p a; cargo test -p b", FAIL, "error: test failed, to rerun pass `-p a --lib`", PASS],
        // Without the commands the numbers tell: these are not all of them.
        &[PYTEST_RED, "3 passed in 0.10s"],
    ] {
        assert!(fails(lines), "{lines:?}");
    }
    // But whatever ran the same tests does.
    for lines in [
        &["$ pytest -q", PYTEST_RED, "$ npx vitest run", VITEST_OK, "$ pytest", PYTEST_OK][..],
        &["$ cargo test", FAIL, "error: test failed, to rerun pass `-p a --lib`", "$ cargo test -p a", PASS],
        &["$ make test", PYTEST_RED, "make: *** [Makefile:3: test] Error 1", "$ make test", PYTEST_OK],
        &["$ cargo test", FAIL, RERUN, "$ just check", PASS],
    ] {
        assert!(!fails(lines), "{lines:?}");
    }
}

/// Three targets fail, and are mended one after the other.
#[test]
fn a_failure_goes_piece_by_piece() {
    let mut lines = vec![
        "$ cargo test --workspace --no-fail-fast",
        "test one ... FAILED",
        FAIL,
        "test two ... FAILED",
        FAIL,
        "error: 2 targets failed:",
        "`-p a --lib`",
        "`-p b --lib`",
        "$ cargo test -p a",
        PASS,
    ];
    assert!(fails(&lines));
    lines.extend(["$ cargo test -p b two", PASS]);
    assert!(!fails(&lines));
}

#[test]
fn commit_messages_start_no_run() {
    let lines = [
        "$ cargo test",
        FAIL,
        RERUN,
        "$ git commit -am 'Add a test, just to check the build'",
    ];
    let tally = tally(&lines);
    assert_eq!(failing(&tally).again, None);
}

/// A run whose end nobody saw neither clears the failure nor is kept quiet.
#[test]
fn a_run_without_a_result_is_told() {
    let again = |lines: &[&str]| failing(&tally(lines)).again;
    assert_eq!(again(&["$ cargo test", FAIL, "$ cargo test"]), Some(2));
    assert_eq!(again(&["$ cargo test", FAIL, "$ git status"]), None);
    assert_eq!(again(&["$ cargo test", FAIL, "$ cargo test -p b"]), None);
    assert_eq!(again(&["$ cargo test", FAIL, "$ ./check.sh"]), Some(2));
    assert_eq!(
        again(&["$ cargo test", FAIL, "$ cargo test", FAIL]),
        None,
        "seen, and red again"
    );
    // Tools that are silent when all is well have said it by their silence.
    let make = "make: *** [Makefile:3: all] Error 2";
    assert!(!fails(&["$ make", make, "$ make"]));
    assert!(fails(&["$ make", make, "$ make", make]));
}

/// Claude Code folds the output away and leaves how many commands failed.
#[test]
fn folded_commands_tell_by_their_exit_codes() {
    let red = tally(&["$ cargo test --offline", "$ git commit -am Fix", "= 2 2"]);
    let run = failing(&red);
    assert_eq!((run.tool, run.line, run.passed), ("cargo", 2, None));
    let again = tally(&[
        "$ cargo test --offline",
        "= 1 1",
        "$ cargo test --offline",
        "$ git commit -am Fix",
        "= 2 2",
    ]);
    assert_eq!((failing(&again).line, failing(&again).again), (4, None));
    let green = tally(&["$ cargo test", FAIL, RERUN, "$ cargo test", "= 2 0"]);
    assert!(green.failing().next().is_none());
    assert!(green.passing().is_some_and(|run| run.passed.is_none()));
    // Nobody can tell which of the two failed, or what `tail` hides.
    let mixed = tally(&["$ cargo test", "$ git commit -am Fix", "= 2 1"]);
    assert!(mixed.failing().next().is_none() && mixed.passing().is_none());
    for command in ["$ cargo test | tail", "$ cargo test; git status"] {
        assert!(tally(&[command, "= 1 0"]).passing().is_none(), "{command}");
    }
    // What was seen counts more than the fold.
    assert!(tally(&["$ cargo test && git push", PASS, "= 1 1"]).failing().next().is_none());
}

/// Two commands of one agent run side by side, each in its own terminal.
#[test]
fn results_belong_to_the_command_of_their_terminal() {
    let mut tally = Tally::default();
    let lines = [
        (1, "$ hc run --bg cargo test -p a"),
        (2, "$ cargo test -p a"),
        (3, "$ cargo test -p b"),
        (2, FAIL),
        (2, "error: test failed, to rerun pass `-p a --lib`"),
        (3, PASS),
    ];
    for (at, (terminal, line)) in lines.into_iter().enumerate() {
        feed(&mut tally, terminal, line, at);
    }
    assert_eq!(failing(&tally).line, 3);
    feed(&mut tally, 4, "$ cargo test -p a", 6);
    feed(&mut tally, 4, PASS, 7);
    assert!(tally.failing().next().is_none());
}

#[test]
fn a_run_of_no_test_is_no_result() {
    let none = tally(&["$ cargo test filtre", NONE]);
    assert!(none.passing().is_none());
    assert!(none.nothing_ran().is_some());
    let some = tally(&["$ cargo test", PASS, NONE]);
    assert!(some.nothing_ran().is_none());
    assert_eq!(some.passing().map(|run| run.passed), Some(Some(5)));
}

/// All of them passed earlier; then one was run alone.
#[test]
fn the_widest_run_is_the_one_to_show() {
    let tally = tally(&["$ cargo test", PASS, "$ cargo test one", "test result: ok. 1 passed; 0 failed; 4 filtered out"]);
    assert_eq!(tally.passing().map(|run| run.line), Some(1));
}

#[test]
fn a_flood_of_runs_stays_bounded() {
    let mut tally = Tally::default();
    for at in 0..5_000 {
        let terminal = (at % 250) as u8;
        feed(&mut tally, terminal, &format!("$ cargo test t{at}"), at);
        feed(&mut tally, terminal, "test x ... FAILED", at);
        feed(&mut tally, terminal, FAIL, at);
    }
    assert!(tally.failing.len() <= MAX_RUNS && tally.writers.len() <= MAX_WRITERS);
    assert!(tally.failing().next().is_some());
}
