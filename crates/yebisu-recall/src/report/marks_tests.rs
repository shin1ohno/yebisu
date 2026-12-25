use super::*;
use crate::model::TerminalUid;

fn lines(rows: &[&str]) -> Vec<Line> {
    rows.iter()
        .enumerate()
        .map(|(at, row)| {
            let at = at as u64;
            // A `+` at the end means that the next row stood right below.
            let text = row.strip_suffix('+').unwrap_or(row);
            Line {
                place: Place {
                    uid: TerminalUid([1; 16]),
                    at: Moment(at * 1000),
                    seq: at,
                },
                until: Moment(at * 1000 + 500),
                text: text.to_owned(),
                joins_next: text.len() < row.len(),
            }
        })
        .collect()
}

fn agent(rows: &[&str]) -> Vec<What> {
    let writer = Writer {
        agent: true,
        parent: Some("t3"),
        cols: 40,
        ..Writer::default()
    };
    read(&lines(rows), writer)
        .into_iter()
        .map(|mark| mark.what)
        .collect()
}

fn plain(rows: &[&str]) -> Vec<What> {
    read(
        &lines(rows),
        Writer {
            cols: 40,
            ..Writer::default()
        },
    )
    .into_iter()
    .map(|mark| mark.what)
    .collect()
}

#[test]
fn commits_as_git_prints_them() {
    let commit = |id: &str, subject: &str| What::Commit {
        id: id.to_owned(),
        subject: subject.to_owned(),
        amends: false,
    };
    assert_eq!(
        plain(&[
            "[main 1a2b3c4] Fix the parser",
            "[main (root-commit) 1a2b3c4d5e] Start",
            "[detached HEAD 1a2b3c4] 日本語"
        ]),
        [
            commit("1a2b3c4", "Fix the parser"),
            commit("1a2b3c4d5e", "Start"),
            commit("1a2b3c4", "日本語")
        ]
    );
    assert_eq!(
        agent(&["  ⎿  [main 1a2b3c4] Fix"]),
        [commit("1a2b3c4", "Fix")]
    );
    assert_eq!(
        plain(&[
            "[INFO some 1234567] started",
            "[main] hello",
            "[a 123] b",
            "[2026 DEADBEEF] x"
        ]),
        []
    );
}

#[test]
fn pull_requests_by_their_address() {
    let request = |url: &str| What::PullRequest {
        url: url.to_owned(),
        merged: false,
    };
    assert_eq!(
        plain(&[
            "https://github.com/shin1ohno/yebisu/pull/312",
            "● Opened https://github.com/shin1ohno/yebisu/pull/313.",
            "https://gitlab.example.com/a/b/-/merge_requests/7",
        ]),
        [
            request("https://github.com/shin1ohno/yebisu/pull/312"),
            request("https://github.com/shin1ohno/yebisu/pull/313"),
            request("https://gitlab.example.com/a/b/-/merge_requests/7"),
        ]
    );
    // Broken by the program in the middle of the address, at the right edge.
    assert_eq!(
        plain(&[
            "  Opened https://github.com/shin1ohno/ye+",
            "  bisu/pull/31 for it"
        ]),
        [request("https://github.com/shin1ohno/yebisu/pull/31")]
    );
    assert_eq!(
        plain(&["https://github.com/a/b/pull/1+", "2 files changed"]),
        [request("https://github.com/a/b/pull/1")]
    );
    // What git offers after a push is no pull request.
    assert_eq!(
        plain(&["remote:   https://github.com/a/b/pull/new/topic"]),
        []
    );
    assert_eq!(
        plain(&["✓ Squashed and merged pull request a/b#12 (Fix)"]),
        [What::PullRequest {
            url: "a/b#12".to_owned(),
            merged: true
        }]
    );
}

#[test]
fn instructions_are_what_a_person_or_the_supervisor_typed() {
    let instruction = |text: &str| What::Instruction(text.to_owned());
    assert_eq!(
        agent(&[
            "❯ Fix the failing test in parser.rs",
            "› 画面を直して",
            "❯ 1. Yes",
            "❯ Try \"edit lib.rs\"",
            "› Ask Codex to do anything",
            "❯ /model",
            "❯ yes",
        ]),
        [
            instruction("Fix the failing test in parser.rs"),
            instruction("画面を直して")
        ]
    );
    // A shell's prompt is none.
    assert_eq!(plain(&["❯ cargo run"]), []);
}

#[test]
fn a_note_from_a_helper_is_not_ones_own_work() {
    let marks = agent(&[
        "❯ <hc>t7 parser exited (exit 101). Last lines:",
        "test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        "[main 1a2b3c4] Fix",
        "See: hc read t7</hc>",
        "[main 9a2b3c4] Mine",
    ]);
    assert_eq!(
        marks,
        [What::Commit {
            id: "9a2b3c4".to_owned(),
            subject: "Mine".to_owned(),
            amends: false,
        }]
    );
    assert_eq!(
        agent(&["❯ <hc from=\"t3 lead\" reach=\"hc send t3 when done\">Review x.rs</hc>"]),
        [What::Instruction("Review x.rs".to_owned())]
    );
    assert_eq!(
        agent(&["❯ <hc from=\"t9 other\">Two bugs in x.rs</hc>"]),
        []
    );
    // Without an end the note does not swallow the night.
    assert_eq!(
        agent(&["❯ <hc>t7 is blocked", "[main 9a2b3c4] Mine"]).len(),
        1
    );
}

