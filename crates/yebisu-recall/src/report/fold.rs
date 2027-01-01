//! `Committed 5179a47, ran 3 shell commands · 1 failed`: the one line that
//! Claude Code leaves of a group of commands once the group is over. On most
//! screens it is all that remains of tests and commits. The wording is that of
//! 2.1.358, recorded with real git and a stand-in for gh.

use super::words;
use crate::extract::Line;

/// Rows over which a narrow window breaks such a line.
const ROWS: usize = 3;
/// Bytes of a line that can be one.
const MAX_LINE: usize = 400;

/// What became of a group of commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Fold {
    /// Commands that are only counted: neither those behind `commits` and
    /// `requests`, nor those that showed a file.
    pub ran: u32,
    /// How many of `ran` failed.
    pub failed: u32,
    /// The short ids, and whether each took the place of the commit before it.
    pub commits: Vec<(String, bool)>,
    /// The numbers of pull requests, and whether each was merged.
    pub requests: Vec<(u32, bool)>,
    /// Files that were read, or anything else that is counted apart.
    pub shows: bool,
}

/// What the parts before told about ids that follow a comma.
#[derive(Clone, Copy)]
enum Part {
    Commit { amends: bool },
    Other,
}

/// Reads such a line at the start of `lines`, and returns its whole text.
pub(super) fn at(lines: &[Line]) -> Option<(Fold, String)> {
    let first = words::bare(&lines.first()?.text);
    // Most lines are none, and are told by their first word.
    if verb(first).is_none() && !first.contains(", ran ") {
        return None;
    }
    let joined = lines
        .iter()
        .take(ROWS - 1)
        .take_while(|line| line.joins_next);
    // The longest first: `ran 1 shell command` may go on with `· 1 failed`.
    (1..=joined.count() + 1).rev().find_map(|rows| {
        let mut whole = first.to_owned();
        // The dot before `1 failed` is no gutter of the row it begins.
        for line in lines.iter().take(rows).skip(1) {
            words::join(&mut whole, words::main_column(&line.text));
        }
        read(&whole).map(|fold| (fold, words::quote(&whole)))
    })
}

/// The verb of a part and what follows it, when the line can be one of these.
fn verb(part: &str) -> Option<(&'static str, &str)> {
    const VERBS: [&str; 15] = [
        "ran",
        "committed",
        "amended commit",
        "cherry-picked",
        "created PR",
        "merged PR",
        "read",
        "listed",
        "searched for",
        "pushed to",
        "merged",
        "rebased onto",
        "edited PR",
        "commented on PR",
        "closed PR",
    ];
    VERBS.iter().find_map(|verb| {
        let start = part.get(..verb.len()).filter(|start| start.is_ascii())?;
        // The first part begins with a capital letter.
        let same = start[..1].eq_ignore_ascii_case(&verb[..1]) && start[1..] == verb[1..];
        let rest = part[verb.len()..].strip_prefix(' ')?;
        same.then_some((*verb, rest))
    })
}

/// Reads one whole line. Every part has to be known, for a sentence that merely
/// begins like this is what somebody said; but behind any part the exact count
/// of commands is no accident.
pub(super) fn read(text: &str) -> Option<Fold> {
    let mut text = text.trim();
    if text.len() > MAX_LINE {
        return None;
    }
    // `(ctrl+o to expand)`
    if let Some((line, _)) = text.split_once(" (ctrl+").filter(|_| text.ends_with(')')) {
        text = line;
    }
    let mut fold = Fold::default();
    let (parts, failed) = match text.split_once(" · ") {
        Some((parts, failed)) => (parts, failed.strip_suffix(" failed")?.parse().ok()?),
        None => (text, 0),
    };
    fold.failed = failed;
    let counts = parts.ends_with(" shell command") || parts.ends_with(" shell commands");
    let mut before = Part::Other;
    for (at, part) in parts.split(", ").enumerate() {
        before = match fold.part(at == 0, part, before) {
            Some(before) => before,
            // Something else that is counted apart.
            None if counts => {
                fold.shows = true;
                Part::Other
            }
            None => return None,
        };
    }
    (!counts || fold.ran > 0).then_some(fold)
}

impl Fold {
    /// Takes one part in, if it is known.
    fn part(&mut self, first: bool, part: &str, before: Part) -> Option<Part> {
        let Some((verb, rest)) = verb(part) else {
            // `Committed 599e53e, b85eec5`
            let Part::Commit { amends } = before else {
                return None;
            };
            self.commits.push((id(part)?, amends));
            return Some(before);
        };
        // Only the first part begins a sentence.
        if first != part.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        match verb {
            "ran" => {
                let (number, what) = rest.split_once(' ')?;
                if !matches!(what, "shell command" | "shell commands") {
                    return None;
                }
                self.ran = number.parse().ok()?;
            }
            "committed" | "cherry-picked" | "amended commit" => {
                let amends = verb == "amended commit";
                self.commits.push((id(rest)?, amends));
                return Some(Part::Commit { amends });
            }
            "created PR" | "merged PR" => {
                let number = rest.strip_prefix('#')?.parse().ok()?;
                self.requests.push((number, verb == "merged PR"));
            }
            "read" | "listed" | "searched for" => {
                rest.split_once(' ')?.0.parse::<u32>().ok()?;
                self.shows = true;
            }
            // `pushed to main`: a name, not the rest of a sentence.
            "pushed to" | "merged" | "rebased onto" if rest.contains(' ') => return None,
            "edited PR" | "commented on PR" | "closed PR" => {
                rest.strip_prefix('#')?.parse::<u32>().ok()?;
            }
            _ => {}
        }
        Some(Part::Other)
    }
}

/// An abbreviated commit id.
fn id(text: &str) -> Option<String> {
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    ((7..=40).contains(&text.len()) && text.chars().all(hex)).then(|| text.to_owned())
}

#[cfg(test)]
#[path = "fold_tests.rs"]
mod tests;
