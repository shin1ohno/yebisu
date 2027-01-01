use super::*;

fn command(line: &str) -> Command {
    Command::read(line, "/home/night/app")
}

fn starts(line: &str) -> Vec<(Kind, Option<&'static str>)> {
    command(line)
        .starts
        .iter()
        .map(|start| (start.kind, start.family))
        .collect()
}

#[test]
fn runs_are_known_by_program_and_subcommand() {
    let tests = |family| vec![(Kind::Tests, Some(family))];
    for (line, wanted) in [
        ("cargo test", tests("cargo")),
        ("cargo +nightly test -p a", tests("cargo")),
        ("RUST_BACKTRACE=1 cargo test 2>&1 | tail -5", tests("cargo")),
        ("cd app && timeout 60 cargo nextest run", tests("cargo")),
        (
            "python3 scripts/guarded.py cargo test --locked",
            tests("cargo"),
        ),
        ("python3 -m pytest -q", tests("python")),
        ("uv run --with pytest pytest -q", tests("python")),
        ("npx vitest run", tests("node")),
        ("npm test", tests("node")),
        ("yarn test:unit", tests("node")),
        ("go test ./...", tests("go")),
        ("bash -lc 'cd x && go test ./...'", tests("go")),
        ("hc run --bg --cwd /srv -- cargo test", tests("cargo")),
        ("just check", vec![(Kind::Tests, None)]),
        ("make", vec![(Kind::Build, None)]),
        ("./check.sh", vec![(Kind::Tests, None)]),
        ("cargo clippy", vec![(Kind::Build, Some("cargo"))]),
        ("cargo fmt --check", vec![]),
        ("cat ci.log", vec![]),
    ] {
        assert_eq!(starts(line), wanted, "{line}");
    }
}

/// The words of a message are not a program.
#[test]
fn quoted_words_run_nothing() {
    for line in [
        "git commit -m 'Add a test for empty input'",
        "git add . && git commit -m \"just check the build; cargo test\"",
        "git commit -m \"$(cat <<'EOF'\nAdd a \"test\" (cargo test)\n\ncargo test && make\nEOF\n)\"",
        "echo cargo test",
        "grep -rn 'cargo test' docs",
        "git checkout test",
        "cat > notes.md <<'EOF'\ncargo test\nmake\nEOF",
        "git commit -m 'cargo test",
        "ls # cargo test",
    ] {
        assert_eq!(starts(line), [], "{line}");
    }
    // Behind the text the line goes on.
    assert_eq!(starts("cat > a <<EOF\ntext\nEOF\ncargo test").len(), 1);
}

#[test]
fn commits_and_pull_requests() {
    let commits = |line: &str| {
        let commits = command(line).commits;
        let first = commits.into_iter().next();
        first.map(|one| (one.amends, one.subject, one.proven))
    };
    let commit = |amends, subject: &str, proven| Some((amends, subject.to_owned(), proven));
    for (line, wanted) in [
        ("git commit -am Fix", commit(false, "Fix", true)),
        (
            "git add -A && git commit -m 'Keep words' -m More && git push",
            commit(false, "Keep words", true),
        ),
        (
            "git commit -m \"$(cat <<'EOF'\nKeep words\n\nMore\nEOF\n)\"",
            commit(false, "Keep words", true),
        ),
        (
            "git -C app commit --amend --no-edit; git log",
            commit(true, "", false),
        ),
    ] {
        assert_eq!(commits(line), wanted, "{line}");
    }
    assert_eq!(command("git log --oneline").commits, []);
    assert_eq!(command("echo 'git commit --amend'").commits, []);
    assert!(command("git push && gh pr create --fill").opens);
    assert!(!command("gh pr view 88").opens);
}

#[test]
fn commands_that_only_show_text() {
    for line in [
        "cat ci.log",
        "gh run view 123 --log-failed",
        "cd app && git show HEAD:notes/test.log",
        "grep -rn 'test result' logs | head -20",
        "hc read t7 --lines 100",
        "bash -c 'cat ci.log'",
    ] {
        assert!(command(line).shows_only, "{line}");
    }
    for line in [
        "cargo test | tail -5",
        "cd app && npm test",
        "git commit -m x && git log -1",
        "gh pr create --fill",
        "./check.sh",
        "",
    ] {
        assert!(!command(line).shows_only, "{line}");
    }
}

/// What the exit code of the whole says about one part.
#[test]
fn exit_codes_prove_only_what_decides_them() {
    let proves = |line: &str| {
        let starts = command(line).starts;
        starts.first().map(|start| (start.proven, start.blamed))
    };
    for (line, proven, blamed) in [
        ("cargo test", true, true),
        ("cd app && cargo test", true, true),
        ("cargo test && git commit -m x", true, false),
        ("cargo test; git status", false, false),
        ("cargo test | tail", false, false),
        ("cargo test || true", false, false),
    ] {
        assert_eq!(proves(line), Some((proven, blamed)), "{line}");
    }
}

#[test]
fn directories_are_relative_to_the_terminal() {
    for (line, wanted) in [
        ("cd web && npm test", Some("web")),
        ("cd /home/night/app/web && npm test", Some("web")),
        ("cd /home/night/app && npm test", None),
        ("cd web && cd .. && npm test", None),
        ("cd web && cd ui && npm test", Some("web/ui")),
        ("npm --prefix web test", Some("web")),
        ("cd /srv/other && npm test", Some("/srv/other")),
        ("npm test", None),
    ] {
        let starts = command(line).starts;
        let dir = starts.first().and_then(|start| start.scope.dir.as_deref());
        assert_eq!(dir, wanted, "{line}");
    }
}

#[test]
fn any_line_is_read_without_harm() {
    let deep = "sh -c \"".repeat(500);
    let long = "a ".repeat(100_000);
    let quotes = "\"$(".repeat(3_000);
    for line in [
        "",
        "'",
        "\"",
        "\\",
        "&",
        "|",
        "||",
        "&&",
        ";;",
        "<<",
        "<",
        ">",
        "cd",
        "cd ..",
        "npm",
        "git",
        "hc run",
        "uv run",
        "env",
        "timeout",
        "python3",
        "bash -c",
        "cargo test -p",
        "日本",
        "日本語'",
        &deep,
        &long,
        &quotes,
    ] {
        let read = command(line);
        assert!(read.starts.len() <= MAX_STEPS, "{}", line.len());
    }
    let argv: Vec<String> = vec!["cargo".to_owned(), "test".to_owned(), "a b".to_owned()];
    let run = Command::of(&argv, "x".to_owned(), "/srv/a", "/srv");
    assert_eq!(run.dir.as_deref(), Some("a"));
    assert_eq!(run.starts.len(), 1);
}
