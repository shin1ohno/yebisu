//! The commits that were made in a repository in some time. Its history cannot
//! tell that alone: it has the commits of others as well, and not those that were
//! amended or rebased away. Git's log of its branches has both.

use super::ask::{Git, text};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

/// Entries that are read, the newest first.
const ENTRIES: &str = "--max-count=20000";

/// A commit that was made here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Made {
    /// Seconds since 1970.
    pub at: u64,
    pub id: String,
    pub short: String,
    pub subject: String,
    pub branch: String,
    /// The short ids that it had before.
    pub was: Vec<String>,
    /// When its author wrote it. It stays when a commit is amended or rebased.
    written: String,
    /// The commit that it took the place of.
    instead: Option<String>,
}

/// An entry of the log of one branch, or of `HEAD`.
struct Entry<'a> {
    name: &'a str,
    at: u64,
    id: &'a str,
    short: &'a str,
    written: &'a str,
    act: &'a str,
    subject: &'a str,
}

/// The commits that were made from `from` to `to`, in seconds, the oldest first.
pub(super) fn made(git: &Git<'_>, top: &Path, from: u64, to: u64) -> Option<Vec<Made>> {
    let args = [
        "log",
        "--walk-reflogs",
        "--all",
        ENTRIES,
        "--date=unix",
        "--abbrev=7",
        "--no-show-signature",
        "--no-decorate",
        "--no-color",
        "--no-notes",
        "--no-patch",
        "--encoding=UTF-8",
        "--format=%gD%x00%H%x00%h%x00%an %at%x00%gs%x00%s",
        "--",
    ];
    // A repository without a single commit has no log.
    let told = text(git.ask_any(top, &[], &args)?);
    let mut all: Vec<Made> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    let entries: Vec<Entry<'_>> = told.lines().filter_map(entry).collect();
    // What each branch was before its newer entries.
    let mut later: HashMap<&str, usize> = HashMap::new();
    // A rebase works without a branch, and names it when it is over.
    let mut rebased = "";
    for entry in &entries {
        if let Some((_, branch)) = entry.act.split_once("returning to refs/heads/") {
            rebased = branch;
        }
        if let Some(at) = later.remove(entry.name)
            && let Some(made) = all.get_mut(at)
        {
            made.instead = Some(entry.id.to_owned());
        }
        if !is_made(entry.act) || !(from..=to).contains(&entry.at) {
            continue;
        }
        let at = *known.entry(entry.id).or_insert_with(|| {
            all.push(Made {
                at: entry.at,
                id: entry.id.to_owned(),
                short: entry.short.to_owned(),
                subject: entry.subject.to_owned(),
                written: entry.written.to_owned(),
                ..Made::default()
            });
            all.len() - 1
        });
        all[at].at = all[at].at.min(entry.at);
        if let Some(branch) = entry.name.strip_prefix("refs/heads/") {
            all[at].branch = branch.to_owned();
        } else if all[at].branch.is_empty() && entry.act.starts_with("rebase") {
            all[at].branch = rebased.to_owned();
        }
        if entry.act.starts_with("commit (amend)") {
            later.insert(entry.name, at);
        }
    }
    // Entries of one second stand in the order of the log, the newest first.
    all.reverse();
    all.sort_by_key(|made| made.at);
    Some(all)
}

fn entry(line: &str) -> Option<Entry<'_>> {
    let mut parts = line.splitn(6, '\0');
    let (name, at) = parts.next()?.rsplit_once("@{")?;
    Some(Entry {
        name,
        at: at.strip_suffix('}')?.parse().ok()?,
        id: parts.next()?,
        short: parts.next()?,
        written: parts.next()?,
        act: parts.next()?,
        subject: parts.next()?,
    })
}

/// Whether an entry is about a new commit, and not about a branch that moved.
fn is_made(act: &str) -> bool {
    let (what, rest) = act.split_once(':').unwrap_or((act, ""));
    match what.split([' ', '(']).next().unwrap_or_default() {
        "commit" | "cherry-pick" | "revert" | "am" => true,
        "merge" | "pull" => rest.contains("Merge made by"),
        "rebase" => [
            "pick", "reword", "edit", "squash", "fixup", "continue", "merge",
        ]
        .iter()
        .any(|step| what.contains(&format!("({step})"))),
        _ => false,
    }
}

/// Leaves the commits that still stand, each with the ids it had before, and tells
/// how many others there were.
pub(super) fn settle(made: &mut Vec<Made>, standing: &HashSet<String>) -> u32 {
    let (mut stand, fallen): (Vec<Made>, Vec<Made>) = std::mem::take(made)
        .into_iter()
        .partition(|made| standing.contains(&made.id));
    let mut gone = 0;
    // One that was amended twice leads back step by step.
    for old in fallen.into_iter().rev() {
        let follows = |new: &&mut Made| {
            new.instead.as_ref() == Some(&old.id)
                || new.at >= old.at && new.written == old.written && new.subject == old.subject
        };
        match stand.iter_mut().find(follows) {
            Some(new) => {
                new.instead = old.instead.or(new.instead.take());
                new.was.push(old.short);
            }
            None => gone += 1,
        }
    }
    *made = stand;
    gone
}
