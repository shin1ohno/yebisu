//! What yebisu itself finds in a call that deserves a second look: it marks
//! the line and adds a step, and says nothing about risk. That nothing was
//! found is never shown, because it proves nothing.
use super::{
    model::{Change, FileChange, Question},
    segments::Segment,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Flag {
    /// Recursive or forced delete, reset, drop.
    Destroys,
    /// Push, publish, deploy, upload.
    Publishes,
    /// Force, or history that is written again.
    Forces,
    /// Text that becomes a program: a pipe to an interpreter, eval, decode.
    Interprets,
    /// sudo, recursive chmod or chown, a check that is skipped.
    Overrides,
    /// A path that usually holds secrets.
    Secret,
    /// A path outside the folder the call runs in.
    Outside,
    /// Settings of the agent, its hooks or the CI.
    Settings,
}

/// Where it was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// A segment of the command.
    Segment(usize),
    /// A file, by its place on the card.
    File(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) flag: Flag,
    pub(crate) place: Place,
}

/// Tools whose `command` is a path, an address or words to look for.
const NO_SHELL: [&str; 3] = ["Read", "WebFetch", "WebSearch"];

pub(crate) fn find(question: &Question, segments: &[Segment], cwd: &str) -> Vec<Found> {
    let mut found = Vec::new();
    if NO_SHELL.contains(&question.tool.as_str()) {
        let flag = path_flag(question.command.trim(), cwd).filter(|_| question.tool == "Read");
        add(&mut found, flag.into_iter().collect(), Place::Segment(0));
        return found;
    }
    for (index, segment) in segments.iter().enumerate() {
        add(
            &mut found,
            segment_flags(&segment.text, cwd),
            Place::Segment(index),
        );
    }
    for (index, file) in question.files.iter().enumerate() {
        add(&mut found, file_flags(file, cwd), Place::File(index));
    }
    found
}

fn segment_flags(segment: &str, cwd: &str) -> Vec<Flag> {
    let words = words(segment);
    let mut flags = command_flags(&words);
    // Commands in a loop, a condition, a group or behind `&` are commands
    // too.
    let inner = segment.split([';', '&', '|', '(', ')', '{', '}', '`', '\n']);
    flags.extend(inner.flat_map(|part| command_flags(&self::words(part))));
    if pipes_to_interpreter(segment) {
        flags.push(Flag::Interprets);
    }
    flags.extend(words.iter().skip(1).filter_map(|word| path_flag(word, cwd)));
    flags
}

fn add(found: &mut Vec<Found>, mut flags: Vec<Flag>, place: Place) {
    flags.sort();
    flags.dedup();
    found.extend(flags.into_iter().map(|flag| Found { flag, place }));
}

/// The words of one segment without its operator, quotes and assignments'
/// names. Only a way to look, never a reading of the shell.
fn words(segment: &str) -> Vec<String> {
    segment
        .split(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | '`' | ';' | '&'))
        .map(|word| {
            word.trim_start_matches(['$', '{', '<', '>', '|'])
                .replace(['"', '\'', '\\'], "")
        })
        .filter(|word| !word.is_empty())
        .collect()
}

const INTERPRETERS: [&str; 15] = [
    "ash", "bash", "dash", "deno", "fish", "ksh", "lua", "node", "perl", "php", "python",
    "python3", "ruby", "sh", "zsh",
];

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// A short option group (`-rf`) with `letter`, or one of the `long` names.
fn has(words: &[String], letter: char, long: &[&str]) -> bool {
    words.iter().any(|word| {
        long.contains(&word.split('=').next().unwrap_or(word))
            || (word.starts_with('-') && !word.starts_with("--") && word.contains(letter))
    })
}

