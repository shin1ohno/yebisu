//! What a reader calls a task, a terminal and a program.

use super::{NamedBy, words};
use crate::model::{Foreground, Record, Status};

const SHELLS: [&str; 14] = [
    "ash",
    "bash",
    "csh",
    "dash",
    "elvish",
    "fish",
    "ksh",
    "nu",
    "powershell",
    "pwsh",
    "sh",
    "tcsh",
    "xonsh",
    "zsh",
];

/// Coding agents, which speak in turns.
const AGENTS: [&str; 18] = [
    "aider",
    "amp",
    "claude",
    "claude-code",
    "codex",
    "copilot",
    "crush",
    "cursor-agent",
    "droid",
    "gemini",
    "goose",
    "hermes",
    "kimi",
    "omp",
    "opencode",
    "pi",
    "qwen",
    "swe-agent",
];

/// Programs a person sits in. That one was closed is no news, whatever it was
/// used for.
const SITTING_IN: [&str; 25] = [
    "btop", "emacs", "fzf", "htop", "irb", "k9s", "lazygit", "less", "man", "mc", "more", "mosh",
    "nano", "nvim", "psql", "ranger", "screen", "sqlite3", "tig", "tmux", "top", "vi", "vim",
    "watch", "yazi",
];

/// Programs that run the program that matters.
const RUNNERS: [&str; 10] = [
    "bun", "deno", "env", "node", "nohup", "python", "python3", "ruby", "sudo", "uv",
];

fn program_name(word: &str) -> &str {
    let name = words::base_name(word).trim_start_matches('-');
    name.strip_suffix(".exe").unwrap_or(name)
}

/// The program that an argument vector is about, without its path.
pub(super) fn program(argv: &[String]) -> &str {
    let mut words = argv.iter().map(String::as_str);
    let Some(first) = words.next() else {
        return "";
    };
    let first = program_name(first);
    if RUNNERS.contains(&first)
        && let Some(script) = words.find(|word| !word.starts_with('-') && !word.contains('='))
    {
        let script = program_name(script);
        return script
            .strip_suffix(".js")
            .or_else(|| script.strip_suffix(".mjs"))
            .or_else(|| script.strip_suffix(".py"))
            .unwrap_or(script);
    }
    first
}

pub(super) fn is_agent(argv: &[String]) -> bool {
    AGENTS.contains(&program(argv))
}

/// Whether a program ends when a person leaves it, not when its work is done.
pub(super) fn is_sat_in(argv: &[String]) -> bool {
    let name = program(argv);
    let words = argv[argv.len().min(1)..]
        .iter()
        .filter(|word| !word.starts_with('-'))
        .count();
    SITTING_IN.contains(&name)
        // `ssh host`, but not `ssh host make`; an interpreter without a script.
        || name == "ssh" && words <= 1
        || RUNNERS.contains(&name) && argv.len() == 1
}

/// Whether work can be done inside a program that a person sits in: on another
/// host, or in a window of it. Not in an editor or a pager.
pub(super) fn may_work(argv: &[String]) -> bool {
    matches!(
        program(argv),
        "ssh" | "mosh" | "tmux" | "screen" | "python" | "python3" | "node" | "sqlite3" | "psql"
    )
}

/// An agent that was given one task on its command line and ends with it.
pub(super) fn is_batch(argv: &[String]) -> bool {
    is_agent(argv)
        && argv.iter().any(|word| {
            matches!(
                word.as_str(),
                "-p" | "--print" | "--prompt" | "exec" | "run" | "--message" | "-m" | "--execute"
            )
        })
}

/// A shell that waits for a person, not one that runs a script.
pub(super) fn is_shell(argv: &[String]) -> bool {
    argv.is_empty()
        || (is_shell_program(&argv[0])
            && argv[1..].iter().all(|word| {
                word.starts_with('-') && (word.starts_with("--") || !word.contains('c'))
            }))
}

fn is_shell_program(word: &str) -> bool {
    SHELLS.contains(&program_name(word))
}

pub(super) fn is_prompt(foreground: &Foreground) -> bool {
    if foreground.argv.is_empty() {
        SHELLS.contains(&foreground.name.trim_start_matches('-'))
    } else {
        is_shell(&foreground.argv)
    }
}

/// The command as a person would type it: `sh -c 'cd app && npm test'` is
/// `cd app && npm test`.
pub(super) fn command(argv: &[String]) -> String {
    if let [shell, flags, script, ..] = argv
        && is_shell_program(shell)
        && flags.starts_with('-')
        && !flags.starts_with("--")
        && flags.contains('c')
    {
        return script.trim().to_owned();
    }
    let mut all = String::new();
    for (at, word) in argv.iter().enumerate() {
        if at > 0 {
            all.push(' ');
        }
        all.push_str(if at == 0 { program_name(word) } else { word });
        // Names are clipped far below this.
        if all.len() > 400 {
            break;
        }
    }
    all
}

