//! Results of tests and builds, recognised by the summaries that common tools
//! print. Only a whole summary counts: a word such as `FAILED` in the middle
//! of a text is not a result. What they add up to is decided in `tally`.

use super::{
    scope::Detail,
    words::{count_before, leading_number},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Tests,
    Build,
}

/// One summary line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Summary {
    pub kind: Kind,
    pub tool: &'static str,
    pub ok: bool,
    pub passed: Option<u32>,
    pub failed: Option<u32>,
    /// Nothing of the same run follows this line.
    pub last: bool,
}

impl Summary {
    fn build(tool: &'static str, ok: bool, errors: Option<u32>) -> Self {
        Self {
            kind: Kind::Build,
            tool,
            ok,
            passed: None,
            failed: errors,
            last: true,
        }
    }

    fn tests(tool: &'static str, passed: Option<u32>, failed: Option<u32>) -> Self {
        Self {
            kind: Kind::Tests,
            tool,
            ok: failed.unwrap_or(0) == 0,
            passed,
            failed,
            last: true,
        }
    }

    /// A result known by the exit code alone.
    pub fn folded(kind: Kind, family: &'static str, ok: bool) -> Self {
        let tool = match family {
            "python" => "pytest",
            "node" => "npm",
            "xcode" => "xcodebuild",
            other => other,
        };
        Self {
            kind,
            ..Self::tests(tool, None, None).verdict(ok)
        }
    }

    fn verdict(mut self, ok: bool) -> Self {
        self.ok = ok;
        self
    }

    fn more(mut self) -> Self {
        self.last = false;
        self
    }
}

/// Reads one line without its gutter.
pub(super) fn summary(line: &str) -> Option<Summary> {
    let line = line.trim();
    // Every summary starts with one of few characters; most lines do not.
    let first = line.chars().next()?;
    match first {
        't' | 'F' | 'e' => cargo(line).or_else(|| words(line)),
        '=' | '0'..='9' => pytest(line).or_else(|| counted(line)),
        'S' => nextest(line),
        '*' => xcode(line),
        '✖' => {
            let rest = line[first.len_utf8()..].trim_start();
            let errors = leading_number(rest).filter(|_| rest.contains("problem"))?;
            Some(Summary::build("eslint", false, Some(errors)))
        }
        'ℹ' | '#' => node(line[first.len_utf8()..].trim_start()),
        _ => words(line),
    }
}

/// `ℹ fail 1`, the line of `node --test` that decides.
fn node(line: &str) -> Option<Summary> {
    let failed = line.strip_prefix("fail ")?.parse().ok()?;
    Some(Summary::tests("node", None, Some(failed)))
}

fn cargo(line: &str) -> Option<Summary> {
    if let Some(rest) = line.strip_prefix("test result: ") {
        let ok = rest.starts_with("ok.");
        if !ok && !rest.starts_with("FAILED.") {
            return None;
        }
        let summary = Summary::tests(
            "cargo",
            count_before(rest, "passed"),
            count_before(rest, "failed"),
        );
        return Some(summary.verdict(ok).more());
    }
    if line.starts_with("error: test failed, to rerun pass")
        || (line.starts_with("error: ") && line.contains(" target") && line.ends_with("failed:"))
    {
        return Some(Summary::tests("cargo", None, None).verdict(false));
    }
    if line.starts_with("error: could not compile ") {
        let errors = line
            .split_once(" due to ")
            .and_then(|(_, rest)| {
                leading_number(rest.trim_start_matches("previous "))
                    .or_else(|| rest.starts_with("1 ").then_some(1))
            })
            .or_else(|| line.contains("due to previous error").then_some(1));
        return Some(Summary::build("cargo", false, errors));
    }
    // `cargo build`, `check`, `clippy`; before tests it announces their build.
    if line.starts_with("Finished `") && line.contains(" target(s) in ") {
        return Some(Summary::build("cargo", true, None));
    }
    None
}

fn nextest(line: &str) -> Option<Summary> {
    let rest = line.strip_prefix("Summary [")?;
    let (_, counts) = rest.split_once(" run: ")?;
    Some(Summary::tests(
        "nextest",
        count_before(counts, "passed"),
        count_before(counts, "failed"),
    ))
}

/// `===== 1 failed, 11 passed in 0.12s =====`, or the same without the marks.
fn pytest(line: &str) -> Option<Summary> {
    let marked = line.starts_with("==");
    let inner = line.trim_matches('=').trim();
    let (counts, time) = inner.rsplit_once(" in ")?;
    // `0.12s`, and `61.20s (0:01:01)` when it took longer than a minute.
    let seconds = time.split(' ').next()?.strip_suffix('s')?;
    seconds.parse::<f64>().ok()?;
    let passed = count_before(counts, "passed");
    let failed = count_before(counts, "failed");
    let errors = count_before(counts, "error").or_else(|| count_before(counts, "errors"));
    if passed.is_none() && failed.is_none() && errors.is_none() {
        return None;
    }
    // Without the marks, demand that the counts are all there is.
    let plain = counts
        .split([',', ' '])
        .filter(|word| !word.is_empty())
        .all(|word| word.parse::<u32>().is_ok() || word.chars().all(|c| c.is_ascii_lowercase()));
    if !marked && !plain {
        return None;
    }
    let bad = failed.unwrap_or(0).saturating_add(errors.unwrap_or(0));
    Some(Summary::tests("pytest", passed.or(Some(0)), Some(bad)))
}