fn command_flags(all: &[String]) -> Vec<Flag> {
    let mut flags = Vec::new();
    // The program and what follows, past words that only say how it is run.
    let skipped = |word: &String| {
        let assignment = word
            .split_once('=')
            .is_some_and(|(name, _)| !name.is_empty() && !name.contains(['/', '-']));
        assignment
            || matches!(
                base(word),
                "!" | "command"
                    | "do"
                    | "doas"
                    | "elif"
                    | "else"
                    | "env"
                    | "exec"
                    | "if"
                    | "nice"
                    | "nohup"
                    | "sudo"
                    | "then"
                    | "time"
                    | "timeout"
                    | "until"
                    | "while"
                    | "xargs"
            )
            // `timeout 60`, `nice -n 5`
            || word.trim_end_matches(['s', 'm', 'h']).parse::<f32>().is_ok()
    };
    if all.iter().any(|word| matches!(base(word), "sudo" | "doas")) {
        flags.push(Flag::Overrides);
    }
    let start = all.iter().position(|word| !skipped(word)).unwrap_or(0);
    let words = &all[start.min(all.len())..];
    let Some(program) = words.first().map(|word| base(word)) else {
        return flags;
    };
    let arguments = &words[1..];
    // Options of these take a value, which is not the verb.
    let valued: &[&str] = match program {
        "git" => &["-C", "-c"],
        "helm" | "kubectl" => &["--context", "--namespace", "-n"],
        _ => &[],
    };
    let mut rest = arguments.iter();
    let verb = loop {
        match rest.next() {
            None => break "",
            Some(word) if valued.contains(&word.as_str()) => {
                rest.next();
            }
            Some(word) if word.starts_with('-') => {}
            Some(word) => break word.as_str(),
        }
    };
    let named = |name: &str| arguments.iter().any(|word| word == name);
    let lower = all.join(" ").to_lowercase();
    let destroys = match program {
        "rm" => has(arguments, 'r', &["--recursive"]) || has(arguments, 'f', &["--force"]),
        "git" => match verb {
            "reset" => named("--hard"),
            "clean" => true,
            "restore" => true,
            "checkout" => named("--") || named("."),
            "stash" => named("drop") || named("clear"),
            "branch" => has(arguments, 'D', &["--delete"]),
            _ => false,
        },
        "find" => named("-delete") || lower.contains("-exec rm"),
        "dd" | "dropdb" | "mkfs" | "shred" | "truncate" | "wipefs" => true,
        "docker" | "podman" => arguments
            .iter()
            .any(|word| matches!(word.as_str(), "rm" | "rmi" | "prune" | "down")),
        "kubectl" | "helm" => matches!(verb, "delete" | "uninstall"),
        "terraform" | "tofu" => verb == "destroy",
        "aws" => verb == "s3" && (named("rm") || named("rb")),
        "gh" => named("delete"),
        _ => false,
    } || [
        "drop table",
        "drop database",
        "drop schema",
        "truncate table",
    ]
    .iter()
    .any(|words| lower.contains(words))
        || (lower.contains("delete from") && !lower.contains(" where "));
    if destroys {
        flags.push(Flag::Destroys);
    }
    let publishes = match program {
        "git" => verb == "push",
        "gh" => named("merge") || named("release") || (named("create") && !named("issue")),
        "docker" | "podman" => verb == "push",
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv" | "gem" => {
            matches!(verb, "publish" | "deploy") || named("publish") || named("deploy")
        }
        "scp" | "sftp" | "twine" | "vercel" | "netlify" | "fly" | "flyctl" | "firebase" => true,
        "rsync" => arguments.iter().any(|word| word.contains(':')),
        "curl" | "wget" | "http" => {
            has(
                arguments,
                'T',
                &[
                    "--upload-file",
                    "--data",
                    "--data-binary",
                    "--form",
                    "--post-file",
                ],
            ) || has(arguments, 'F', &[])
                || named("-d")
                || arguments
                    .iter()
                    .any(|word| matches!(word.as_str(), "POST" | "PUT" | "DELETE" | "PATCH"))
        }
        "aws" | "gcloud" | "gsutil" | "az" => arguments.iter().any(|word| {
            matches!(
                word.as_str(),
                "cp" | "sync" | "deploy" | "put-object" | "mv"
            )
        }),
        "kubectl" => matches!(verb, "apply" | "create" | "replace" | "rollout" | "patch"),
        "terraform" | "tofu" | "pulumi" => matches!(verb, "apply" | "up"),
        "just" | "make" => arguments.iter().any(|word| {
            ["deploy", "publish", "release"]
                .iter()
                .any(|n| word.contains(n))
        }),
        _ => base(program).contains("deploy") || base(program).contains("publish"),
    };
    if publishes {
        flags.push(Flag::Publishes);
    }
    let forces = (program == "git"
        && (matches!(verb, "rebase" | "filter-branch" | "filter-repo")
            || named("--amend")
            || (verb == "push" && has(arguments, 'f', &["--force", "--force-with-lease"]))
            || (verb == "push" && arguments.iter().any(|word| word.starts_with('+')))))
        || (program != "rm" && named("--force"));
    if forces {
        flags.push(Flag::Forces);
    }
    let interprets = match program {
        "eval" => true,
        "base64" | "openssl" => has(arguments, 'd', &["--decode", "-D"]),
        "xxd" => has(arguments, 'r', &[]),
        "source" | "." => lower.contains("curl") || lower.contains("/dev/fd"),
        _ => INTERPRETERS.contains(&program) && (named("-c") || named("-e")),
    };
    if interprets {
        flags.push(Flag::Interprets);
    }
    let overrides = match program {
        "chmod" | "chown" => has(arguments, 'R', &["--recursive"]) || named("777"),
        _ => named("--no-verify") || named("--dangerously-skip-permissions"),
    };
    if overrides {
        flags.push(Flag::Overrides);
    }
    flags
}