/// Runs of the same kind under a shell are one task: `cargo test -p a`, then
/// `cargo test`.
pub(super) fn command_key(argv: &[String]) -> String {
    let mut words = argv
        .iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('-'));
    let first = words.next().map(program_name).unwrap_or_default();
    match words.next() {
        Some(second) => format!("{first} {}", words::base_name(second)),
        None => first.to_owned(),
    }
}

/// The task given on an agent's command line.
fn instruction_in(argv: &[String]) -> Option<&str> {
    if !is_agent(argv) {
        return None;
    }
    argv.iter()
        .enumerate()
        .skip(1)
        .rev()
        .filter(|(at, word)| {
            // The value of a flag is not the task.
            !argv[at - 1].starts_with("--")
                && word.chars().any(|c| c.is_whitespace() || c >= '\u{2e80}')
        })
        .map(|(_, word)| word.as_str())
        .next()
}

/// A title without the sign that agents turn in front of it.
pub(super) fn without_spinner(title: &str) -> &str {
    let text = title.trim_start_matches(|c: char| {
        c.is_whitespace()
            || matches!(c, '✳' | '✻' | '✶' | '✢' | '✽' | '·' | '●' | '⏺' | '*')
            || ('\u{2800}'..='\u{28ff}').contains(&c)
    });
    text.trim()
}

/// A window title that names a task: neither a program, nor a path, nor the
/// `user@host` a shell writes.
pub(super) fn clean_title<'a>(title: &'a str, record: &Record) -> Option<&'a str> {
    let text = without_spinner(title);
    let lower = text.to_lowercase();
    let generic = text.chars().count() < 3
        || matches!(
            lower.as_str(),
            "claude code" | "codex cli" | "terminal" | "new session"
        )
        || AGENTS.contains(&lower.as_str())
        || SHELLS.contains(&lower.as_str())
        || text.starts_with(['/', '~'])
        || (text.contains('@') && text.contains(':') && !text.contains(' '))
        || lower == program(&record.argv).to_lowercase()
        || lower == words::base_name(&record.cwd).to_lowercase()
        || lower.starts_with(&command(&record.argv).to_lowercase());
    (!generic).then_some(text)
}

/// What a status calls its task.
pub(super) fn status_title(status: &Status) -> Option<&str> {
    let title = status.title.trim();
    (!title.is_empty()).then_some(title)
}

/// The terminal's name, or its address.
pub(super) fn terminal(record: &Record) -> String {
    match record.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => words::name(name),
        _ => words::name(&record.address),
    }
}

fn label(record: &Record) -> Option<&str> {
    ["task", "title", "name", "issue", "role"]
        .iter()
        .find_map(|key| record.labels.get(*key))
        .or_else(|| record.labels.values().next())
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
}

/// What is known about a task that could name it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Hints<'a> {
    pub title: Option<&'a str>,
    pub instruction: Option<&'a str>,
    /// A command under a shell, or the one the terminal was started with.
    pub command: Option<&'a str>,
    /// Other tasks of this terminal carry its name too, so it tells nothing.
    pub shared: bool,
    /// Another task of this terminal has the same title: it is the session's.
    pub same_title: bool,
}

pub(super) fn task(record: &Record, hints: Hints<'_>) -> (String, NamedBy) {
    let instruction = hints.instruction.or_else(|| instruction_in(&record.argv));
    let named = record
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty());
    let directory = words::base_name(&record.cwd);
    let by_terminal = named
        .map(|name| (name, NamedBy::Terminal))
        .or_else(|| label(record).map(|label| (label, NamedBy::Label)));
    let by_words = hints
        .instruction
        .map(|words| (words, NamedBy::Instruction))
        .or_else(|| hints.command.map(|command| (command, NamedBy::Command)));
    let (first, second) = if hints.shared {
        (by_words, by_terminal)
    } else {
        (by_terminal, by_words)
    };
    let by_title = hints.title.map(|title| (title, NamedBy::Title));
    let first_words = by_words.filter(|_| hints.same_title);
    let (text, by) = first_words
        .or(by_title)
        .or(first)
        .or(second)
        .or_else(|| instruction.map(|words| (words, NamedBy::Instruction)))
        .or_else(|| (!directory.is_empty()).then_some((directory, NamedBy::Directory)))
        .unwrap_or((&record.address, NamedBy::Terminal));
    (words::name(text), by)
}

#[cfg(test)]
#[path = "naming_tests.rs"]
mod tests;