/// Tools that begin with the number of tests.
fn counted(line: &str) -> Option<Summary> {
    if line.contains(" example") && line.contains(" failure") {
        let all = leading_number(line)?;
        let failed = count_before(line, "failure").or_else(|| count_before(line, "failures"))?;
        return Some(Summary::tests(
            "rspec",
            Some(all.saturating_sub(failed)),
            Some(failed),
        ));
    }
    if line.contains("% tests passed, ") {
        let (_, rest) = line.split_once(", ")?;
        let failed = leading_number(rest)?;
        let all = rest
            .rsplit(' ')
            .next()
            .and_then(|word| word.parse::<u32>().ok())?;
        return Some(Summary::tests(
            "ctest",
            Some(all.saturating_sub(failed)),
            Some(failed),
        ));
    }
    None
}

fn xcode(line: &str) -> Option<Summary> {
    let word = line.strip_prefix("** ")?.split(" **").next()?;
    Some(match word {
        "TEST FAILED" | "TEST EXECUTE FAILED" => {
            Summary::tests("xcodebuild", None, None).verdict(false)
        }
        "TEST SUCCEEDED" | "TEST EXECUTE SUCCEEDED" => Summary::tests("xcodebuild", None, None),
        "BUILD FAILED" | "TEST BUILD FAILED" | "ARCHIVE FAILED" => {
            Summary::build("xcodebuild", false, None)
        }
        "BUILD SUCCEEDED" | "TEST BUILD SUCCEEDED" | "ARCHIVE SUCCEEDED" => {
            Summary::build("xcodebuild", true, None)
        }
        _ => return None,
    })
}

/// Tools whose summary starts with a word of its own.
fn words(line: &str) -> Option<Summary> {
    // jest: `Tests:       1 failed, 12 passed, 13 total`
    if let Some(counts) = line.strip_prefix("Tests:")
        && counts.contains(" total")
    {
        return Some(Summary::tests(
            "jest",
            count_before(counts, "passed"),
            count_before(counts, "failed"),
        ));
    }
    // vitest: `Tests  1 failed | 12 passed (13)`
    if let Some(counts) = line.strip_prefix("Tests  ")
        && counts.ends_with(')')
        && (counts.contains("passed") || counts.contains("failed"))
    {
        return Some(Summary::tests(
            "vitest",
            count_before(counts, "passed"),
            count_before(counts, "failed"),
        ));
    }
    if let Some(rest) = line.strip_prefix("ok ")
        && let Some(package) = rest.split_whitespace().next()
        && (ends_in_seconds(rest) || rest.ends_with("(cached)") || rest.contains("coverage:"))
        && (package.contains('/') || package.contains('.') || rest.contains('\t'))
    {
        return Some(Summary::tests("go", None, None).more());
    }
    // `FAIL  example.org/clock  0.01s`, with tabs that the screen made blanks.
    let package = line.strip_prefix("FAIL").is_some_and(|rest| {
        rest.starts_with(['\t', ' ']) && (ends_in_seconds(rest) || rest.ends_with(" failed]"))
    });
    if line == "FAIL" || package {
        return Some(Summary::tests("go", None, None).verdict(false).more());
    }
    if line.starts_with("--- FAIL: ") && line.ends_with("s)") {
        return Some(Summary::tests("go", None, None).verdict(false).more());
    }
    if let Some(rest) = line.strip_prefix("Executed ")
        && rest.contains(" test")
        && rest.contains(" failure")
    {
        let all = leading_number(rest)?;
        let failed = count_before(rest, "failure").or_else(|| count_before(rest, "failures"))?;
        return Some(
            Summary::tests("xctest", Some(all.saturating_sub(failed)), Some(failed)).more(),
        );
    }
    if line.starts_with("FAILED (") && (line.contains("failures=") || line.contains("errors=")) {
        let sum = line
            .trim_end_matches(')')
            .split(['(', ',', ' '])
            .filter_map(|part| part.split_once('='))
            .filter(|(what, _)| matches!(*what, "failures" | "errors"))
            .filter_map(|(_, count)| count.parse::<u32>().ok())
            .fold(0_u32, u32::saturating_add);
        return Some(Summary::tests("unittest", None, Some(sum)));
    }
    if line.starts_with("make: *** ") || (line.starts_with("make[") && line.contains("]: *** ")) {
        return Some(Summary::build("make", false, None));
    }
    // just: `error: Recipe `test` failed on line 5 with exit code 101`
    if line.starts_with("error: Recipe `") && line.contains("` failed ") {
        return Some(Summary::build("just", false, None));
    }
    if line.starts_with("npm ERR! code ") || line.starts_with("npm error code ") {
        return Some(Summary::build("npm", false, None));
    }
    if let Some(rest) = line.strip_prefix("Found ")
        && rest.contains(" error")
        && (rest.ends_with('.') || rest.contains(" in ") || rest.contains("Watching"))
    {
        let errors = leading_number(rest)?;
        return Some(Summary::build("tsc", errors == 0, Some(errors)));
    }
    if line.starts_with("BUILD SUCCESSFUL in ") {
        return Some(Summary::build("gradle", true, None));
    }
    if line.starts_with("BUILD FAILED in ") {
        return Some(Summary::build("gradle", false, None));
    }
    if line.starts_with("ninja: build stopped:") {
        return Some(Summary::build("ninja", false, None));
    }
    // unittest says how many ran, and only then `OK` or `FAILED (...)`.
    if let Some(rest) = line.strip_prefix("Ran ")
        && let Some((count, _)) = rest.split_once(" in ")
        && (count.ends_with(" tests") || count.ends_with(" test"))
    {
        return Some(Summary::tests("unittest", leading_number(count), None).more());
    }
    None
}