#[test]
fn commands_of_both_agents() {
    assert_eq!(
        agent(&[
            "⏺ Bash(cargo test -p a)",
            "  ⎿  $ cargo test --offline",
            "• Ran pytest -q",
            "● Running the tests now.",
            "● Running 2 shell commands…",
        ]),
        [
            ran("cargo test -p a"),
            ran("cargo test --offline"),
            ran("pytest -q")
        ]
    );
}

fn ran(line: &str) -> What {
    What::Command(Arc::new(Command::read(line, "")))
}

/// The end of a long command decides what it runs.
#[test]
fn a_command_goes_on_in_the_next_row() {
    let broken = agent(&[
        "⏺ Bash(cd crates/recall && cargo test+",
        "      -p a --lib)+",
        "  ⎿  12 passed in 0.10s",
    ]);
    assert_eq!(broken[0], ran("cd crates/recall && cargo test -p a --lib"));
    // What stands below a whole one is its output.
    let whole = agent(&["  ⎿  $ cargo test+", "     running 3 tests"]);
    assert_eq!(whole, [ran("cargo test")]);
}

#[test]
fn folded_output_leaves_its_counts() {
    let fold = |ran, failed| Fold {
        ran,
        failed,
        ..Fold::default()
    };
    assert_eq!(
        agent(&[
            "  Ran 3 shell commands · 2 failed",
            "  Ran 1 shell command",
            "● Ran 12 tests",
        ])[..2],
        [What::Folded(fold(3, 2)), What::Folded(fold(1, 0)),]
    );
}

/// Recorded with Claude Code 2.1.358: what it folds away is named by its id.
#[test]
fn a_fold_names_commits_and_requests() {
    let made = |rows: &[&str]| -> Vec<(String, String)> {
        let marks = agent(rows).into_iter();
        marks
            .filter_map(|what| match what {
                What::Commit {
                    id,
                    subject,
                    amends,
                } => Some((format!("{id}{}", if amends { "!" } else { "" }), subject)),
                What::PullRequest { url, merged } => {
                    Some((url, if merged { "merged" } else { "" }.to_owned()))
                }
                _ => None,
            })
            .collect()
    };
    let pair = |one: &str, other: &str| (one.to_owned(), other.to_owned());
    let (one, two) = ("  ⎿  $ git commit -am One", "  ⎿  $ git commit -am Two");
    assert_eq!(
        made(&[
            one,
            two,
            "  Committed 599e53e, b85eec5, ran 1 shell command · 1 failed"
        ]),
        [pair("599e53e", "One"), pair("b85eec5", "Two")]
    );
    // One of the two failed, and nobody can tell which.
    assert_eq!(
        made(&[
            one,
            two,
            "  Committed 599e53e, ran 1 shell command · 1 failed"
        ]),
        [pair("599e53e", "")]
    );
    // Told to be quiet, git gives no id: it is counted among the others.
    let quiet = "  ⎿  $ git commit -qam Quiet";
    assert_eq!(
        made(&[one, quiet, "  Committed 599e53e, ran 1 shell command"]),
        [pair("599e53e", "One"), pair("", "Quiet")]
    );
    assert_eq!(made(&[quiet, "  Ran 1 shell command · 1 failed"]), []);
    assert_eq!(
        made(&[
            "  ⎿  $ git commit --amend -m Again",
            "  Amended commit 352cf66"
        ]),
        [pair("352cf66!", "Again")]
    );
    assert_eq!(
        made(&["  Created PR #89, ran 1 shell command", "  Merged PR #89"]),
        [pair("#89", ""), pair("#89", "merged")]
    );
}

/// `● Running the tests` are the agent's words about a command below it.
#[test]
fn a_description_is_no_command() {
    let marks = agent(&[
        "● Running the tests+",
        "  ⎿  $ cargo test",
        "● Running the tests · 2s",
        "● Running the tests again",
        "  Ran 2 shell commands · 2 failed",
    ]);
    assert_eq!(marks[0], ran("cargo test"));
    assert!(matches!(&marks[1..], [What::Folded(fold)] if (fold.ran, fold.failed) == (2, 2)));
    assert_eq!(agent(&["• Running cargo test"]), [ran("cargo test")]);
}

/// An agent's words are claims; a program's output is a result.
#[test]
fn words_of_an_agent_are_no_results() {
    let marks = agent(&[
        "● Before the fix pytest said",
        "  2 failed, 38 passed in 3.10s",
        "  [main 4f2a9c1] was the commit that broke it",
        "● I read https://github.com/a/b/pull/88 and found no bug.",
        "● The work is done and I have opened",
        "  https://github.com/a/b/pull/89 for it.",
    ]);
    assert_eq!(
        marks,
        [What::PullRequest {
            url: "https://github.com/a/b/pull/89".to_owned(),
            merged: false
        }]
    );
}

