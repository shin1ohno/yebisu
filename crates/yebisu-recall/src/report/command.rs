//! What a command line runs: which tests or builds, in which directory and how
//! many of them; whether it commits, or only shows text that exists already.
//!
//! A command is read as a shell reads it. Words inside quotes are arguments,
//! whatever they say: `git commit -m 'Add a test'` runs no test.

use super::{
    runs::Kind,
    scope::{Scope, node, xcode},
    words::{self, base_name},
};

/// Bytes of a command line that are read. What stands behind them is arguments.
const MAX_LINE: usize = 4096;
/// `sh -c "sh -c ..."` is followed this deep.
const MAX_DEPTH: usize = 4;
const MAX_STEPS: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Command {
    /// As it was shown.
    pub line: String,
    /// The tests and builds that it starts.
    pub starts: Vec<Start>,
    /// It only shows text: a log of last week's failure is no failure, and the
    /// commits in it are somebody else's.
    pub shows_only: bool,
    /// The commits that it makes.
    pub commits: Vec<Commits>,
    /// It opens a pull request.
    pub opens: bool,
    /// Every program in it is known, so its output holds no surprise.
    pub known: bool,
    /// The directory it changed to, if it did.
    pub dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Commits {
    /// The commit replaces the one before.
    pub amends: bool,
    /// The first line of its message, when the command says it.
    pub subject: String,
    /// When the whole command succeeded, the commit was made.
    pub proven: bool,
    /// Git is told to say nothing about it.
    pub quiet: bool,
}

/// One run of tests, or one build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Start {
    pub kind: Kind,
    /// Tools whose results are about the same tests; `None` for `just check`.
    pub family: Option<&'static str>,
    pub scope: Scope,
    /// When the whole command succeeded, so did this.
    pub proven: bool,
    /// When the whole command failed, it was this that failed.
    pub blamed: bool,
}

/// What stands between two programs of one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// `&&`
    And,
    /// `|`
    Pipe,
    /// `||`, `;`, `&` or a new line.
    Next,
}

impl Command {
    /// A command as a person or an agent typed it.
    pub fn read(line: &str, cwd: &str) -> Self {
        let mut command = Self {
            line: line.to_owned(),
            ..Self::default()
        };
        let end = line.floor_char_boundary(MAX_LINE);
        command.take(split(&line[..end]), cwd, 0);
        command
    }

    /// A command as the system started it, in the directory `at`.
    pub fn of(argv: &[String], line: String, at: &str, cwd: &str) -> Self {
        let mut command = Self {
            line,
            dir: join(None, at, cwd),
            ..Self::default()
        };
        let words = argv.iter().take(256).cloned().collect();
        command.take(vec![(words, Link::Next)], cwd, 0);
        command
    }

