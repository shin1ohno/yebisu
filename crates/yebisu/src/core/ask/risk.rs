//! Commands that destroy, publish or run what nobody read. A card marks them
//! in words, so that a quick look is enough to look twice.
//!
//! The list errs on the side of marking: a mark too many costs a second look,
//! a mark too few costs the data. No mark never means that a command is safe.
use super::{
    rows,
    shell::{Simple, commands},
};

mod tables;
use tables::*;

/// What a command may do that cannot be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Something others see or run.
    Publishes,
    /// A running system.
    Deploys,
    /// Fetched and run unseen.
    RunsDownload,
    /// The history or the work of a repository.
    Rewrites,
    /// Files or data.
    Deletes,
}
use Risk::{Deletes, Deploys, Publishes, Rewrites, RunsDownload};

impl Risk {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Publishes => "PUBLISHES",
            Deploys => "DEPLOYS",
            RunsDownload => "RUNS A DOWNLOAD",
            Rewrites => "REWRITES HISTORY",
            Deletes => "DELETES",
        }
    }
}

/// The name of a program without its folder.
fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn stands(wanted: &str, word: &str) -> bool {
    if let Some(start) = wanted.strip_suffix(['=', '*']) {
        let rest = word.strip_prefix(start);
        return rest.is_some_and(|rest| wanted.ends_with('*') || rest.starts_with('='));
    }
    let group = |text: &str| {
        let letters = text.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
        letters.map(str::to_owned)
    };
    word == wanted
        || match (group(wanted), group(word)) {
            (Some(letter), Some(all)) => letter.len() == 1 && all.contains(&letter),
            _ => false,
        }
}

/// Whether `words` hold those of `pattern` in its order, from a word that
/// can be a program on: behind `sudo` or `xargs` it is not the first one.
/// `names` are the words without their folders.
fn matches(pattern: &str, words: &[&str], names: &[&str]) -> bool {
    let mut wanted = pattern.split(' ');
    let Some(name) = wanted.next() else {
        return false;
    };
    let Some(at) = names.iter().position(|word| *word == name) else {
        return false;
    };
    let mut rest = words[at + 1..].iter();
    wanted.all(|any| rest.any(|word| any.split('|').any(|one| stands(one, word))))
}

/// What a push does by the way it names its branches: `+main`, `:old` and
/// `HEAD:main` need no option.
fn pushes(words: &[&str]) -> Option<Risk> {
    let git = words.iter().position(|word| program(word) == "git")?;
    let push = words[git..].iter().position(|word| *word == "push")?;
    let names = words[git + push + 1..]
        .iter()
        .filter(|word| !word.starts_with('-'));
    let of = |name: &&str| {
        let (from, to) = name.rsplit_once(':').unwrap_or(("HEAD", name));
        match to.strip_prefix("refs/heads/").unwrap_or(to) {
            _ if name.starts_with('+') => Some(Rewrites),
            _ if from.is_empty() => Some(Deletes),
            "main" | "master" | "production" | "release" => Some(Publishes),
            _ => None,
        }
    };
    names.filter_map(of).max()
}

/// No program and no task has a longer name: what is longer is a text, and a
/// screen can hold thousands of them in each other.
const NAME: usize = 200;

/// What the name of a script or a task tells: `deploy-prod.sh`, `db:reset`.
fn told_by_name(name: &str) -> Option<Risk> {
    let name = program(name);
    if name.len() > NAME {
        return None;
    }
    let name = name.to_lowercase();
    let parts: Vec<&str> = name.split([':', '-', '_', '.']).collect();
    let has = |words: &[&str]| parts.iter().any(|part| words.contains(part));
    let starts = |start: &str| parts.iter().any(|part| part.starts_with(start));
    // `deploy-status` only looks; `check-and-deploy` does both, and so may
    // whatever else has a test in its name but the file of a test.
    let looks = has(&["check", "diff", "dry", "lint", "logs", "plan", "status"]);
    let tests = [".test.", ".spec.", "_test."]
        .iter()
        .any(|part| name.contains(part));
    if looks && !has(&["and", "then"]) || tests || name.starts_with("test_") {
        return None;
    }
    let data = has(&["data", "database", "db"]);
    if has(&["destroy", "nuke", "teardown", "wipe"])
        || data && has(&["clear", "drop", "fresh", "purge", "reset", "truncate"])
    {
        Some(Deletes)
    } else if starts("deploy") {
        Some(Deploys)
    } else if starts("publish") || has(&["release"]) && !has(&["build", "notes"]) {
        Some(Publishes)
    } else {
        None
    }
}

