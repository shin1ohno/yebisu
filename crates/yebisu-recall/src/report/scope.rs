//! How much a run covers: which directory, packages, files and tests. A run
//! that passes makes an earlier failure good only when it ran what had failed.

use super::runs::Kind;

/// Failed tests remembered by name; of a run with more, only a run that is as
/// wide says that they pass now.
const MAX_NAMES: usize = 64;

/// What a command line asked a tool to run. An empty one is everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Scope {
    /// Below the terminal's directory, or an absolute path elsewhere.
    pub dir: Option<String>,
    /// Where an earlier command had gone: some shells stay there.
    pub maybe: Option<String>,
    /// Packages and targets, `-p a` and `--lib`: every one narrows the run.
    select: Vec<String>,
    /// Files and packages by path: any of them is run.
    paths: Vec<String>,
    /// Filters by a test's name.
    names: Vec<String>,
    /// What has to be switched on for some tests to exist.
    config: Vec<String>,
    /// `pytest --last-failed` runs just what had failed.
    last_failed: bool,
    /// Nobody saw the command, or it was a script.
    pub unknown: bool,
}

/// What failed in one run, as far as its output named it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Failure {
    pub scope: Scope,
    tests: Vec<String>,
    paths: Vec<String>,
    /// There were more names than are kept.
    more: bool,
    targeted: bool,
}

/// A name that a tool printed about a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Detail {
    Test(String),
    /// A file or a package.
    Path(String),
    /// What to pass to cargo to see it again: `-p a --lib`.
    Target(String),
}

impl Scope {
    pub fn unknown() -> Self {
        Self {
            unknown: true,
            ..Self::default()
        }
    }

    /// Whether everything is run that a command of this kind can run.
    pub fn is_whole(&self) -> bool {
        self.select.is_empty() && self.paths.is_empty() && self.names.is_empty()
    }

    /// Takes away from a failure what a run of this scope made good, and
    /// tells whether nothing is left of it.
    pub fn mends(&self, failure: &mut Failure) -> bool {
        let failed = &failure.scope;
        if !self.runs_in(failure) {
            return false;
        }
        if self.last_failed {
            return true;
        }
        let narrower = self.select.iter().any(|one| !failed.select.contains(one));
        let all = self.config.iter().any(|one| one == "--all-features");
        let lacks = failed
            .config
            .iter()
            .any(|one| !(self.config.contains(one) || all && one.starts_with("--feature")));
        if narrower || lacks {
            return false;
        }
        let same = |mine: &[String], theirs: &[String]| {
            mine.is_empty() || (!theirs.is_empty() && theirs.iter().all(|one| mine.contains(one)))
        };
        let paths = same(&self.paths, &failed.paths);
        let names = same(&self.names, &failed.names);
        if paths && names {
            return true;
        }
        if failure.more {
            return false;
        }
        // Tools that name a file with each test need no list of their own.
        let by_path = !failure.paths.is_empty();
        if !paths {
            let list = if by_path {
                &mut failure.paths
            } else {
                &mut failure.tests
            };
            let reached = |name: &String| self.paths.iter().any(|path| matches(path, name));
            if names {
                let any = !list.is_empty();
                list.retain(|name| !reached(name));
                return any && list.is_empty();
            }
            if list.is_empty() || !list.iter().all(reached) {
                return false;
            }
        }
        let any = !failure.tests.is_empty();
        failure
            .tests
            .retain(|test| !self.names.iter().any(|name| matches(name, test)));
        any && failure.tests.is_empty()
    }