    fn take(&mut self, steps: Vec<Step>, cwd: &str, depth: usize) {
        let mut showing = false;
        let mut doing = false;
        self.known = true;
        let links: Vec<Link> = steps.iter().map(|(_, link)| *link).collect();
        let count = steps.len();
        for (at, (words, link)) in steps.into_iter().enumerate() {
            let mut words: &[String] = &words;
            // The last program of a pipe decides the exit code.
            let piped = link == Link::Pipe;
            let into = at > 0 && links[at - 1] == Link::Pipe;
            words = without_runners(words);
            let Some(program) = words.first().map(|word| base_name(word)) else {
                continue;
            };
            let rest = &words[1..];
            if program == "cd" {
                if let Some(to) = rest.iter().find(|word| !word.starts_with('-')) {
                    self.dir = join(self.dir.as_deref(), to, cwd);
                }
                continue;
            }
            if let Some(script) = script(program, rest)
                && depth < MAX_DEPTH
            {
                let before = (self.shows_only, self.known);
                let mut inner = Self {
                    dir: self.dir.clone(),
                    ..Self::default()
                };
                inner.take(split(script), cwd, depth + 1);
                self.starts.extend(inner.starts);
                self.commits.extend(inner.commits);
                self.opens |= inner.opens;
                self.known = before.1 && inner.known;
                showing |= inner.shows_only;
                doing |= !inner.shows_only;
                continue;
            }
            let later = &links[at..count - 1];
            let proven = !piped && later.iter().all(|link| *link == Link::And);
            match purpose(program, rest) {
                Purpose::Nothing => {}
                // `cargo test | tail` runs the tests; the filter behind the
                // pipe does not make it a command that only shows text.
                Purpose::Shows if into => {}
                Purpose::Shows => showing = true,
                Purpose::Commits => {
                    doing = true;
                    self.commits.push(Commits {
                        amends: rest.iter().any(|word| word == "--amend"),
                        subject: subject(rest),
                        proven,
                        quiet: is_quiet(rest),
                    });
                }
                Purpose::Opens => {
                    doing = true;
                    self.opens = true;
                }
                Purpose::Runs {
                    kind,
                    family,
                    mut scope,
                } => {
                    doing = true;
                    let dir = scope.dir.take();
                    scope.dir = match dir {
                        Some(to) => join(self.dir.as_deref(), &to, cwd),
                        None => self.dir.clone(),
                    };
                    self.starts.push(Start {
                        kind,
                        family,
                        scope,
                        proven,
                        blamed: !piped && at + 1 == count,
                    });
                }
                Purpose::Other { tests } => {
                    doing = true;
                    self.known = false;
                    if tests {
                        self.starts.push(Start {
                            kind: Kind::Tests,
                            family: None,
                            scope: Scope::unknown(),
                            proven: false,
                            blamed: false,
                        });
                    }
                }
                Purpose::Known => doing = true,
            }
        }
        self.shows_only = showing && !doing;
    }
}

/// A shell's `-c` script.
fn script<'a>(program: &str, rest: &'a [String]) -> Option<&'a str> {
    let shell = matches!(program, "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh");
    let flags = rest.first()?;
    (shell && flags.starts_with('-') && !flags.starts_with("--") && flags.contains('c'))
        .then(|| rest.get(1))
        .flatten()
        .map(String::as_str)
}

type Step = (Vec<String>, Link);

/// Splits a line into programs with their words, as a shell does.
#[derive(Default)]
struct Splitter {
    steps: Vec<Step>,
    words: Vec<String>,
    word: Option<String>,
    /// The next word is a file that output goes to.
    skips: bool,
}

impl Splitter {
    fn end_word(&mut self) {
        if let Some(word) = self.word.take()
            && !std::mem::take(&mut self.skips)
        {
            self.words.push(word);
        }
    }

    fn end_step(&mut self, link: Link) {
        self.end_word();
        self.skips = false;
        let words = std::mem::take(&mut self.words);
        if !words.is_empty() && self.steps.len() < MAX_STEPS {
            self.steps.push((words, link));
        }
    }

    fn text(&mut self) -> &mut String {
        self.word.get_or_insert_default()
    }
}

fn split(line: &str) -> Vec<Step> {
    let mut out = Splitter::default();
    let mut chars = line.chars().peekable();
    // The word that ends the text below this line: `<<EOF`.
    let mut until: Option<String> = None;
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.text().extend(chars.next().filter(|next| *next != '\n')),
            '\'' => out.text().extend(chars.by_ref().take_while(|c| *c != '\'')),
            '"' => quoted(&mut chars, out.text()),
            '#' if out.word.is_none() => while chars.next_if(|c| *c != '\n').is_some() {},
            // `2>&1`, `> file`: neither the sign nor the file is an argument.
            '>' | '<' => {
                let number = |word: &String| word.chars().all(|c| c.is_ascii_digit());
                if out.word.as_ref().is_some_and(number) {
                    out.word = None;
                }
                out.end_word();
                let mut signs = String::from(c);
                while let Some(sign) = chars.next_if(|c| matches!(c, '>' | '<' | '&')) {
                    signs.push(sign);
                }
                if signs == "<<" {
                    until = Some(text_end(&mut chars));
                } else {
                    out.skips = true;
                }
            }
            '&' if chars.next_if_eq(&'&').is_some() => out.end_step(Link::And),
            // `&> file`
            '&' if chars.peek() == Some(&'>') => {}
            '|' if chars.next_if_eq(&'|').is_some() => out.end_step(Link::Next),
            '|' => {
                chars.next_if_eq(&'&');
                out.end_step(Link::Pipe);
            }
            ';' | '\n' | '&' => {
                out.end_step(Link::Next);
                if c == '\n'
                    && let Some(end) = until.take()
                {
                    skip_text(&mut chars, &end);
                }
            }
            '(' | ')' if out.word.is_none() => out.end_step(Link::Next),
            c if c.is_whitespace() => out.end_word(),
            c => out.text().push(c),
        }
    }
    out.end_step(Link::Next);
    out.steps
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// The word behind `<<`, without its quotes.
fn text_end(chars: &mut Chars<'_>) -> String {
    let mut end = String::new();
    while let Some(c) = chars.next_if(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | ')')) {
        if !matches!(c, '-' | '\'' | '"' | '\\') {
            end.push(c);
        }
    }
    end
}

