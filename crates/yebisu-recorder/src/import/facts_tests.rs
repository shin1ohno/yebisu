use super::*;
use crate::import::test_support::{ok, some};
use yebisu_recall::model::TerminalUid;

fn does(command: &str) -> Does {
    let patterns = ok(Patterns::new());
    let mut watch = Watch::command();
    for line in command.lines() {
        patterns.look(line, &mut watch);
    }
    watch.does()
}

/// The facts of a command and its output.
fn done(command: &str, output: &str, succeeded: bool) -> Vec<FactKind> {
    let patterns = ok(Patterns::new());
    let call = Call {
        does: does(command),
        ..Call::default()
    };
    let mut watch = Watch::output(Some(&call));
    for line in output.lines() {
        patterns.look(line, &mut watch);
    }
    watch.finish(&mut Turns::default(), succeeded)
}

fn commit(hash: Option<&str>, subject: &str) -> Vec<FactKind> {
    vec![FactKind::Commit {
        hash: hash.map(str::to_owned),
        subject: subject.to_owned(),
    }]
}

fn pull(pull: &str, act: PullAct) -> Vec<FactKind> {
    let pull = pull.to_owned();
    vec![FactKind::PullRequest { pull, act }]
}

#[test]
fn a_commit_is_what_git_says_it_made() {
    let made = "[main 1a2b3c4] fix: 直す\n 2 files changed, 3 insertions(+)";
    assert_eq!(
        done("cd x && git commit -m 'fix: 直す'", made, true),
        commit(Some("1a2b3c4"), "fix: 直す")
    );
    assert_eq!(
        done(
            "git -C x commit -F -",
            "[topic (root-commit) 1a2b3c4] first",
            true
        ),
        commit(Some("1a2b3c4"), "first")
    );
    // The hook after the commit failed; the commit is there.
    assert_eq!(
        done("git commit -m x && false", "[main 1a2b3c4] x", false),
        commit(Some("1a2b3c4"), "x")
    );
    // Only the last line of the output was kept, or none was printed.
    let quiet = commit(None, "");
    assert_eq!(
        done("git commit -m x | tail -1", " 1 file changed", true),
        quiet
    );
    assert_eq!(done("git add a; git commit -qm x", "", true), quiet);
    assert_eq!(done("git commit --quiet -m x", "", true), quiet);
}

#[test]
fn commits_are_told_up_to_a_limit() {
    let lines = |count: usize| "[main 1a2b3c4] x\n".repeat(count);
    let told = |count| done("git rebase main; git commit -m x", &lines(count), true).len();
    assert_eq!((told(200), told(100_000)), (200, MAX_COMMITS));
    // The pull request behind them is still seen.
    let output = lines(1000) + "https://github.com/o/r/pull/7";
    let facts = done("git commit -m x && gh pr create", &output, true);
    let url = "https://github.com/o/r/pull/7";
    assert_eq!(facts[MAX_COMMITS..], pull(url, PullAct::Created));
}

#[test]
fn no_commit_is_told_without_a_sign_of_it() {
    let line = "[main 1a2b3c4] fix";
    assert!(done("git log --oneline", line, true).is_empty());
    assert!(done("cat notes", line, true).is_empty());
    assert!(done("git commit -m x", "nothing to commit", true).is_empty());
    assert!(done("git commit -qm x", "error: hook", false).is_empty());
    assert!(done("echo 'git commit -q x'", "", true).is_empty());
    // Text that is fed to a program is not run.
    let script = "cat > notes <<'EOF'\ngit commit -q -m x\ngh pr merge 12\nEOF\ntrue";
    assert_eq!(does(script), Does::default());
    let after = "cat > notes <<EOF\ntext\nEOF\ngit commit -q -m x";
    assert!(does(after).commits && does(after).quietly);
    assert!(does("cat <<< x\ngit commit -q").quietly);
}

