use super::*;

fn read(line: &str) -> Summary {
    summary(line).unwrap_or_else(|| panic!("not recognised: {line}"))
}

/// Lines as the tools print them, tabs already blanks where a screen has none.
#[test]
fn summaries_of_the_common_runners() {
    let cases = [
        (
            "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s",
            "cargo",
            true,
            Some(12),
        ),
        (
            "test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s",
            "cargo",
            false,
            Some(11),
        ),
        (
            "error: test failed, to rerun pass `-p yebisu --lib`",
            "cargo",
            false,
            None,
        ),
        ("error: 2 targets failed:", "cargo", false, None),
        (
            "Summary [   0.512s] 10 tests run: 9 passed, 1 failed, 0 skipped",
            "nextest",
            false,
            Some(9),
        ),
        (
            "========================= 3 failed, 10 passed in 0.12s =========================",
            "pytest",
            false,
            Some(10),
        ),
        ("13 passed in 0.04s", "pytest", true, Some(13)),
        (
            "2 failed, 11 passed, 1 warning in 61.20s (0:01:01)",
            "pytest",
            false,
            Some(11),
        ),
        ("===== 1 error in 0.50s =====", "pytest", false, Some(0)),
        (
            "Tests:       1 failed, 12 passed, 13 total",
            "jest",
            false,
            Some(12),
        ),
        ("Tests:       13 passed, 13 total", "jest", true, Some(13)),
        (
            "Tests  1 failed | 12 passed (13)",
            "vitest",
            false,
            Some(12),
        ),
        ("Tests  13 passed (13)", "vitest", true, Some(13)),
        (
            "ok         example.invalid/clock   0.006s",
            "go",
            true,
            None,
        ),
        ("ok  \texample.invalid/clock\t(cached)", "go", true, None),
        (
            "FAIL       example.invalid/clock [build failed]",
            "go",
            false,
            None,
        ),
        ("FAIL\texample.invalid/clock\t0.003s", "go", false, None),
        ("--- FAIL: TestNext (0.00s)", "go", false, None),
        ("** TEST FAILED **", "xcodebuild", false, None),
        ("** TEST SUCCEEDED ** [12.3 sec]", "xcodebuild", true, None),
        (
            "Executed 12 tests, with 1 failure (0 unexpected) in 0.2 (0.3) seconds",
            "xctest",
            false,
            Some(11),
        ),
        ("10 examples, 1 failure", "rspec", false, Some(9)),
        (
            "80% tests passed, 1 tests failed out of 5",
            "ctest",
            false,
            Some(4),
        ),
        ("FAILED (failures=1, errors=2)", "unittest", false, None),
    ];
    for (line, tool, ok, passed) in cases {
        let read = read(line);
        assert_eq!(
            (read.kind, read.tool, read.ok, read.passed),
            (Kind::Tests, tool, ok, passed),
            "{line}"
        );
    }
}

#[test]
fn summaries_of_builds() {
    let cases = [
        (
            "error: could not compile `yebisu` (lib) due to 3 previous errors; 1 warning emitted",
            "cargo",
            false,
            Some(3),
        ),
        (
            "error: could not compile `yebisu` (lib) due to 1 previous error",
            "cargo",
            false,
            Some(1),
        ),
        (
            "Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.04s",
            "cargo",
            true,
            None,
        ),
        ("make: *** [Makefile:3: all] Error 2", "make", false, None),
        ("make[1]: *** [all] Error 1", "make", false, None),
        ("npm ERR! code ELIFECYCLE", "npm", false, None),
        ("npm error code 1", "npm", false, None),
        ("Found 3 errors in 2 files.", "tsc", false, Some(3)),
        (
            "Found 0 errors. Watching for file changes.",
            "tsc",
            true,
            Some(0),
        ),
        (
            "✖ 3 problems (3 errors, 0 warnings)",
            "eslint",
            false,
            Some(3),
        ),
        ("** BUILD FAILED **", "xcodebuild", false, None),
        ("BUILD SUCCESSFUL in 3s", "gradle", true, None),
    ];
    for (line, tool, ok, errors) in cases {
        let read = read(line);
        assert_eq!(
            (read.kind, read.tool, read.ok, read.failed),
            (Kind::Build, tool, ok, errors),
            "{line}"
        );
    }
}

#[test]
fn words_are_not_results() {
    for line in [
        "",
        "the test result: ok. was printed",
        "FAILED to connect",
        "FAILURE",
        "error: test names must be unique",
        "Tests are run nightly",
        "ok then, let us go",
        "Found 3 files",
        "10 passed the river in 3 boats",
        "=== RUN TestNext",
        "12:30 passed in silence",
        "Executed the plan",
        // go and jest begin alike.
        "FAIL  tests/api.test.ts > lists all users",
        "ok lib/path as it stands",
    ] {
        assert_eq!(summary(line), None, "{line}");
    }
}

#[test]
fn names_of_what_failed() {
    let test = |name: &str| Some(Detail::Test(name.to_owned()));
    let path = |name: &str| Some(Detail::Path(name.to_owned()));
    let target = |name: &str| Some(Detail::Target(name.to_owned()));
    for (line, wanted) in [
        ("test parser::short ... FAILED", test("parser::short")),
        ("test parser::short ... ok", None),
        (
            "FAILED tests/test_api.py::test_name - KeyError: 'user'",
            test("tests/test_api.py::test_name"),
        ),
        ("FAILED to connect", None),
        ("--- FAIL: TestNext (0.00s)", test("TestNext")),
        (
            "FAIL\texample.invalid/clock\t0.003s",
            path("example.invalid/clock"),
        ),
        ("FAIL src/a.test.ts", path("src/a.test.ts")),
        ("FAIL", None),
        (
            "FAIL [   0.005s] recall::bin/yr tests::name",
            test("tests::name"),
        ),
        (
            "error: test failed, to rerun pass `-p a --lib`",
            target("-p a --lib"),
        ),
        ("`-p a --test b`", target("-p a --test b")),
        (
            "✖ numbers follow the order (1.27ms)",
            test("numbers follow the order"),
        ),
        ("✖ 3 problems (3 errors, 0 warnings)", None),
        (
            "not ok 3 - numbers follow the order # time=2ms",
            test("numbers follow the order"),
        ),
        ("ok 3 - numbers follow the order", None),
    ] {
        assert_eq!(detail(line), wanted, "{line}");
    }
}

/// Node counts each kind in a line of its own.
#[test]
fn node_counts_what_failed() {
    for line in ["ℹ fail 2", "# fail 2"] {
        let read = read(line);
        assert_eq!((read.tool, read.ok, read.failed), ("node", false, Some(2)));
    }
    assert!(read("ℹ fail 0").ok);
    for line in [
        "ℹ pass 7",
        "# fail",
        "# failing tests",
        "✖ numbers follow (1.2ms)",
    ] {
        assert_eq!(summary(line), None, "{line}");
    }
}

/// `cargo test filtre` passes and proves nothing.
#[test]
fn a_run_of_no_test_is_known_as_one() {
    assert_eq!(read("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out; finished in 0.00s").passed, Some(0));
    assert_eq!(read("13 passed in 0.04s").passed, Some(13));
    assert_eq!(read("ok  \texample.invalid/clock\t(cached)").passed, None);
}