/// Text that a command reads is not a command.
fn skip_text(chars: &mut Chars<'_>, end: &str) {
    loop {
        let mut row = String::new();
        let mut any = false;
        for c in chars.by_ref() {
            any = true;
            if c == '\n' {
                break;
            }
            row.push(c);
        }
        if !any || row.trim() == end {
            return;
        }
    }
}

/// The rest of a double-quoted word. `$( ... )` inside it is text as well,
/// quotes and all: agents write their commit messages that way.
fn quoted(chars: &mut Chars<'_>, text: &mut String) {
    let mut depth = 0_usize;
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.extend(chars.next()),
            '"' if depth == 0 => return,
            '$' if chars.peek() == Some(&'(') => {
                chars.next();
                depth += 1;
            }
            '(' if depth > 0 => depth += 1,
            ')' if depth > 0 => depth -= 1,
            c => text.push(c),
        }
    }
}

/// Skips assignments and programs that run the program that matters.
fn without_runners(mut words: &[String]) -> &[String] {
    // Every round takes a word away.
    while let Some(first) = words.first() {
        let rest = &words[1..];
        let name = base_name(first);
        let after_flags = |rest: &'_ [String]| {
            rest.iter()
                .take_while(|word| word.starts_with('-') || is_amount(word))
                .count()
        };
        let next = match name {
            _ if first.split_once('=').is_some_and(|(key, _)| is_name(key)) => rest,
            "env" | "time" | "nice" | "nohup" | "sudo" | "command" | "exec" | "caffeinate"
            | "xvfb-run" | "stdbuf" | "ionice" | "timeout" | "gtimeout" | "unbuffer" | "then"
            | "do" | "else" | "if" | "while" | "!" | "{" | "npx" | "bunx" | "xargs" => {
                &rest[after_flags(rest)..]
            }
            "uv" | "poetry" | "pipenv" | "pdm" | "hatch" | "rye"
                if rest.first().is_some_and(|word| word == "run") =>
            {
                known_tool(&rest[1..])
            }
            "bundle" | "pnpm" | "yarn" | "npm" | "mise"
                if rest
                    .first()
                    .is_some_and(|word| matches!(word.as_str(), "exec" | "dlx" | "x")) =>
            {
                &rest[1 + after_flags(&rest[1..])..]
            }
            "hc" if rest.first().is_some_and(|word| word == "run") => {
                match rest.iter().position(|word| word == "--") {
                    Some(at) => &rest[at + 1..],
                    None => &rest[1 + after_flags(&rest[1..])..],
                }
            }
            // `python3 scripts/guarded.py cargo test`: a script that takes a
            // command as its arguments.
            _ if is_script(first, rest) => match known_tool(&rest[1..]) {
                [] => return words,
                inner => inner,
            },
            _ => return words,
        };
        words = next;
    }
    words
}

/// The words from the first program on whose results are known.
fn known_tool(words: &[String]) -> &[String] {
    let tool = |word: &String| {
        matches!(
            base_name(word),
            "cargo" | "go" | "pytest" | "npm" | "pnpm" | "yarn" | "vitest" | "jest" | "xcodebuild"
        )
    };
    match words.iter().position(tool) {
        Some(at) => &words[at..],
        None => &[],
    }
}

