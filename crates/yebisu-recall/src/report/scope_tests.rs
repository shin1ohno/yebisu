use super::*;
use crate::report::command::Command;

fn scope(line: &str) -> Scope {
    let command = Command::read(line, "/home/night/app");
    match command.starts.into_iter().next() {
        Some(start) => start.scope,
        None => panic!("runs nothing: {line}"),
    }
}

/// Whether `later` passing makes good what `earlier` had shown to fail.
fn mended(earlier: &str, details: &[Detail], later: &str) -> bool {
    let mut failure = Failure::new(scope(earlier));
    details.iter().for_each(|detail| failure.add(detail));
    scope(later).mends(&mut failure)
}

fn test(name: &str) -> Detail {
    Detail::Test(name.to_owned())
}

fn path(name: &str) -> Detail {
    Detail::Path(name.to_owned())
}

fn target(name: &str) -> Detail {
    Detail::Target(name.to_owned())
}

#[test]
fn the_same_or_a_wider_run_mends() {
    for (earlier, later) in [
        ("cargo test", "cargo test"),
        ("cargo test -p a", "cargo test"),
        ("cargo test -p a", "cargo test --locked -p a -- --nocapture"),
        ("cargo test short", "cargo test short"),
        ("cargo test -p a --lib", "cargo nextest run -p a"),
        ("cargo test --features x", "cargo test --all-features"),
        ("cd web && npm test", "npm test"),
        ("pytest tests/test_api.py", "pytest -q"),
        ("pytest -q", "pytest --lf"),
        ("go test ./clock", "go test ./..."),
        ("npm test", "npx vitest run"),
        ("cargo test", "just check"),
        ("npm run test:unit", "npm run test:unit"),
    ] {
        assert!(mended(earlier, &[], later), "{earlier}, then {later}");
    }
}

#[test]
fn a_narrower_run_does_not() {
    for (earlier, later) in [
        ("cargo test --workspace", "cargo test -p helpers"),
        ("cargo test", "cargo test short"),
        ("cargo test", "cargo test --lib"),
        ("cargo test", "cargo test -- --skip slow"),
        ("cargo test --features x", "cargo test"),
        ("npm test", "cd web && npm test"),
        ("cd api && npm test", "cd web && npm test"),
        ("pytest", "pytest tests/test_other.py"),
        ("pytest", "pytest --ignore tests/test_api.py"),
        ("go test ./...", "go test ./other"),
        ("go test ./...", "go test"),
        ("npm test", "npm run test:unit"),
        ("just test", "just test-ios"),
        ("npx vitest run", "npx vitest run src/other.test.ts"),
    ] {
        assert!(!mended(earlier, &[], later), "{earlier}, then {later}");
    }
}

/// When the output says what failed, running just that is enough.
#[test]
fn a_run_of_what_had_failed_mends() {
    let clock = [test("TestNext"), path("example.invalid/clock")];
    let api = [test("tests/test_api.py::test_name")];
    let parser = [test("parser::tests::short"), target("-p a --lib")];
    for (earlier, details, later, wanted) in [
        ("cargo test", &parser[..], "cargo test -p a", true),
        ("cargo test", &parser, "cargo test -p a short", true),
        ("cargo test", &parser, "cargo test -p b", false),
        ("cargo test", &parser, "cargo test -p a long", false),
        ("pytest", &api, "pytest tests/test_api.py", true),
        ("pytest", &api, "pytest tests/test_api.py::test_name", true),
        ("pytest", &api, "pytest -k test_name", true),
        ("pytest", &api, "pytest tests/test_db.py", false),
        ("go test ./...", &clock, "go test ./clock", true),
        (
            "go test ./...",
            &clock,
            "go test ./clock -run '^TestNext$'",
            true,
        ),
        (
            "go test ./...",
            &clock,
            "go test ./... -run TestOther",
            false,
        ),
        ("go test ./...", &clock, "cd clock && go test ./...", true),
        ("go test ./...", &clock, "cd zone && go test ./...", false),
    ] {
        assert_eq!(
            mended(earlier, details, later),
            wanted,
            "{earlier}, then {later}"
        );
    }
}

/// One after the other counts, and a list too long to remember does not.
#[test]
fn failures_are_mended_piece_by_piece() {
    let mut failure = Failure::new(scope("cargo test"));
    failure.add(&test("a::one"));
    failure.add(&test("b::two"));
    assert!(!scope("cargo test one").mends(&mut failure));
    assert!(scope("cargo test two").mends(&mut failure));

    let mut many = Failure::new(scope("cargo test"));
    (0..=MAX_NAMES).for_each(|at| many.add(&test(&format!("a::t{at}"))));
    assert!(!scope("cargo test a::t").mends(&mut many));
    assert!(scope("cargo test").mends(&mut many));
}

/// `cd web` in one command, `npm test` in the next: some shells stay there.
#[test]
fn a_shell_may_have_stayed_in_a_directory() {
    let mut there = scope("npm test");
    there.maybe = Some("web".to_owned());
    assert!(scope("cd web && npm test").mends(&mut Failure::new(there.clone())));
    assert!(!scope("cd api && npm test").mends(&mut Failure::new(there)));
}
