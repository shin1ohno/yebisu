//! Finds risky programs in a shell command. The rules name everyday slips; see
//! the parent module for what they cannot do.

use super::{
    OWN_LOOKS, Risk,
    args::Args,
    files,
    path::Own,
    shell::{self, Simple, Word},
    start,
    tables::{
        CLOUD_PROGRAMS, CLOUD_VERBS, DATABASE_PROGRAMS, DATABASE_WORDS, DESTRUCTIVE_SQL, FETCHERS,
        LOOKS, RUNNER_VERBS, RUNNERS, SHELLS, SYSTEM_PROGRAMS, TALKERS, TOOL_VERBS, VALUED,
    },
    wrappers::{CARRIERS, IN_CONTAINER},
};
use crate::text;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

/// Longer commands are not analysed; nobody can check them on a phone either.
const MAX_COMMAND: usize = 64 * 1024;
/// More commands than this in one text are not analysed: each looks at all that
/// feed it.
const MAX_COMMANDS: usize = 1_024;
/// Commands inside the text of commands: `sh -c "ssh host '...'"`.
const MAX_NESTED: usize = 6;
/// Programs that start programs, counted through all texts. Each one also uses
/// this program's own stack.
const MAX_STARTED: usize = 16;
/// How much one request may be looked at, in bytes. Some words can be read in
/// more than one way, and each reading looks at the rest of the command again;
/// an ordinary command needs a few hundred times less.
const MAX_WORK: usize = 8 * 1024 * 1024;

pub(super) fn risk(command: &str, own: Own) -> Option<Risk> {
    let scene = Scene {
        own,
        left: Cell::new(MAX_WORK),
        fetched: RefCell::default(),
    };
    scene.examine(command, Origin::default())
}

/// The words of all commands without quotes, for the owner's own rules.
pub(super) fn plain(command: &str) -> Option<String> {
    let commands = (command.len() <= MAX_COMMAND)
        .then(|| shell::read(command))
        .flatten()?;
    let lines: Vec<String> = commands
        .iter()
        .map(|simple| joined(&simple.words))
        .collect();
    Some(lines.join("\n"))
}

/// The script of `sh -c SCRIPT`, when there is nothing else in the command.
pub(super) fn inner_script(command: &str) -> Option<String> {
    let commands = (command.len() <= MAX_COMMAND)
        .then(|| shell::read(command))
        .flatten()?;
    let [simple] = commands.as_slice() else {
        return None;
    };
    let [shell, option, script] = simple.words.as_slice() else {
        return None;
    };
    let plain = simple.writes.is_empty()
        && simple.reads.is_empty()
        && !simple.words.iter().any(|word| word.expands)
        && SHELLS.contains(&base(&shell.text).as_str())
        && matches!(&*option.text, "-c" | "-lc" | "-ic")
        && !script.text.trim().is_empty();
    plain.then(|| script.text.clone())
}

/// Judges a tool only by the words of its name: `delete_issue`, `mergePull`.
pub(super) fn tool_risk(name: &str) -> Option<Risk> {
    let mut words = String::with_capacity(name.len() + 8);
    let mut lower = false;
    for character in name.chars().take(512) {
        if character.is_uppercase() && lower {
            words.push(' ');
        }
        lower = character.is_lowercase();
        if character.is_alphanumeric() {
            words.extend(character.to_lowercase());
        } else {
            words.push(' ');
        }
    }
    words
        .split(' ')
        .find_map(|word| find(TOOL_VERBS, word).copied())
}

fn find<'a, T>(table: &'a [(&str, T)], name: &str) -> Option<&'a T> {
    table
        .iter()
        .find(|(entry, _)| *entry == name)
        .map(|(_, value)| value)
}

/// What all commands of one request share, also those inside other texts.
pub(super) struct Scene {
    pub own: Own,
    left: Cell<usize>,
    /// Names of files that hold downloaded or decoded content.
    fetched: RefCell<HashSet<String>>,
}

/// Where a text comes from.
#[derive(Clone, Copy, Default)]
pub(super) struct Origin<'a> {
    /// Texts and programs around it.
    nested: usize,
    started: usize,
    /// It is run once per found file, by `find` or `xargs`.
    pub many: bool,
    /// What its commands get on their standard input: `ssh host 'sh -s' <<EOF`.
    piped: Piped,
    input: &'a [Word],
    reads: &'a [Word],
    sql: Sql,
}

