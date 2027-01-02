//! What Codex's own command line says about the conversation it shows.

use super::Seat;
use std::path::PathBuf;

/// The words of one command line.
pub(super) enum Words {
    /// One word per argument, as the program itself got them.
    Exact(Vec<String>),
    /// Cut at every space: `codex "update the docs"` and `codex update the
    /// docs` look the same.
    Cut(Vec<String>),
}

/// Commands of `codex` that show no thread of the app server.
const OTHER_COMMANDS: &[&str] = &[
    // keep-sorted start
    "app",
    "app-server",
    "apply",
    "archive",
    "completion",
    "debug",
    "delete",
    "doctor",
    "e",
    "exec",
    "exec-server",
    "features",
    "help",
    "login",
    "logout",
    "mcp",
    "mcp-server",
    "migrate-nfs-db",
    "migrate-rollouts",
    "plugin",
    "queue",
    "remote-control",
    "review",
    "sandbox",
    "unarchive",
    "update",
    // keep-sorted end
];
/// Those that hardly begin a sentence. A line that was cut at its spaces is one
/// of the others only when nothing follows: a program too many ends a question
/// early, and one too few lets a command run that nobody sees.
const NO_SENTENCE: &[&str] = &[
    "app-server",
    "exec",
    "exec-server",
    "mcp-server",
    "migrate-nfs-db",
    "migrate-rollouts",
    "remote-control",
];
/// Options that are followed by a value, which is no command.
const VALUED: &[&str] = &[
    "--add-dir",
    "--ask-for-approval",
    "--cd",
    "--config",
    "--disable",
    "--enable",
    "--env",
    "--image",
    "--local-provider",
    "--model",
    "--profile",
    "--remote",
    "--remote-auth-token-env",
    "--sandbox",
    "-C",
    "-a",
    "-c",
    "-i",
    "-m",
    "-p",
    "-s",
];

/// Whether the first word is Codex itself, and not the Node script that some
/// installations start first.
pub(super) fn is_codex(program: &str) -> bool {
    let name = program.rsplit('/').next().unwrap_or(program);
    // Releases carry the name of their system: `codex-aarch64-apple-darwin`.
    name == "codex" || name.starts_with("codex-aarch64") || name.starts_with("codex-x86_64")
}

/// What the next word that is no option is.
enum Next {
    CommandOrMessage,
    Conversation,
    Message,
}

/// Fills in what the words tell. `None` when this is not Codex's own terminal
/// client with the shared server.
pub(super) fn read(words: Words, mut seat: Seat) -> Option<Seat> {
    let (words, exact) = match words {
        Words::Exact(words) => (words, true),
        Words::Cut(words) => (words, false),
    };
    let mut words = words.into_iter();
    if !is_codex(&words.next()?) {
        return None;
    }
    let mut next = Next::CommandOrMessage;
    while let Some(word) = words.next() {
        if word == "--no-daemon" {
            return None;
        }
        if word == "--" {
            break;
        }
        if let Some(folder) = folder(&word, &mut words) {
            seat.folder = seat.folder.map(|started_in| started_in.join(folder));
            // A folder with a space in its name was cut, too.
            seat.loose |= !exact;
            continue;
        }
        if word.starts_with('-') {
            if VALUED.contains(&word.as_str()) {
                words.next();
            } else if word == "--last" && matches!(next, Next::Conversation) {
                next = Next::Message;
            }
            continue;
        }
        match next {
            Next::Message => break,
            Next::Conversation => {
                // It can also be a name that the person gave.
                seat.thread = is_thread(&word).then_some(word);
                next = Next::Message;
            }
            Next::CommandOrMessage if word == "resume" => {
                next = Next::Conversation;
                seat.loose = true;
            }
            Next::CommandOrMessage if word == "agents" => {
                next = Next::Message;
                seat.loose = true;
            }
            Next::CommandOrMessage => {
                let other = OTHER_COMMANDS.contains(&word.as_str())
                    && (exact || NO_SENTENCE.contains(&word.as_str()) || words.next().is_none());
                return (!other).then_some(seat);
            }
        }
    }
    // It names its conversation.
    if seat.thread.is_some() && exact {
        seat.loose = false;
    }
    Some(seat)
}

/// The value of `-C` in every form that Codex takes.
fn folder(word: &str, rest: &mut impl Iterator<Item = String>) -> Option<PathBuf> {
    if word == "-C" || word == "--cd" {
        return Some(PathBuf::from(rest.next()?));
    }
    let value = match word.strip_prefix("--cd=") {
        Some(value) => value,
        None => {
            let value = word.strip_prefix("-C")?;
            value.strip_prefix('=').unwrap_or(value)
        }
    };
    Some(PathBuf::from(value))
}

/// Threads are named by UUIDs.
fn is_thread(word: &str) -> bool {
    word.len() == 36
        && word.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}
