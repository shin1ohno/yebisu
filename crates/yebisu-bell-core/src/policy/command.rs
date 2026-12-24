//! Finds risky programs in a shell command. The rules name everyday slips; see
//! the parent module for what they cannot do.

use super::{
    Risk, path,
    shell::{self, Simple, Word},
    tables::{
        CLOUD_PROGRAMS, CLOUD_VERBS, CODE_MARKS, DATABASE_PROGRAMS, DATABASE_WORDS,
        DESTRUCTIVE_SQL, FETCHERS, INTERPRETERS, LOOKS, READERS, RUNNER_VERBS, RUNNERS, SHELLS,
        SUBCOMMAND_WRAPPERS, SYSTEM_PROGRAMS, TALKERS, TOOL_VERBS, VALUED, WRAPPERS, WRITERS,
    },
};
use crate::text;

/// Longer commands are not analysed; nobody can check them on a phone either.
const MAX_COMMAND: usize = 64 * 1024;
/// More commands than this in one text are not analysed: each looks at all that
/// feed it.
const MAX_COMMANDS: usize = 1_024;
/// Commands inside the text of commands: `sh -c "ssh host '...'"`.
const MAX_NESTED: usize = 6;

pub(super) fn risk(command: &str) -> Option<Risk> {
    examine(command, 0)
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

fn examine(command: &str, nested: usize) -> Option<Risk> {
    let readable = command.len() <= MAX_COMMAND
        && nested <= MAX_NESTED
        && command
            .chars()
            .all(|character| matches!(character, '\n' | '\t') || text::is_plain(character));
    let Some(commands) = readable.then(|| shell::read(command)).flatten() else {
        return Some(Risk::Unreadable);
    };
    if commands.len() > MAX_COMMANDS {
        return Some(Risk::Unreadable);
    }
    commands.iter().find_map(|simple| {
        let upstream = commands.get(simple.upstream.clone()).unwrap_or_default();
        simple
            .writes
            .iter()
            .find_map(|target| path::write_risk(&target.text))
            .or_else(|| {
                Call {
                    words: &simple.words,
                    simple,
                    upstream,
                    many: false,
                    nested,
                }
                .risk()
            })
    })
}

fn joined(words: &[Word]) -> String {
    let words: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
    words.join(" ")
}

/// The program's name without its folder. macOS also starts `RM`.
fn base(word: &str) -> String {
    word.rsplit('/').next().unwrap_or_default().to_lowercase()
}

fn is_assignment(word: &str) -> bool {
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

fn is_version_of(name: &str, program: &str) -> bool {
    name.strip_prefix(program).is_some_and(|rest| {
        rest.bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

/// One program with its arguments.
#[derive(Clone, Copy)]
struct Call<'a> {
    words: &'a [Word],
    simple: &'a Simple,
    upstream: &'a [Simple],
    /// Started once per found file, by `find` or `xargs`.
    many: bool,
    nested: usize,
}

impl<'a> Call<'a> {
    fn risk(self) -> Option<Risk> {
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
        let name = base(&program.text);
        if let Some(valued) = find(WRAPPERS, &name) {
            return self.wrapped(&name, args, valued);
        }
        if SHELLS.contains(&name.as_str()) {
            return self.shell(args);
        }
        if let Some((first, rest)) = args.split_first()
            && SUBCOMMAND_WRAPPERS.contains(&(name.as_str(), first.text.as_str()))
        {
            return self.wrapped(&name, rest, &["-p", "--package", "--python", "--with"]);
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
            "eval" => self.text(&joined(args.0)),
            "." | "source" => args.0.first().filter(|file| file.fed).map(|_| Risk::Unseen),
            "rm" => (self.many
                || args.short("rRf")
                || args.long("--recursive")
                || args.long("--force")
                || args.0.iter().any(|word| word.pattern))
            .then_some(Risk::Deletes),
            "shred" | "srm" | "rimraf" | "truncate" | "wipe" => Some(Risk::Deletes),
            "unlink" | "rmdir" if self.many => Some(Risk::Deletes),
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
                .and_then(|at| self.with(args.0.get(at + 1..)?, false).risk()),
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
                let harmless = ["", "status", "report", "devices", "ask-test"];
                (!harmless.contains(&first)).then_some(Risk::Unguarded)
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
            other if other.starts_with("mkfs") || other.starts_with("newfs") => Some(Risk::Disk),
            _ => None,
        };
        found.or_else(|| self.by_table(&name, args))
    }

    /// The same call for other words.
    fn with(self, words: &'a [Word], many: bool) -> Self {
        Self {
            words,
            many,
            ..self
        }
    }

    /// Text that a shell will read.
    fn text(self, command: &str) -> Option<Risk> {
        examine(command, self.nested + 1)
    }

    fn wrapped(self, name: &str, args: &'a [Word], valued: &[&str]) -> Option<Risk> {
        // `command -v rm` only asks where a program is.
        if name == "command" && Args(args.get(..1)?).short("vV") {
            return None;
        }
        let mut at = 0;
        while let Some(word) = args.get(at) {
            let option = word.text.as_str();
            if option == "--" {
                at += 1;
                break;
            }
            if name == "env" && (option.starts_with("-S") || option.starts_with("--split")) {
                return self.text(&joined(&args[at..]).replacen("-S", "", 1));
            }
            let assigned = name == "env" && is_assignment(option);
            if !assigned && (!option.starts_with('-') || option == "-") {
                break;
            }
            at += 1 + usize::from(valued.contains(&option));
        }
        // `timeout 5 cmd`, `flock file cmd`: one word of their own first.
        at += usize::from(matches!(name, "timeout" | "gtimeout" | "flock"));
        let many = self.many || matches!(name, "xargs" | "parallel");
        self.with(args.get(at..)?, many).risk()
    }

    fn shell(self, args: &'a [Word]) -> Option<Risk> {
        let mut script = false;
        let mut at = 0;
        while let Some(word) = args.get(at) {
            let option = word.text.as_str();
            if !option.starts_with(['-', '+']) || option == "-" {
                break;
            }
            script |= option.starts_with('-') && !option.starts_with("--") && option.contains('c');
            // `-euo pipefail`: the last letter takes the next word.
            let valued = matches!(option, "--rcfile" | "--init-file")
                || (!option.starts_with("--") && option.ends_with(['o', 'O']));
            at += 1 + usize::from(valued);
        }
        let operand = args.get(at).filter(|word| word.text != "-");
        match operand {
            Some(text) if script => self.text(&text.text),
            Some(file) => file.fed.then_some(Risk::Unseen),
            None if !self.upstream.is_empty() => Some(Risk::Unseen),
            None => self.simple.input.iter().find_map(|input| self.text(input)),
        }
    }

    fn found_files(self, args: &'a [Word]) -> Option<Risk> {
        args.iter().enumerate().find_map(|(at, word)| {
            match word.text.as_str() {
                "-delete" => return Some(Risk::Deletes),
                "-exec" | "-execdir" | "-ok" | "-okdir" => {}
                _ => return None,
            }
            let rest = args.get(at + 1..)?;
            let end = rest
                .iter()
                .position(|word| matches!(&*word.text, ";" | "+"))
                .unwrap_or(rest.len());
            self.with(&rest[..end], true).risk()
        })
    }

    fn remote(self, args: &'a [Word]) -> Option<Risk> {
        let mut at = 0;
        while let Some(option) = args.get(at).map(|word| word.text.as_str()) {
            if !option.starts_with('-') {
                break;
            }
            let valued = option.len() == 2 && "bcDEeFIiJLlmOopQRSWw".contains(&option[1..]);
            at += 1 + usize::from(valued);
        }
        let command = joined(args.get(at + 1..).unwrap_or_default());
        if !command.is_empty() {
            return self.text(&command);
        }
        if !self.upstream.is_empty() {
            return Some(Risk::Unseen);
        }
        self.simple.input.iter().find_map(|input| self.text(input))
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
            return self.with(args.0.get(at..)?, false).risk();
        }
        let start = args.0.iter().position(|word| word.text == "exec")? + 1;
        let mut at = start;
        while let Some(option) = args.0.get(at).map(|word| word.text.as_str()) {
            if !option.starts_with('-') {
                break;
            }
            let valued = matches!(
                option,
                "-e" | "-u" | "-w" | "--env" | "--user" | "--workdir"
            );
            at += 1 + usize::from(valued);
        }
        self.with(args.0.get(at + 1..)?, false).risk()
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
        self.interpreter(name, args)
            .or_else(|| self.files(name, args))
            .or_else(|| self.database(name, args))
            .or_else(|| {
                let builds = matches!(name, "make" | "just" | "task" | "rake" | "npm" | "pnpm")
                    || matches!(name, "yarn" | "bun" | "mise" | "nx" | "turbo" | "fastlane");
                (builds && args.verb(RUNNER_VERBS)).then_some(Risk::Publishes)
            })
    }

    /// Code for an interpreter: from a pipe it is unseen, on the command line
    /// only a few words of it are understood.
    fn interpreter(self, name: &str, args: Args<'_>) -> Option<Risk> {
        if !INTERPRETERS
            .iter()
            .any(|program| is_version_of(name, program))
        {
            return None;
        }
        let file = args.0.first().filter(|word| word.text != "-");
        if file.is_some_and(|file| file.fed) {
            return Some(Risk::Unseen);
        }
        let fetched = self.upstream.iter().any(|simple| {
            simple
                .words
                .iter()
                .any(|word| FETCHERS.contains(&base(&word.text).as_str()))
        });
        if file.is_none() && fetched {
            return Some(Risk::Unseen);
        }
        let inline = args.0.iter().any(|word| {
            let option = word.text.as_str();
            matches!(option, "--eval" | "--print" | "eval")
                || (option.starts_with('-')
                    && !option.starts_with("--")
                    && option.ends_with(['c', 'e', 'p', 'r']))
        });
        let texts = args.0.iter().map(|word| &word.text).filter(|_| inline);
        texts.chain(&self.simple.input).find_map(|code| {
            let code = code.to_lowercase();
            CODE_MARKS
                .iter()
                .find(|(mark, _)| code.contains(mark))
                .map(|(_, risk)| *risk)
        })
    }

    /// Files named in the arguments.
    fn files(self, name: &str, args: Args<'_>) -> Option<Risk> {
        let mut files: Vec<&str> = Vec::new();
        let mut options = args.0.iter().map(|word| word.text.as_str());
        while let Some(word) = options.next() {
            if matches!(name, "scp" | "sftp") && word == "-i" {
                // The key to log in with is used, not copied.
                options.next();
                continue;
            }
            // `--file=x`, `field=@x`, `host:x`.
            let word = word.rsplit(['=', '@', ':']).next().unwrap_or_default();
            files.push(word);
        }
        if READERS.contains(&name) {
            let pattern = matches!(
                name,
                "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" | "sed"
            ) || matches!(name, "awk" | "gawk" | "jq" | "yq");
            let first = args.0.iter().position(|word| !word.text.starts_with('-'));
            let read = files.iter().enumerate();
            let mut read = read.filter(|(at, _)| !(pattern && Some(*at) == first));
            if read.any(|(_, file)| path::is_secret(file)) {
                return Some(Risk::Secret);
            }
        }
        if self
            .simple
            .reads
            .iter()
            .any(|file| path::is_secret(&file.text))
        {
            return Some(Risk::Secret);
        }
        let in_place = matches!(name, "sed" | "gsed" | "perl" | "ruby")
            && args.0.iter().any(|word| {
                let option = word.text.as_str();
                option.starts_with("-i") || option.starts_with("--in-place") || option == "-pi"
            });
        if in_place || WRITERS.contains(&name) {
            return files.iter().find_map(|file| path::write_risk(file));
        }
        if matches!(name, "cp" | "ln" | "install" | "scp" | "rsync" | "ditto") {
            return files.last().and_then(|file| path::write_risk(file));
        }
        None
    }

    fn database(self, name: &str, args: Args<'_>) -> Option<Risk> {
        if args.has(DATABASE_WORDS) {
            return Some(Risk::Database);
        }
        if TALKERS.contains(&name) {
            return None;
        }
        let client = DATABASE_PROGRAMS.contains(&name);
        let own = args.0.iter().map(|word| &word.text);
        let piped = self.upstream.iter().filter(|_| client).flat_map(|simple| {
            simple
                .words
                .iter()
                .map(|word| &word.text)
                .chain(&simple.input)
        });
        own.chain(&self.simple.input).chain(piped).find_map(|text| {
            let text = text::clean_line(text).to_lowercase();
            let always = DESTRUCTIVE_SQL.iter().any(|words| text.contains(words));
            let truncates = client && (text.contains("truncate ") || text.contains("delete from "));
            (always || truncates).then_some(Risk::Database)
        })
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

/// The words after a program's name.
#[derive(Clone, Copy)]
pub(super) struct Args<'a>(pub &'a [Word]);

impl<'a> Args<'a> {
    fn options(self) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .map(|word| word.text.as_str())
            .take_while(|word| *word != "--")
            .filter(|word| word.len() > 1 && word.starts_with('-'))
    }

    /// Any of these letters, also in a group such as `-xvf`.
    pub fn short(self, letters: &str) -> bool {
        self.options().any(|option| {
            !option.starts_with("--") && option[1..].contains(|letter| letters.contains(letter))
        })
    }

    /// A long option, also shortened as GNU programs and git allow.
    pub fn long(self, option: &str) -> bool {
        self.options().any(|given| {
            let name = given.split('=').next().unwrap_or_default();
            name.len() >= 4 && name.starts_with("--") && option.starts_with(name)
        })
    }

    /// Everything that is neither an option nor the value of one of `valued`.
    fn words(self, valued: &[&str]) -> Vec<&'a str> {
        let mut words = Vec::new();
        let mut all = self.0.iter().map(|word| word.text.as_str());
        while let Some(word) = all.next() {
            if valued.contains(&word) {
                all.next();
            } else if !word.starts_with('-') {
                words.push(word);
            }
        }
        words
    }

    /// One of these words, as it stands.
    pub fn has(self, words: &[&str]) -> bool {
        self.0
            .iter()
            .any(|word| words.contains(&word.text.as_str()))
    }

    /// One of these verbs alone or in front, as in `delete-bucket`.
    pub fn verb(self, verbs: &[&str]) -> bool {
        self.0.iter().any(|word| {
            let first = word.text.split(['-', ':', '_']).next().unwrap_or_default();
            verbs.contains(&first) || verbs.contains(&word.text.as_str())
        })
    }
}