/// Whether `text` holds one of these calls, and not the end of another name:
/// `confirm(` is no `rm(`.
fn calls(text: &str, list: &[&str]) -> bool {
    let whole = |before: &str, call: &str| {
        let named = call.starts_with(char::is_alphanumeric);
        !named || !before.ends_with(char::is_alphanumeric)
    };
    // A text may have thousands of brackets and no call: each is looked at
    // once.
    let bracket = |(at, _): (usize, &str)| {
        let call = list.iter().find_map(|call| {
            let before = text[..=at].strip_suffix(call)?;
            whole(before, call).then_some(())
        });
        call.is_some()
    };
    let words = list.iter().filter(|call| !call.ends_with('('));
    text.match_indices('(').any(bracket)
        || words.into_iter().any(|call| {
            let mut found = text.match_indices(call);
            found.any(|(at, _)| whole(&text[..at], call))
        })
}

/// Whether a text for a database, or code, deletes data.
fn deletes_data(text: &str, database: bool) -> bool {
    let line = text.to_lowercase();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let sign = |c: char| !(c.is_alphanumeric() || c == '_');
    let words: Vec<&str> = line.split(sign).filter(|word| !word.is_empty()).collect();
    let drops = |pair: &[&str]| {
        pair[0] == "drop" && DROPPED.contains(&pair[1]) || database && pair[0] == "truncate"
    };
    let alters = words.windows(2).position(|pair| pair == ["alter", "table"]);
    calls(&line, CALLS)
        || database && calls(&line, DATA_CALLS)
        || words.windows(2).any(drops)
        || alters.is_some_and(|at| words[at..].contains(&"drop"))
}

/// The worst that the command of these rows may do. A row ends where the
/// command does, or where the terminal, `width` columns wide, had no room for
/// the next word: all that can be meant is looked at.
pub(super) fn of_rows(rows: &[String], width: usize, powershell: bool) -> Option<Risk> {
    let read = |broken: &str| {
        let text = rows::join(rows, broken, width);
        match powershell {
            true => of_powershell(&text, 0),
            false => of(&text, 0),
        }
    };
    [read("\n"), read(" "), read("")]
        .into_iter()
        .max()
        .flatten()
}

/// The same of a command for PowerShell. What decides there what a command is
/// differs from other shells in the sign that goes on below, and in braces.
fn of_powershell(text: &str, depth: usize) -> Option<Risk> {
    let text = text.replace("`\n", " ").replace('`', "");
    let flow = Flow {
        powershell: true,
        ..Flow::default()
    };
    of_all(&text.replace(['{', '}'], ";"), flow, depth)
}

/// `irm https://… | iex`, and whatever else fetches a text and runs it.
fn runs_fetched(text: &str) -> bool {
    let text = text.to_lowercase();
    let sign = |c: char| !(c.is_alphanumeric() || c == '-');
    let words: Vec<&str> = text.split(sign).collect();
    let has = |any: &[&str]| words.iter().any(|word| any.contains(word));
    has(FETCHES) && has(RUNS_TEXT)
}

/// What the commands before a command hand on to it.
#[derive(Default)]
struct Flow {
    /// A download comes through the pipe.
    fetched: bool,
    /// Printed words come through the pipe.
    said: String,
    /// The files that downloads were written to.
    files: Vec<String>,
    powershell: bool,
}

/// How often a command in quotes may hold another one that is looked at.
const DEPTH: usize = 3;

/// The worst that `command` may do, by the lists. It stands in the quotes of
/// `depth` others.
fn of(command: &str, depth: usize) -> Option<Risk> {
    of_all(command, Flow::default(), depth)
}

fn of_all(text: &str, mut flow: Flow, depth: usize) -> Option<Risk> {
    let commands = commands(text);
    let risks = commands
        .iter()
        .map(|command| of_one(command, &mut flow, depth));
    let found = risks.max().flatten();
    // Once for all that is nested in it.
    let fetched = (depth == 0 && runs_fetched(text)).then_some(RunsDownload);
    found.max(fetched)
}

/// A cmdlet where a program stands; in PowerShell also behind a `=`, and by
/// its short name.
fn cmdlet(words: &[&str], powershell: bool) -> Option<Risk> {
    let named = |word: &str, list: &[(&str, Risk)]| {
        let word = program(word);
        if word.len() > NAME {
            return None;
        }
        let word = word.to_lowercase();
        let named = list.iter().filter(|(name, _)| stands(name, &word));
        named.map(|(_, risk)| *risk).max()
    };
    let head = words.first()?;
    let found = named(head, CMDLETS);
    if !powershell {
        return found;
    }
    let others = words.iter().filter_map(|word| named(word, CMDLETS)).max();
    found.max(others).max(named(head, ALIASES))
}