    fn runs_in(&self, failure: &Failure) -> bool {
        let Some(dir) = &self.dir else {
            return true;
        };
        match &failure.scope.dir {
            Some(failed) => failed
                .strip_prefix(dir.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/')),
            None => {
                let named = &failure.paths;
                failure.scope.maybe.as_ref() == Some(dir)
                    || (!failure.more
                        && !named.is_empty()
                        && named.iter().all(|path| matches(dir, path)))
            }
        }
    }

    pub fn cargo(words: &[&str]) -> Self {
        let mut scope = Self::default();
        let mut sub = false;
        let mut behind = false;
        let mut words = Flags(words);
        while let Some((flag, value)) = words.next() {
            match flag {
                "--" => behind = true,
                "-p" | "--package" => scope.select.push(format!("-p {}", words.value(value))),
                "--test" | "--bin" | "--example" | "--bench" | "--exclude" | "--skip" | "-E"
                | "--filterset" => {
                    scope.select.push(format!("{flag} {}", words.value(value)));
                }
                "--lib" | "--bins" | "--tests" | "--examples" | "--benches" | "--doc"
                | "--ignored" => scope.select.push(flag.to_owned()),
                "-F" | "--features" | "--target" => {
                    let flag = if flag == "-F" { "--features" } else { flag };
                    scope.config.push(format!("{flag} {}", words.value(value)));
                }
                "--all-features" => scope.config.push(flag.to_owned()),
                "--manifest-path" => {
                    let path = words.value(value);
                    scope.dir = path.rsplit_once('/').map(|(dir, _)| dir.to_owned());
                }
                "-C" => scope.dir = Some(words.value(value).to_owned()),
                "--target-dir" | "--profile" | "-j" | "--jobs" | "--message-format" | "--color"
                | "--config" | "-Z" | "--test-threads" | "--format" => {
                    words.value(value);
                }
                flag if flag.starts_with(['-', '+']) => {}
                // `test`, and `nextest run`
                _ if !sub => sub = true,
                "run" if !behind && scope.is_whole() => {}
                filter => scope.names.push(filter.to_owned()),
            }
        }
        scope
    }

    pub fn go(words: &[&str]) -> Self {
        let mut scope = Self::default();
        let mut packages = 0;
        let mut words = Flags(words);
        while let Some((flag, value)) = words.next() {
            match flag {
                "-run" | "--run" => scope.names.push(words.value(value).to_owned()),
                "-skip" | "-short" => scope.select.push(flag.to_owned()),
                "-tags" => scope.config.push(format!("-tags {}", words.value(value))),
                "-C" => scope.dir = Some(words.value(value).to_owned()),
                "-count" | "-timeout" | "-parallel" | "-cpu" | "-p" | "-o" | "-bench"
                | "-coverprofile" => {
                    words.value(value);
                }
                "test" if packages == 0 => packages = 1,
                flag if flag.starts_with('-') => {}
                "./..." | "all" => packages = 3,
                package => {
                    packages = packages.max(2);
                    scope.paths.push(package.to_owned());
                }
            }
        }
        // Without a package it is only the one of the directory.
        if packages < 2 {
            scope.paths.push(".".to_owned());
        } else if packages == 3 {
            scope.paths.clear();
        }
        scope
    }

    pub fn pytest(words: &[&str]) -> Self {
        let mut scope = Self::default();
        let mut words = Flags(words);
        while let Some((flag, value)) = words.next() {
            match flag {
                "-k" => scope.names.push(words.value(value).to_owned()),
                "-m" | "--ignore" | "--deselect" => {
                    scope.select.push(format!("{flag} {}", words.value(value)));
                }
                "--lf" | "--last-failed" => scope.last_failed = true,
                "--rootdir" => scope.dir = Some(words.value(value).to_owned()),
                "-n" | "-p" | "-c" | "-W" | "-o" | "-r" | "--tb" | "--cov" | "--maxfail"
                | "--durations" | "--junitxml" | "--timeout" => {
                    words.value(value);
                }
                flag if flag.starts_with('-') => {}
                "." => {}
                path => scope.paths.push(path.to_owned()),
            }
        }
        scope
    }

    /// Tools whose arguments are not known in detail: each narrows the run.
    pub fn arguments(words: &[&str]) -> Self {
        Self {
            select: words
                .iter()
                .filter(|word| !matches!(**word, "test" | "build" | "check" | "discover"))
                .filter(|word| !word.starts_with("-j") && !matches!(**word, "-v" | "-q"))
                .map(|word| (*word).to_owned())
                .collect(),
            ..Self::default()
        }
    }

    /// `make test`, `just check`: what they run is named after what it is.
    pub fn recipe(words: &[&str]) -> (Kind, Self) {
        let mut scope = Self::default();
        let mut kind = None;
        let mut words = Flags(words);
        while let Some((flag, value)) = words.next() {
            match flag {
                "-C" | "--directory" => scope.dir = Some(words.value(value).to_owned()),
                "-f" | "--justfile" | "-j" => {
                    words.value(value);
                }
                flag if flag.starts_with('-') || value.is_some() => {}
                "test" | "tests" | "check" | "ci" | "all" | "verify" => {
                    kind = Some(Kind::Tests);
                }
                name => {
                    let tests = ["test", "check", "ci"]
                        .iter()
                        .any(|word| name.starts_with(word));
                    let one = if tests { Kind::Tests } else { Kind::Build };
                    kind.get_or_insert(one);
                    scope.select.push(name.to_owned());
                }
            }
        }
        (kind.unwrap_or(Kind::Build), scope)
    }
}

impl Failure {
    pub fn new(scope: Scope) -> Self {
        Self {
            scope,
            ..Self::default()
        }
    }

    pub fn add(&mut self, detail: &Detail) {
        let (list, name) = match detail {
            Detail::Test(name) => (&mut self.tests, name),
            Detail::Path(name) => (&mut self.paths, name),
            Detail::Target(target) => {
                self.target(target);
                return;
            }
        };
        if list.contains(name) {
            return;
        }
        if list.len() < MAX_NAMES {
            list.push(name.clone());
        } else {
            self.more = true;
        }
    }

    /// Whether cargo has said yet which target it was.
    pub fn is_open(&self) -> bool {
        !self.targeted
    }