#[test]
fn pull_requests_are_told_with_what_was_done() {
    let url = "https://github.com/o/r/pull/12";
    let created = pull(url, PullAct::Created);
    assert_eq!(
        done("gh pr create --fill", &format!("note\n{url}\n"), true),
        created
    );
    let json = format!("{{\"number\":12,\"html_url\":\"{url}\"}}");
    assert_eq!(done("gh pr create", &json, true), created);
    // A list after it is not what was created.
    let listed = format!("{url}\nfix  https://github.com/o/r/pull/9 open");
    assert_eq!(done("gh pr create; gh pr list", &listed, true), created);
    assert!(done("gh pr list", url, true).is_empty());

    let merged = |number: &str| pull(number, PullAct::Merged);
    assert_eq!(done("gh pr merge 12 --squash", "", true), merged("#12"));
    assert_eq!(
        done("gh pr merge --squash --auto 12", "", true),
        merged("#12")
    );
    assert_eq!(done(&format!("gh pr merge {url}"), "", true), merged(url));
    assert_eq!(
        done("sleep 1 && gh pr merge --squash", "", true),
        merged("")
    );
    assert!(done("gh pr merge 12", "", false).is_empty());
    assert!(done("grep 'gh pr merge' x", "", true).is_empty());
}

#[test]
fn a_pull_request_is_named_once() {
    let patterns = ok(Patterns::new());
    let mut turns = Turns::default();
    let mut told = |act_seen: bool| {
        let mut watch = Watch::Speech(Vec::new());
        let line = "see https://github.com/o/r/pull/12, then https://github.com/o/r/pull/13.";
        patterns.look(line, &mut watch);
        assert!(act_seen);
        watch.finish(&mut turns, true).len()
    };
    assert_eq!(told(true), 2);
    assert_eq!(told(true), 0);
}

#[test]
fn an_exit_code_is_in_the_header_only() {
    let cases = [
        ("Exit code 2\nno such file", Some(2)),
        ("Exit code: 137\nWall time: 1 seconds\nOutput:\n", Some(137)),
        (
            "Chunk ID: x\nWall time: 0.1 seconds\nProcess exited with code 0\nOutput:\nx",
            Some(0),
        ),
        ("Wall time: 1\nOutput:\nExit code: 3", None),
        ("The user said no", None),
        ("Exit code many", None),
        ("", None),
    ];
    for (head, code) in cases {
        assert_eq!(exit_code(head), code, "{head}");
    }
}

#[test]
fn limits_are_told_from_other_errors() {
    let patterns = ok(Patterns::new());
    for limit in [
        "Claude AI usage limit reached|1798104326",
        "5-hour limit reached ∙ resets 3am",
        "You've hit your limit · resets 3pm (Asia/Tokyo)",
        "You've hit your weekly limit",
        "You're out of extra usage",
        "Credit balance is too low",
    ] {
        assert!(patterns.is_limit(limit), "{limit}");
    }
    for other in [
        "API Error: 500 Internal server error",
        "Prompt is too long",
        "The output exceeded the 32000 token maximum",
        "OAuth token has expired",
    ] {
        assert!(!patterns.is_limit(other), "{other}");
    }
}

#[test]
fn a_turn_ends_once() {
    let end = |turn| FactKind::TurnEnded {
        turn,
        how: TurnEnd::Finished,
        text: String::new(),
    };
    let place = |seq| Place {
        uid: TerminalUid([0; 16]),
        at: Moment(seq * 10),
        seq,
    };
    let mut turns = Turns::default();
    assert_eq!(turns.end(TurnEnd::Finished, String::new()), None);
    assert_eq!(turns.prompted(), None);
    turns.message("m1");
    assert_eq!(turns.end(TurnEnd::Finished, String::new()), Some(end(1)));
    // The same message goes on: no second turn.
    turns.message("m1");
    assert_eq!(turns.end(TurnEnd::Finished, String::new()), None);
    // Something in the background woke the agent.
    turns.message("m2");
    turns.spoke(place(7));
    // A record without marks: the next question shows that the turn was over.
    assert_eq!(turns.prompted(), Some((Moment(70), 7, end(2))));
    turns.message("m3");
    turns.spoke(place(9));
    turns.goes_on();
    assert_eq!(turns.prompted(), None);
    assert_eq!(turns.end(TurnEnd::Finished, String::new()), Some(end(3)));
}

#[test]
fn open_calls_are_bounded_and_found_by_id() {
    let mut turns = Turns::default();
    for n in 0..1000 {
        turns.call(Call {
            id: digest(n.to_string().as_bytes()),
            process: (n == 999).then_some(5),
            ..Call::default()
        });
    }
    assert_eq!(turns.calls.len(), MAX_CALLS);
    assert_eq!(turns.result("0"), None);
    assert_eq!(some(turns.result("998")).id, digest(b"998"));
    assert_eq!(turns.result("998"), None);
    assert_eq!(some(turns.process(5)).id, digest(b"999"));
}