fn of_one(command: &Simple, flow: &mut Flow, depth: usize) -> Option<Risk> {
    let given: Vec<&str> = command
        .words
        .iter()
        .map(|word| word.text.as_str())
        .collect();
    let set = |word: &str| {
        word.split_once('=')
            .is_some_and(|(name, _)| !name.contains('-'))
    };
    let skipped = |word: &&&str| {
        WRAPPERS.contains(*word)
            || word.starts_with('-')
            || set(word)
            || word.parse::<u32>().is_ok()
    };
    let at = given.iter().take_while(skipped).count();
    let head = given.get(at).map_or("", |word| program(word));
    let piped = command.end == '|';
    let (fetched, said) = (flow.fetched, std::mem::take(&mut flow.said));
    let has = |any: &[&str]| given.iter().any(|word| any.contains(&program(word)));
    let fetches = matches!(head, "curl" | "wget");
    flow.fetched = piped && (fetched || fetches);
    let mut found = Vec::new();
    if empties(&given[at..]) {
        found.push(Deletes);
    }
    found.extend(cmdlet(&given[at..], flow.powershell));
    if TALKERS.contains(&head) {
        if piped {
            flow.said = format!("{said}\n{}\n{}", given[at + 1..].join(" "), command.fed);
        }
        found.extend(of_text(&command.fed));
        return found.into_iter().max();
    }
    // `--name=value` is the name and the value.
    let mut words = Vec::new();
    for word in &given {
        match word.split_once('=').filter(|_| word.starts_with("--")) {
            Some((name, value)) => words.extend([name, value]),
            None => words.push(word),
        }
    }
    let first = given
        .iter()
        .skip(at + 1)
        .find(|word| !word.starts_with('-'));
    let packages = first.is_some_and(|word| NOT_TASKS.contains(word));
    // `npm install rimraf` deletes nothing.
    let installs = packages && (RUNNERS.contains(&head) || INSTALLERS.contains(&head));
    let programs: Vec<&str> = words.iter().map(|word| program(word)).collect();
    let listed = COMMANDS.iter().filter(|(pattern, _)| {
        let own = pattern.split(' ').next() == Some(head);
        (own || !installs) && matches(pattern, &words, &programs)
    });
    found.extend(listed.map(|(_, risk)| *risk));
    found.extend(pushes(&given));

    let shell = has(SHELLS);
    let runs = shell || has(LANGUAGES);
    let database = has(DATABASES);
    // The words behind a program that runs scripts or tasks, and what stands
    // where a program does.
    let mut names: Vec<&str> = given.get(at).copied().into_iter().collect();
    let tasks = has(MANY) || has(RUNNERS) && !packages;
    if tasks || runs || head == "ssh" || RUNS_HERE.contains(&head) {
        let plain = command
            .words
            .iter()
            .skip(at + 1)
            .filter(|word| !word.phrase);
        names.extend(
            plain
                .map(|word| word.text.as_str())
                .filter(|word| !word.starts_with('-')),
        );
    }
    found.extend(names.iter().filter_map(|name| told_by_name(name)));

    // `curl … | sh`, `bash <(curl …)`, `eval "$(curl …)"`, and a file that
    // was fetched before.
    let here = runs || RUNS_HERE.contains(&head);
    let inside = |word: &&str| {
        ["(curl ", "(wget ", "`curl ", "`wget "]
            .iter()
            .any(|start| word.contains(start))
    };
    let known = |word: &&str| flow.files.iter().any(|file| program(word) == file);
    // `deno run https://…`
    let from = given
        .iter()
        .position(|word| LANGUAGES.contains(&program(word)));
    let script = given
        .iter()
        .skip(from.map_or(given.len(), |at| at + 1))
        .find(|word| !word.starts_with('-') && !matches!(**word, "install" | "run"));
    let far = script.is_some_and(|word| word.starts_with("http") && word.contains("://"));
    if here && (fetched || given.iter().any(inside)) || names.iter().any(known) || far {
        found.push(RunsDownload);
    }
    if fetches {
        flow.files.extend(written(&given));
    }

    // A command or code in quotes: `sh -c 'npm ci && npm publish'`.
    let powershell = has(&["powershell", "powershell.exe", "pwsh", "pwsh.exe"]);
    let of = |text: &str| match powershell {
        _ if depth >= DEPTH => None,
        true => of_powershell(text, depth + 1),
        false => of(text, depth + 1),
    };
    if here || matches!(head, "doas" | "ssh" | "su") || has(&["ssh", "su"]) {
        for word in command.words.iter().filter(|word| word.phrase) {
            found.extend(of(&word.text));
            if has(LANGUAGES) {
                let code = commands(&word.text);
                let words = code.iter().flat_map(|command| &command.words);
                let quoted = words.filter(|word| word.phrase);
                found.extend(quoted.filter_map(|word| of(&word.text)));
                found.extend(of_calls(&word.text));
            }
        }
    }
    let received = format!("{said}\n{}", command.fed);
    found.extend(match here || head == "ssh" {
        true => of(&received),
        false => of_text(&command.fed),
    });
    if has(LANGUAGES) {
        found.extend(of_calls(&received));
    }
    // What a commit or a pull request is called deletes nothing.
    let message = head == "gh" || head == "git" && has(&["commit", "tag"]);
    let text = format!("{}\n{received}", given.join(" "));
    if !message && deletes_data(&text, database) {
        found.push(Deletes);
    }
    found.into_iter().max()
}