    fn target(&mut self, target: &str) {
        let words: Vec<&str> = std::iter::once("test")
            .chain(target.split_whitespace())
            .collect();
        for one in Scope::cargo(&words).select {
            if !self.scope.select.contains(&one) {
                self.scope.select.push(one);
            }
        }
        self.targeted = true;
    }
}

/// Whether a filter on a command line reaches a test, a file or a package.
/// Tools differ in how they compare; that the words occur is common to all.
fn matches(filter: &str, name: &str) -> bool {
    let filter = filter
        .trim_start_matches("./")
        .trim_end_matches("...")
        .trim_matches(['^', '$', '/', '"', '\'']);
    !filter.is_empty() && filter != "." && name.contains(filter)
}

/// Goes through arguments: `--flag value`, `--flag=value` and plain words.
struct Flags<'a, 'b>(&'b [&'a str]);

impl<'a> Flags<'a, '_> {
    fn next(&mut self) -> Option<(&'a str, Option<&'a str>)> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(match first.split_once('=') {
            Some((flag, value)) if flag.starts_with('-') => (flag, Some(value)),
            _ => (first, None),
        })
    }

    /// The value of the flag just read, which may be the next word.
    fn value(&mut self, inline: Option<&'a str>) -> &'a str {
        inline.unwrap_or_else(|| match self.0.split_first() {
            Some((value, rest)) => {
                self.0 = rest;
                value
            }
            None => "",
        })
    }
}

pub(super) mod node {
    //! The tools of JavaScript projects.
    use super::{Flags, Kind, Scope};

    /// `vitest run src/a.test.ts -t name`
    pub fn tests(words: &[&str]) -> Scope {
        let mut scope = Scope::default();
        let mut words = Flags(words);
        while let Some((flag, value)) = words.next() {
            match flag {
                "-t" | "--testNamePattern" | "--grep" | "-g" => {
                    scope.names.push(words.value(value).to_owned());
                }
                "--project" | "--filter" | "-F" | "--workspace" | "-w" | "--shard" => {
                    scope.select.push(format!("{flag} {}", words.value(value)));
                }
                "--config" | "-c" | "--reporter" => {
                    words.value(value);
                }
                "--prefix" | "--dir" | "-C" => scope.dir = Some(words.value(value).to_owned()),
                flag if flag.starts_with('-') => {}
                "run" | "watch" | "test" => {}
                path => scope.paths.push(path.to_owned()),
            }
        }
        scope
    }

    /// `npm run test:unit -- src/a.test.ts`: what a script of the project is
    /// for is known by its name.
    pub fn script(words: &[&str]) -> Option<(Kind, Scope)> {
        let mut at = 0;
        let mut dir = None;
        let mut select = Vec::new();
        let mut name = None;
        while let Some(word) = words.get(at) {
            at += 1;
            match *word {
                "--prefix" | "--dir" | "-C" => {
                    dir = words.get(at).map(|word| (*word).to_owned());
                    at += 1;
                }
                "--filter" | "-F" | "--workspace" | "-w" => {
                    select.push(format!(
                        "{word} {}",
                        words.get(at).copied().unwrap_or_default()
                    ));
                    at += 1;
                }
                "run" | "run-script" | "workspaces" | "foreach" => {}
                word if word.starts_with('-') => {}
                word => {
                    name = Some(word);
                    break;
                }
            }
        }
        let name = if name == Some("t") { "test" } else { name? };
        let starts = |words: &[&str]| words.iter().any(|word| name.starts_with(word));
        let kind = if starts(&["test", "check", "ci", "verify", "e2e", "vitest", "jest"]) {
            Kind::Tests
        } else if starts(&["build", "lint", "compile", "typecheck", "tsc", "eslint"]) {
            Kind::Build
        } else {
            return None;
        };
        let mut scope = tests(&words[at..]);
        scope.dir = dir;
        scope.select.extend(select);
        if !matches!(name, "test" | "check" | "ci" | "build" | "vitest" | "jest") {
            scope.select.push(name.to_owned());
        }
        Some((kind, scope))
    }
}

/// `xcodebuild test -only-testing:Tests/A`, `swift test --filter A`
pub(super) fn xcode(words: &[&str]) -> Option<(Kind, Scope)> {
    let tests = words
        .iter()
        .any(|word| matches!(*word, "test" | "test-without-building"));
    let builds = words
        .iter()
        .any(|word| matches!(*word, "build" | "archive" | "build-for-testing"));
    if !tests && !builds {
        return None;
    }
    let mut scope = Scope::default();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if word.starts_with("-only-testing") || word.starts_with("-skip-testing") {
            scope.select.push((*word).to_owned());
        } else if matches!(*word, "-scheme" | "-testPlan" | "--filter" | "--skip") {
            scope.select.push(format!(
                "{word} {}",
                rest.next().copied().unwrap_or_default()
            ));
        }
    }
    let kind = if tests { Kind::Tests } else { Kind::Build };
    Some((kind, scope))
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;