/// What comes through a pipe, in the order of its danger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Piped {
    #[default]
    Nothing,
    Something,
    /// Something downloaded or decoded.
    Fetched,
}

/// What a command says about the others that read its output. Found once, so
/// a long pipeline is not read again by each of its commands.
#[derive(Clone, Copy, Default)]
pub(super) struct Marks {
    pub fetches: bool,
    words: Sql,
    input: Sql,
}

/// The worst statement in a text, if a database reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Sql {
    #[default]
    Nothing,
    /// Empties a table. The words are also common elsewhere.
    Empties,
    Destroys,
}

impl Sql {
    fn of<'a>(texts: impl Iterator<Item = &'a Word>) -> Self {
        let judged = texts.map(|word| {
            let text = text::clean_line(&word.text).to_lowercase();
            if DESTRUCTIVE_SQL.iter().any(|words| text.contains(words)) {
                Self::Destroys
            } else if text.contains("truncate ") || text.contains("delete from ") {
                Self::Empties
            } else {
                Self::Nothing
            }
        });
        judged.max().unwrap_or_default()
    }
}

impl Marks {
    fn of(simple: &Simple) -> Self {
        let mut words = simple.words.iter();
        Self {
            fetches: words.any(|word| FETCHERS.contains(&base(&word.text).as_str())),
            words: Sql::of(simple.words.iter()),
            input: Sql::of(simple.input.iter()),
        }
    }
}

impl Scene {
    /// Counts work before it is done. False when there was too much.
    pub fn spend(&self, amount: usize) -> bool {
        let left = self.left.get().checked_sub(amount);
        self.left.set(left.unwrap_or_default());
        left.is_some()
    }

    /// Remembers a file by its name alone, because a `cd` may stand between
    /// here and the place where it is run.
    pub fn fetch(&self, file: &str) {
        let name = files::name(file);
        if !matches!(name, "" | "-" | "." | "..") {
            self.fetched.borrow_mut().insert(name.to_owned());
        }
    }

    pub fn is_fetched(&self, file: &str) -> bool {
        self.fetched.borrow().contains(files::name(file))
    }

    fn examine(&self, command: &str, origin: Origin<'_>) -> Option<Risk> {
        let readable = command.len() <= MAX_COMMAND
            && origin.nested <= MAX_NESTED
            // Reading looks at each character several times.
            && self.spend(command.len().saturating_mul(4))
            && command
                .chars()
                .all(|character| matches!(character, '\n' | '\t') || text::is_plain(character));
        let Some(commands) = readable.then(|| shell::read(command)).flatten() else {
            return Some(Risk::Unreadable);
        };
        if commands.len() > MAX_COMMANDS {
            return Some(Risk::Unreadable);
        }
        let marks: Vec<Marks> = commands.iter().map(Marks::of).collect();
        let calls = commands.iter().zip(&marks).map(|(simple, own)| Call {
            words: &simple.words,
            simple,
            own,
            upstream: marks.get(simple.upstream.clone()).unwrap_or_default(),
            within: marks.get(simple.within.clone()).unwrap_or_default(),
            origin,
            scene: self,
        });
        // Before anything is judged: a loop or a function may run a file that
        // is only fetched further down.
        calls.clone().for_each(Call::note_fetched);
        calls.clone().find_map(|call| {
            call.own_folder()
                .or_else(|| call.redirected())
                .or_else(|| call.risk())
        })
    }
}

pub(super) fn joined(words: &[Word]) -> String {
    let words: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
    words.join(" ")
}

/// The program's name without its folder. macOS also starts `RM`.
pub(super) fn base(word: &str) -> String {
    word.rsplit('/').next().unwrap_or_default().to_lowercase()
}

pub(super) fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let name = name.strip_suffix('+').unwrap_or(name);
        let name = name.split('[').next().unwrap_or_default();
        !name.is_empty()
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