/// Code that starts programs: `run(['rm', '-rf', dir])` has the words of a
/// command one by one, each call on a row of its own.
fn of_calls(code: &str) -> Option<Risk> {
    let plain = |c: char| match c {
        '\'' | '"' | ',' | '[' | ']' | ')' => ' ',
        '(' | '=' | '{' | ';' => '\n',
        c => c,
    };
    of_text(&code.chars().map(plain).collect::<String>())
}

/// Text that is written somewhere: only what stands at the beginning of a
/// row there can be a command.
fn of_text(text: &str) -> Option<Risk> {
    let leads = |row: &str| {
        let commands = commands(row);
        let words: Vec<&str> = commands
            .first()?
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect();
        let at = words
            .iter()
            .take_while(|word| WRAPPERS.contains(word))
            .count();
        let name = program(words.get(at)?);
        let programs: Vec<&str> = words.iter().map(|word| program(word)).collect();
        let mine = |(pattern, _): &&(&str, Risk)| {
            pattern.split(' ').next() == Some(name) && matches(pattern, &words, &programs)
        };
        let found = COMMANDS.iter().filter(mine).map(|(_, risk)| *risk).max();
        found.max(pushes(&words))
    };
    text.lines().filter_map(leads).max()
}

/// `> file` with nothing to write there, `cat /dev/null > file`, and what is
/// moved to where nothing stays.
fn empties(words: &[&str]) -> bool {
    let into = |word: &str| {
        let word = word.trim_start_matches(':');
        word.starts_with('>') && !word.starts_with(">>") && !word.starts_with(">(")
    };
    let thrown = words.last().is_some_and(|word| word.ends_with("/dev/null"));
    match words {
        ["cp", "/dev/null", ..] => true,
        ["mv", .., before, "/dev/null"] => !before.ends_with('>'),
        [first, ..] if into(first) => !thrown,
        // An empty text has no word here.
        ["echo" | "printf", "-n", rest @ ..] | ["echo" | "printf", rest @ ..]
            if rest.first().is_some_and(|word| into(word)) =>
        {
            !thrown
        }
        [":" | "true", rest @ ..] | ["cat", "/dev/null", rest @ ..] => {
            !thrown && rest.iter().any(|word| into(word))
        }
        _ => false,
    }
}

/// The names of the files that a download is written to.
fn written(words: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let next = words.get(index + 1).copied().unwrap_or_default();
        let letters = word.strip_prefix('-').filter(|word| !word.starts_with('-'));
        if letters.is_some_and(|all| all.ends_with(['o', 'O']) || all.contains('O'))
            || matches!(*word, "--output" | "--output-document" | ">")
        {
            files.push(program(next).to_owned());
        }
        if let Some(file) = word
            .strip_prefix("--output=")
            .or_else(|| word.strip_prefix('>'))
        {
            files.push(program(file).to_owned());
        }
        // `curl -O` and `wget` name it as the address does.
        if word.contains("://") {
            files.push(program(word).to_owned());
        }
    }
    files.retain(|file| !file.is_empty() && file != "-");
    files
}

#[cfg(test)]
#[path = "risk_tests.rs"]
mod tests;