#[test]
fn addresses_count_when_a_command_made_them() {
    let url = "https://github.com/a/b/pull/2";
    let found = |command: &str| {
        agent(&[command, &format!("  ⎿  {url}")])
            .iter()
            .any(|what| matches!(what, What::PullRequest { .. }))
    };
    assert!(found("● Bash(gh pr create --fill)"));
    assert!(found("● Bash(./ship.sh)"));
    assert!(!found("● Bash(gh pr view 2)"));
    assert!(!found("● Bash(cargo test)"));
}

#[test]
fn an_amended_commit_is_marked() {
    let amends = |rows: &[&str], agent: bool| {
        let writer = Writer {
            agent,
            cols: 80,
            ..Writer::default()
        };
        read(&lines(rows), writer)
            .into_iter()
            .find_map(|mark| match mark.what {
                What::Commit { amends, .. } => Some(amends),
                _ => None,
            })
    };
    let commit = "[main 1a2b3c4] Fix";
    let shown = format!("  ⎿  {commit}");
    assert_eq!(
        amends(&["● Bash(git commit --amend -m Fix)", &shown], true),
        Some(true)
    );
    assert_eq!(
        amends(&["● Bash(git commit -m Fix)", &shown], true),
        Some(false)
    );
    assert_eq!(
        amends(&["night$ git commit --amend", commit], false),
        Some(true)
    );
}

/// The first attach brings what the terminal had shown before the night.
#[test]
fn what_stood_there_before_the_night_is_not_counted() {
    let rows = lines(&[
        "❯ Fix the parser",
        "[main 1a2b3c4] Old",
        "2 failed, 38 passed in 3.10s",
        "[main 9a2b3c4] New",
    ]);
    let writer = Writer {
        agent: true,
        old: Some(rows[2].place),
        ..Writer::default()
    };
    let marks = read(&rows, writer);
    // The instruction still names the task.
    assert_eq!(marks.len(), 2);
    assert_eq!(marks[1].quote, "[main 9a2b3c4] New");
}

#[test]
fn a_question_to_the_reader_is_marked() {
    let asked = |rows: &[&str]| agent(rows).contains(&What::Asked);
    assert!(asked(&["● Two engines fit. Which one", "  should I use?"]));
    assert!(!asked(&["● The parser is fixed."]));
    assert!(!asked(&["  ⎿  Which one should I use?"]));
}

/// Results come by the thousand from a test runner that watches; the few
/// commits of the night are counted.
#[test]
fn a_flood_of_results_keeps_the_commits_and_the_newest() {
    let row = "13 passed in 0.04s";
    let mut rows = vec!["[main 1a2b3c4] Old"];
    rows.extend(std::iter::repeat_n(row, 3 * MAX_MARKS));
    rows.push("[main 9a2b3c4] New");
    let marks = plain(&rows);
    assert!(marks.len() <= MAX_MARKS);
    let commits: Vec<&What> = marks
        .iter()
        .filter(|what| matches!(what, What::Commit { .. }))
        .collect();
    assert_eq!(commits.len(), 2);
    assert_eq!(marks.last(), commits.last().copied());
    // Commits alone can be too many as well.
    let rows = vec!["[main 1a2b3c4] Again"; 2 * MAX_MARKS];
    assert!(plain(&rows).len() <= MAX_MARKS);
}

#[test]
fn closing_words_can_name_a_commit() {
    assert_eq!(
        named_commit("Committed as `1a2b3c4` on main."),
        Some("1a2b3c4")
    );
    assert_eq!(named_commit("コミットは 1a2b3c4 です。"), Some("1a2b3c4"));
    // Neither a word of hex letters nor a number is an id.
    assert_eq!(named_commit("The commit defaced 1234567 rows."), None);
}

#[test]
fn a_log_that_is_shown_is_nobodys_work() {
    let marks = agent(&[
        "⏺ Bash(gh run view 123 --log-failed)",
        "  ⎿  test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        "     [main 0abcde1] A commit of somebody else",
        "⏺ Bash(git commit -am Fix)",
        "  ⎿  [main 1a2b3c4] Fix",
        "⏺ Bash(cat notes.txt)",
        "  ⎿  https://github.com/a/b/pull/1",
        "⏺ I opened https://github.com/a/b/pull/2",
    ]);
    let wanted = [
        ran("gh run view 123 --log-failed"),
        ran("git commit -am Fix"),
        What::Commit {
            id: "1a2b3c4".to_owned(),
            subject: "Fix".to_owned(),
            amends: false,
        },
        ran("cat notes.txt"),
        What::PullRequest {
            url: "https://github.com/a/b/pull/2".to_owned(),
            merged: false,
        },
    ];
    assert_eq!(marks, wanted);
}