pub(super) fn is_version_of(name: &str, program: &str) -> bool {
    name.strip_prefix(program).is_some_and(|rest| {
        rest.bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

/// One program with its arguments.
#[derive(Clone, Copy)]
pub(super) struct Call<'a> {
    pub words: &'a [Word],
    /// The whole command it is part of.
    pub simple: &'a Simple,
    pub own: &'a Marks,
    pub upstream: &'a [Marks],
    /// The commands in its own words.
    pub within: &'a [Marks],
    pub origin: Origin<'a>,
    pub scene: &'a Scene,
}

impl<'a> Call<'a> {
    pub fn risk(self) -> Option<Risk> {
        let size: usize = self.words.iter().map(|word| word.text.len() + 8).sum();
        if self.origin.started > MAX_STARTED || !self.scene.spend(size) {
            return Some(Risk::Unreadable);
        }
        let skip = self
            .words
            .iter()
            .take_while(|word| is_assignment(&word.text))
            .count();
        let (program, args) = self.words.get(skip..)?.split_first()?;
        let named = !program.expands && (!program.pattern || matches!(&*program.text, "[" | "[["));
        if !named {
            return Some(Risk::Unreadable);
        }
        if self.scene.is_fetched(&program.text) {
            return Some(Risk::Unseen);
        }
        // `watch 'rm -rf x'`, or a path with a blank in it.
        if program.text.contains([' ', '\n', '\t'])
            && let Some(risk) = self.text(&program.text)
        {
            return Some(risk);
        }
        let name = base(&program.text);
        if SHELLS.contains(&name.as_str()) {
            return self.shell(args);
        }
        // `command -v rm` only asks where a program is.
        if name == "command" && Args(args.get(..1)?).short("vV") {
            return None;
        }
        if let Some(wrapper) = start::wrapper(&name) {
            return self.wrapped(wrapper, args);
        }
        if let Some((wrapper, at)) = start::wrapper_within(&name, args) {
            let found = self.wrapped(wrapper, args.get(at + 1..)?);
            if at == 0 || found.is_some() {
                return found;
            }
        }
        let args = Args(args);
        // What the program is asked to do. A name such as `config` may follow,
        // so only the first word can say that a command merely looks.
        let words = args.words(VALUED);
        let first = words.first().copied().unwrap_or_default();
        let found = match name.as_str() {
            "sudo" | "doas" | "su" | "pkexec" | "run0" | "sudoedit" | "visudo" => {
                Some(Risk::Superuser)
            }
            "eval" => {
                let start = usize::from(args.0.first().is_some_and(|word| word.text == "--"));
                self.text(&joined(&args.0[start..]))
            }
            "." | "source" => self.sourced(args.0),
            "trap" => self.trapped(args.0),
            "rm" => (self.origin.many
                || args.short("rRf")
                || args.long("--recursive")
                || args.long("--force")
                || args.0.iter().any(|word| word.pattern))
            .then_some(Risk::Deletes),
            "shred" | "srm" | "rimraf" | "truncate" | "wipe" => Some(Risk::Deletes),
            "unlink" | "rmdir" if self.origin.many => Some(Risk::Deletes),
            "rsync" => (args.0.iter().any(|word| word.text.starts_with("--del"))
                || args.long("--remove-source-files"))
            .then_some(Risk::Deletes),
            "find" | "gfind" => self.found_files(args.0),
            "fd" | "fdfind" => args
                .0
                .iter()
                .position(|word| matches!(&*word.text, "-x" | "-X" | "--exec" | "--exec-batch"))
                .and_then(|at| self.with(args.0.get(at + 1..)?, true).risk()),
            "git" => super::git::risk(args, |command| self.text(command)),
            "ssh" => self.remote(args.0),
            "dd" => args
                .0
                .iter()
                .any(|word| word.text.starts_with("of="))
                .then_some(Risk::Disk),
            "chmod" | "chown" | "chgrp" | "chflags" | "setfacl" => {
                let open = args.0.iter().any(|word| {
                    word.text.trim_start_matches('0') == "777" || word.text.contains("+s")
                });
                (open || args.short("R") || args.long("--recursive")).then_some(Risk::Permissions)
            }
            "docker" | "podman" | "nerdctl" => self.container(args),
            "kubectl" | "oc" if args.has(&["exec"]) => args
                .0
                .iter()
                .position(|word| word.text == "--")
                .and_then(|at| self.with(args.0.get(at + 1..)?, self.origin.many).risk()),
            "kubectl" | "oc" => (!LOOKS.contains(&first)
                && (first == "set" || args.verb(CLOUD_VERBS)))
            .then_some(Risk::Deploys),
            "gh" | "glab" => forge(&words, args),
            "crontab" => (!args.short("l")).then_some(Risk::RunsLater),
            "systemctl" | "launchctl" | "service" | "rc-service" => {
                // `service NAME status` puts the verb last.
                let verb = if name.ends_with("service") {
                    words.last().copied().unwrap_or_default()
                } else {
                    first
                };
                (!(verb.is_empty() || LOOKS.contains(&verb))).then_some(Risk::System)
            }
            "defaults" => args
                .has(&["write", "delete", "import"])
                .then_some(Risk::System),
            "yebisu-bell" => {
                let words = args.words(&["--since"]);
                // Another option may do anything, in a later version.
                let known = args.0.iter().all(|word| {
                    let word = word.text.as_str();
                    !word.starts_with('-')
                        || matches!(
                            word,
                            "--json" | "--since" | "--help" | "-h" | "--version" | "-V"
                        )
                        || word.starts_with("--since=")
                });
                (!known || !OWN_LOOKS.contains(&&*words)).then_some(Risk::Unguarded)
            }
            "curl" | "http" | "https" => {
                let method = args.0.iter().any(|word| {
                    word.text
                        .trim_start_matches("--request=")
                        .trim_start_matches("-X")
                        == "DELETE"
                });
                method.then_some(Risk::Deploys)
            }
            // `uv run -`
            "-" => self.interpreter("python", args.0),
            carrier if CARRIERS.contains(&carrier) => self.carried(args.0),
            other if other.starts_with("mkfs") || other.starts_with("newfs") => Some(Risk::Disk),
            _ => None,
        };
        found.or_else(|| self.by_table(&name, args))
    }

    /// The same call for other words.
    pub fn with(self, words: &'a [Word], many: bool) -> Self {
        let origin = Origin {
            started: self.origin.started + 1,
            many,
            ..self.origin
        };
        Self {
            words,
            origin,
            ..self
        }
    }

    /// Text that a shell will read.
    pub fn text(self, command: &str) -> Option<Risk> {
        let origin = Origin {
            nested: self.origin.nested + 1,
            started: self.origin.started + 1,
            many: self.origin.many,
            piped: self.piped(),
            input: self.input(),
            reads: self.reads(),
            sql: self.sql(),
        };
        self.scene.examine(command, origin)
    }

    /// The standard input of this command, read as text by a shell. Commands in
    /// it can only read what follows them there, which is judged anyway.
    pub fn text_of_input(self, command: &str) -> Option<Risk> {
        let origin = Origin {
            nested: self.origin.nested + 1,
            started: self.origin.started + 1,
            many: self.origin.many,
            ..Origin::default()
        };
        self.scene.examine(command, origin)
    }

    /// What this command gets through a pipe.
    pub fn piped(self) -> Piped {
        let near = if self.simple.tapped || self.upstream.iter().any(|marks| marks.fetches) {
            Piped::Fetched
        } else if self.upstream.is_empty() {
            Piped::Nothing
        } else {
            Piped::Something
        };
        near.max(self.origin.piped)
    }

    /// Heredocs and here-strings that this command reads.
    pub fn input(self) -> &'a [Word] {
        if self.simple.input.is_empty() && self.upstream.is_empty() {
            self.origin.input
        } else {
            &self.simple.input
        }
    }

    /// Files that this command reads as its standard input.
    pub fn reads(self) -> &'a [Word] {
        let own = [&self.simple.reads, &self.simple.input];
        if own.iter().all(|own| own.is_empty()) && self.upstream.is_empty() {
            self.origin.reads
        } else {
            &self.simple.reads
        }
    }

    /// The worst statement a database would read from this command's input.
    fn sql(self) -> Sql {
        let piped = self
            .upstream
            .iter()
            .map(|marks| marks.words.max(marks.input));
        let piped = piped.max().unwrap_or_default();
        piped.max(self.own.input).max(self.origin.sql)
    }

    fn container(self, args: Args<'a>) -> Option<Risk> {
        if args.has(&["prune"])
            || (args.has(&["volume"]) && args.has(&["rm"]))
            || (args.has(&["down"]) && (args.short("v") || args.long("--volumes")))
            || (args.has(&["rm", "rmi"]) && (args.short("f") || args.long("--force")))
        {
            return Some(Risk::Deletes);
        }
        if args.has(&["push"]) {
            return Some(Risk::Publishes);
        }
        if args.long("--privileged") {
            return Some(Risk::Unguarded);
        }
        if args.has(&["run"]) {
            // Its image could be anywhere among the options, so only a program
            // that is known by name is looked at.
            let at = args.0.iter().position(|word| {
                let name = base(&word.text);
                name == "rm" || SHELLS.contains(&name.as_str())
            })?;
            return self.with(args.0.get(at..)?, self.origin.many).risk();
        }
        let start = args.0.iter().position(|word| word.text == "exec")? + 1;
        self.wrapped(&IN_CONTAINER, args.0.get(start..)?)
    }

    /// Rules that are the same for many programs.
    fn by_table(self, name: &str, args: Args<'a>) -> Option<Risk> {
        if let Some(risk) = find(SYSTEM_PROGRAMS, name) {
            return Some(*risk);
        }
        let try_only = args.0.iter().any(|word| word.text == "--dry-run");
        if let Some(verbs) = find(RUNNERS, name)
            && !try_only
            && args.has(verbs)
        {
            return Some(Risk::Publishes);
        }
        if CLOUD_PROGRAMS.contains(&name) && args.verb(CLOUD_VERBS) {
            return Some(Risk::Deploys);
        }
        let started = args.0.iter().any(|word| {
            word.text.starts_with("--dangerously")
                || matches!(&*word.text, "--yolo" | "--privileged")
        });
        if started && !TALKERS.contains(&name) {
            return Some(Risk::Unguarded);
        }
        self.interpreter(name, args.0)
            .or_else(|| self.files(name, args))
            .or_else(|| self.database(name, args))
            .or_else(|| {
                let builds = matches!(name, "make" | "just" | "task" | "rake" | "npm" | "pnpm")
                    || matches!(name, "yarn" | "bun" | "mise" | "nx" | "turbo" | "fastlane");
                (builds && args.verb(RUNNER_VERBS)).then_some(Risk::Publishes)
            })
    }

    fn database(self, name: &str, args: Args<'_>) -> Option<Risk> {
        if args.has(DATABASE_WORDS) {
            return Some(Risk::Database);
        }
        if TALKERS.contains(&name) {
            return None;
        }
        let client = DATABASE_PROGRAMS.contains(&name);
        let mut found = Sql::of(args.0.iter()).max(self.own.input);
        if client {
            found = found.max(self.sql());
        }
        (found == Sql::Destroys || (client && found == Sql::Empties)).then_some(Risk::Database)
    }
}

/// `gh` and `glab`: what changes things on the server for others.
fn forge(words: &[&str], args: Args<'_>) -> Option<Risk> {
    let group = words.first().copied().unwrap_or_default();
    let action = words.get(1).copied().unwrap_or_default();
    match (group, action) {
        ("auth", "token") => Some(Risk::Secret),
        ("secret" | "ssh-key" | "gpg-key" | "variable", action) if action != "list" => {
            Some(Risk::Secret)
        }
        (_, "delete" | "merge" | "transfer" | "archive" | "rename") => Some(Risk::Publishes),
        ("release", "create" | "edit" | "upload") => Some(Risk::Publishes),
        ("repo", "create" | "edit" | "sync") => Some(Risk::Publishes),
        ("workflow", "run" | "enable" | "disable") => Some(Risk::Deploys),
        ("api", _) => {
            let method = args.0.iter().any(|word| {
                let word = word
                    .text
                    .trim_start_matches("--method=")
                    .trim_start_matches("-X");
                ["DELETE", "PATCH", "POST", "PUT"].contains(&word.to_uppercase().as_str())
            });
            (method || args.short("fF") || args.long("--field") || args.long("--raw-field"))
                .then_some(Risk::Publishes)
        }
        _ => None,
    }
}