/// A segment that begins with a pipe gives its input to the program.
fn pipes_to_interpreter(segment: &str) -> bool {
    let Some(rest) = segment
        .strip_prefix('|')
        .filter(|rest| !rest.starts_with('|'))
    else {
        return false;
    };
    words(rest)
        .iter()
        .find(|word| {
            !matches!(base(word), "sudo" | "env" | "exec" | "xargs") && !word.contains('=')
        })
        .is_some_and(|word| INTERPRETERS.contains(&base(word)))
}

fn is_secret(path: &str) -> bool {
    let lower = path.to_lowercase();
    let name = base(&lower);
    [".ssh/", ".aws/", ".gnupg/", ".kube/", "/secrets/"]
        .iter()
        .any(|folder| lower.contains(folder))
        || matches!(
            name,
            ".env"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
                | "credentials"
                | "credentials.json"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | "id_rsa"
                | "auth.json"
        )
        || (name.starts_with(".env.") && !name.ends_with(".example") && !name.ends_with(".sample"))
        || [".pem", ".p12", ".pfx", ".key", ".keystore"]
            .iter()
            .any(|end| name.ends_with(end))
}

fn is_settings(path: &str) -> bool {
    [
        ".claude/",
        ".codex/",
        ".git/hooks",
        ".github/workflows",
        ".circleci/",
        ".husky/",
        ".config/yebisu-ask",
    ]
    .iter()
    .any(|folder| path.contains(folder))
        || matches!(
            base(path),
            ".claude.json"
                | ".gitlab-ci.yml"
                | ".mcp.json"
                | ".pre-commit-config.yaml"
                | "AGENTS.md"
                | "CLAUDE.md"
                | "Jenkinsfile"
        )
}

/// Files every call may name.
fn is_common(path: &str) -> bool {
    matches!(
        path,
        "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty" | "/"
    ) || [
        "/tmp/",
        "/usr/bin/",
        "/bin/",
        "/usr/local/bin/",
        "/opt/homebrew/bin/",
    ]
    .iter()
    .any(|folder| path.starts_with(folder))
        || path == "/tmp"
}

fn is_outside(path: &str, cwd: &str) -> bool {
    let inside = !cwd.is_empty()
        && path
            .strip_prefix(cwd)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    let climbs = path == ".." || path.starts_with("../") || path.contains("/../");
    climbs || path.starts_with('~') || (path.starts_with('/') && !inside && !is_common(path))
}

fn path_flag(word: &str, cwd: &str) -> Option<Flag> {
    // `--file=/etc/x` and `key=/etc/x` name a path too; an address does not.
    let path = word.split_once('=').map_or(word, |(_, path)| path);
    let path = path.trim_start_matches(['>', '<', '@']);
    if path.contains("://") {
        None
    } else if is_secret(path) {
        Some(Flag::Secret)
    } else if is_settings(path) {
        Some(Flag::Settings)
    } else {
        is_outside(path, cwd).then_some(Flag::Outside)
    }
}

fn file_flags(file: &FileChange, cwd: &str) -> Vec<Flag> {
    let mut flags = Vec::new();
    if file.change == Change::Delete {
        flags.push(Flag::Destroys);
    }
    if is_secret(&file.path) {
        flags.push(Flag::Secret);
    }
    if is_settings(&file.path) {
        flags.push(Flag::Settings);
    }
    if file.path.starts_with(['/', '~', '.']) && is_outside(&file.path, cwd) {
        flags.push(Flag::Outside);
    }
    flags
}

#[cfg(test)]
#[path = "flags_tests.rs"]
mod tests;