/// `0.012s` at the end of a line, as go prints it.
fn ends_in_seconds(line: &str) -> bool {
    line.split_whitespace()
        .next_back()
        .and_then(|word| word.strip_suffix('s'))
        .is_some_and(|seconds| seconds.parse::<f64>().is_ok())
}

/// Tools whose results are about the same tests: what fails with one of them
/// can be shown to pass with another.
pub(super) fn family(tool: &'static str) -> &'static str {
    match tool {
        "cargo" | "nextest" => "cargo",
        "pytest" | "unittest" => "python",
        "jest" | "vitest" | "npm" | "eslint" | "tsc" => "node",
        "xcodebuild" | "xctest" => "xcode",
        other => other,
    }
}

/// Tools that say nothing when all is well.
pub(super) fn is_quiet(tool: &str) -> bool {
    matches!(tool, "make" | "just" | "npm" | "eslint" | "tsc" | "ninja")
}

/// Tools that run others and fail when those do.
pub(super) fn is_wrapper(tool: &str) -> bool {
    matches!(tool, "make" | "just" | "npm")
}

/// The name of a test, a file or a target that a line says has failed.
pub(super) fn detail(line: &str) -> Option<Detail> {
    let line = line.trim();
    let test = |name: &str| (!name.is_empty()).then(|| Detail::Test(name.to_owned()));
    // cargo: `test parser::short ... FAILED`
    if let Some(rest) = line.strip_prefix("test ") {
        return test(rest.strip_suffix(" ... FAILED")?);
    }
    if let Some(rest) = line.strip_prefix("error: test failed, to rerun pass `") {
        return Some(Detail::Target(rest.trim_end_matches('`').to_owned()));
    }
    // TAP, of node, bats and others: `not ok 3 - numbers follow the definitions`
    if let Some(rest) = line.strip_prefix("not ok ") {
        let (_, name) = rest.split_once(" - ")?;
        return test(name.split(" # ").next()?.trim());
    }
    // node: `✖ numbers follow the definitions (1.27ms)`
    if let Some(rest) = line.strip_prefix("✖ ")
        && let Some((name, time)) = rest.rsplit_once(" (")
        && time.ends_with("ms)")
    {
        return test(name.trim());
    }
    // The list below `error: 2 targets failed:`
    if let Some(rest) = line.strip_prefix("`-")
        && let Some(target) = rest.strip_suffix('`')
    {
        return Some(Detail::Target(format!("-{target}")));
    }
    // pytest: `FAILED tests/test_api.py::test_name - KeyError: 'user'`
    if let Some(rest) = line
        .strip_prefix("FAILED ")
        .or_else(|| line.strip_prefix("ERROR "))
    {
        let name = rest.split(" - ").next()?.trim();
        return name.contains("::").then(|| test(name)).flatten();
    }
    if let Some(rest) = line.strip_prefix("--- FAIL: ") {
        return test(rest.split(" (").next()?);
    }
    if let Some(rest) = line.strip_prefix("FAIL") {
        // nextest: `FAIL [   0.005s] recall::bin tests::name`
        if let Some((_, name)) = rest
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("] "))
        {
            return test(name.split_whitespace().next_back()?);
        }
        // go: `FAIL  example.org/clock  0.01s`; jest: `FAIL src/a.test.ts`
        let path = rest
            .strip_prefix(['\t', ' '])?
            .split_whitespace()
            .next()
            .unwrap_or_default();
        return (path.contains('/') || path.contains('.')).then(|| Detail::Path(path.to_owned()));
    }
    None
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