/// An interpreter and a file, or a file of one's own.
fn is_script(first: &str, rest: &[String]) -> bool {
    let interpreter = matches!(
        base_name(first),
        "python" | "python3" | "bash" | "sh" | "zsh" | "node" | "ruby" | "perl"
    );
    if interpreter {
        rest.first().is_some_and(|word| !word.starts_with('-'))
    } else {
        first.starts_with("./") && !rest.is_empty()
    }
}

fn is_amount(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
        && word
            .trim_end_matches(['s', 'm', 'h'])
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
}

/// The name of a variable, as in `RUST_LOG=debug cargo test`.
fn is_name(key: &str) -> bool {
    !key.is_empty()
        && !key.starts_with(|c: char| c.is_ascii_digit())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A directory below `cwd`, or elsewhere as an absolute path; `None` for
/// `cwd` itself and for what is above it, where at least as much is run.
fn join(dir: Option<&str>, to: &str, cwd: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let below = |path: &'_ str| -> Option<String> {
        let rest = path.strip_prefix(cwd.trim_end_matches('/'))?;
        (rest.is_empty() || rest.starts_with('/')).then(|| rest.trim_matches('/').to_owned())
    };
    let inside;
    let elsewhere = |path: &str| path.starts_with(['/', '~', '$']);
    let to = to.trim_end_matches('/');
    if elsewhere(to) {
        match (cwd.is_empty(), below(to)) {
            (false, Some(rest)) => inside = rest,
            _ if !cwd.is_empty() && cwd.starts_with(to) => return None,
            _ => return Some(to.to_owned()),
        }
    } else {
        match dir {
            Some(dir) if elsewhere(dir) => return Some(format!("{dir}/{to}")),
            Some(dir) => inside = format!("{dir}/{to}"),
            None => inside = to.to_owned(),
        }
    }
    for part in inside.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

enum Purpose {
    /// `export`, `echo`: neither work nor text that others wrote.
    Nothing,
    Shows,
    Commits,
    Opens,
    Runs {
        kind: Kind,
        family: Option<&'static str>,
        scope: Scope,
    },
    /// Work of a known kind that prints no results.
    Known,
    /// Anything: a script may well run tests, or commit.
    Other {
        tests: bool,
    },
}

fn purpose(program: &str, rest: &[String]) -> Purpose {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let sub = words
        .iter()
        .find(|word| !word.starts_with(['-', '+']))
        .copied()
        .unwrap_or_default();
    let has = |wanted: &str| words.contains(&wanted);
    let runs = |kind, family, scope| Purpose::Runs {
        kind,
        family: Some(family),
        scope,
    };
    match program {
        "export" | "set" | "echo" | "printf" | "sleep" | "true" | "wait" | "source" | "." => {
            Purpose::Nothing
        }
        "awk" | "bat" | "cat" | "curl" | "diff" | "grep" | "head" | "jq" | "journalctl"
        | "less" | "more" | "rg" | "sed" | "tail" | "tac" | "zcat" | "ls" | "find" | "wc"
        | "sort" => Purpose::Shows,
        "gh" | "glab" => match (sub, has("create"), has("merge")) {
            ("pr" | "mr", true, _) => Purpose::Opens,
            ("pr" | "mr", _, true) => Purpose::Known,
            _ => Purpose::Shows,
        },
        "git" => match git(&words) {
            "commit" => Purpose::Commits,
            "push" | "merge" | "rebase" | "add" | "checkout" | "switch" | "fetch" | "pull"
            | "stash" | "reset" | "restore" | "cherry-pick" | "revert" | "clone" | "init"
            | "tag" | "worktree" | "am" | "apply" | "mv" | "rm" => Purpose::Known,
            _ => Purpose::Shows,
        },
        "hc" => match sub {
            "read" | "get" | "ls" | "events" => Purpose::Shows,
            _ => Purpose::Known,
        },
        "cargo" => match sub {
            "test" | "t" | "nextest" => runs(Kind::Tests, "cargo", Scope::cargo(&words)),
            "build" | "b" | "check" | "c" | "clippy" | "run" | "r" | "bench" | "doc" => {
                runs(Kind::Build, "cargo", Scope::cargo(&words))
            }
            _ => Purpose::Known,
        },
        "go" => match sub {
            "test" => runs(Kind::Tests, "go", Scope::go(&words)),
            _ => Purpose::Known,
        },
        "pytest" | "py.test" => runs(Kind::Tests, "python", Scope::pytest(&words)),
        "python" | "python3" if words.first() == Some(&"-m") => match words.get(1) {
            Some(&"pytest") => runs(Kind::Tests, "python", Scope::pytest(&words[2..])),
            Some(&"unittest") => runs(Kind::Tests, "python", Scope::arguments(&words[2..])),
            _ => Purpose::Other { tests: false },
        },
        "jest" | "vitest" | "mocha" | "playwright" => {
            runs(Kind::Tests, "node", node::tests(&words))
        }
        "eslint" | "tsc" => runs(Kind::Build, "node", Scope::default()),
        "npm" | "pnpm" | "yarn" | "bun" => match node::script(&words) {
            Some((kind, scope)) => runs(kind, "node", scope),
            None => Purpose::Known,
        },
        "xcodebuild" | "swift" => match xcode(&words) {
            Some((kind, scope)) => runs(kind, "xcode", scope),
            None => Purpose::Known,
        },
        "node" if has("--test") => runs(Kind::Tests, "node", Scope::arguments(&words)),
        "ctest" => runs(Kind::Tests, "ctest", Scope::arguments(&words)),
        "rspec" => runs(Kind::Tests, "rspec", Scope::arguments(&words)),
        "ninja" => runs(Kind::Build, "ninja", Scope::arguments(&words)),
        "gradle" | "gradlew" => runs(Kind::Build, "gradle", Scope::arguments(&words)),
        "make" | "just" | "task" | "rake" | "tox" | "nox" => {
            let (kind, scope) = Scope::recipe(&words);
            Purpose::Runs {
                kind,
                family: None,
                scope,
            }
        }
        "mkdir" | "touch" | "cp" | "mv" | "rm" | "chmod" | "ln" | "rsync" | "scp" | "ssh"
        | "docker" | "kill" | "pwd" | "which" | "brew" | "apt-get" | "pip" => Purpose::Known,
        _ => {
            // `./check.sh`, `python3 scripts/run_tests.py`
            let file = |word: &&str| {
                let name = base_name(word).to_ascii_lowercase();
                name.contains("test") || name.starts_with("check") || name.starts_with("ci.")
            };
            let own = program.contains('.') || is_script(program, rest);
            Purpose::Other {
                tests: own
                    && (file(&program) || rest.first().is_some_and(|word| file(&word.as_str()))),
            }
        }
    }
}

/// What `git commit -m` or `-am` is given.
fn subject(words: &[String]) -> String {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let message = match word.strip_prefix("--message=") {
            Some(message) => Some(message),
            // `-m`, or the last of several letters: `-am`.
            None if word == "--message"
                || word.starts_with('-') && !word.starts_with("--") && word.ends_with('m') =>
            {
                words.next().map(String::as_str)
            }
            None => None,
        };
        if let Some(message) = message {
            // `$(cat <<'EOF'` and a new line stand before it.
            let mut rows = message.lines().map(str::trim);
            return rows
                .find(|row| !row.is_empty() && !row.starts_with("cat <<"))
                .map_or_else(String::new, words::quote);
        }
    }
    String::new()
}

/// `git commit -q`, or `-qam`: git prints no id then.
fn is_quiet(words: &[String]) -> bool {
    words.iter().any(|word| {
        word == "--quiet"
            || word.strip_prefix('-').is_some_and(|letters| {
                // `-m`'s value may follow its letter.
                let flags = letters.split('m').next().unwrap_or_default();
                !flags.starts_with('-') && flags.contains('q')
            })
    })
}

/// Git's subcommand, behind `-C dir` and `-c name=value`.
fn git<'a>(words: &[&'a str]) -> &'a str {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "-C" | "-c" | "--git-dir" | "--work-tree" => {
                words.next();
            }
            word if word.starts_with('-') => {}
            word => return word,
        }
    }
    ""
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
