//! What Git knows of a night. A screen shows a part of it, an agent's words
//! another one, and after an amended commit both are wrong: so a commit is counted
//! here, and given to the terminal whose command made it.

use super::{
    By,
    command::Command,
    family::depth,
    history::History,
    marks::{Mark, What},
    night::Read,
    words,
};
use crate::model::{Moment, TerminalUid};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

/// A repository in which terminals of the night were.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Repository {
    /// Its working tree, or the one that was asked about first.
    pub folder: String,
    /// The branch that others build on; empty when nobody can tell.
    pub main: String,
    /// There is another repository to push to.
    pub remote: bool,
    /// The commits that were made here in the night and still stand, the oldest
    /// first, and the newest only when there are very many.
    pub commits: Vec<Commit>,
    /// How many they are in all.
    pub count: u32,
    /// Others that were made in the night and that no branch has any more.
    #[serde(skip_serializing_if = "super::none")]
    pub gone: u32,
    /// Tags that were set in the night.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Files that were changed and not committed when the report was made: some
    /// names, and how many they are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(skip_serializing_if = "super::none")]
    pub changes: u32,
    /// New files and folders that Git does not follow.
    #[serde(skip_serializing_if = "super::none")]
    pub new: u32,
    /// The terminals that worked in it.
    pub terminals: Vec<TerminalUid>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commit {
    pub at: Moment,
    /// As short as Git prints it.
    pub id: String,
    pub subject: String,
    /// Empty when that branch is gone.
    pub branch: String,
    /// It is in the branch that others build on.
    pub merged: bool,
    /// Another repository has it, as far as this one knows.
    pub pushed: bool,
    /// The ids it had before it was amended or rebased. They are on screens and in
    /// what agents said.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    /// The terminal whose task made it, when that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<TerminalUid>,
}

/// A folder about which Git could not be asked. One that the owner excluded is only
/// counted, in [`super::Beside::excluded`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    pub folder: String,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It is not there any more.
    Gone,
    /// There is no Git on the host.
    NoGit,
    /// Git refused, failed, or took too long.
    #[serde(other)]
    Unreadable,
}

/// What a host found in some folders. Those in no repository are in neither list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repositories {
    pub all: Vec<Repository>,
    /// Folders, each with the index of its repository.
    pub places: Vec<(String, usize)>,
    pub unread: Vec<Unread>,
    /// Folders that the owner excluded, as they were asked about. A name can be what
    /// nobody should read, so a report has only their number.
    pub excluded: Vec<String>,
}

/// Git writes seconds, and a command is over a little later than its commit.
const SECOND: u64 = 1_000;
/// A command whose end nobody saw is over after this time.
const COMMAND_MS: u64 = 10 * 60_000;
/// Folders of one terminal.
const FOLDERS: usize = 32;

/// Commits of one repository that are told one by one, and names in a list.
const COMMITS: usize = 200;
const NAMES: usize = 8;
/// Repositories and folders of one night.
const ALL: usize = 128;
/// Letters of an id, and ids that one commit had before.
const ID: usize = 12;
const BEFORE: usize = 4;

impl Repositories {
    /// Everything here is from files that anybody can write, and goes to other
    /// screens: no longer than a row can show, and nothing but letters.
    pub(super) fn clean(&mut self) {
        let is_id =
            |id: &String| (4..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_hexdigit());
        self.all.truncate(ALL);
        self.places.retain(|(_, index)| *index < ALL);
        self.unread.truncate(ALL);
        for one in &mut self.unread {
            one.folder = words::passage(&one.folder);
        }
        for one in &mut self.all {
            one.folder = words::passage(&one.folder);
            one.main = words::name(&one.main);
            let old = one.commits.len().saturating_sub(COMMITS);
            one.commits.drain(..old);
            one.commits.retain(|commit| is_id(&commit.id));
            for commit in &mut one.commits {
                commit.id.truncate(ID);
                commit.subject = words::quote(&commit.subject);
                commit.branch = words::name(&commit.branch);
                commit.was.retain(is_id);
                commit.was.truncate(BEFORE);
                commit.was.iter_mut().for_each(|id| id.truncate(ID));
                commit.by = None;
            }
            for names in [&mut one.tags, &mut one.changed] {
                names.truncate(NAMES);
                names.iter_mut().for_each(|name| *name = words::name(name));
            }
        }
    }
}

/// Folders in which a terminal and its programs were.
fn own(history: &History) -> impl Iterator<Item = &str> {
    let programs = history
        .programs
        .iter()
        .filter_map(|one| one.program.as_deref());
    let programs = programs.chain(history.standing.foreground.as_deref());
    let told = history.told.iter().flat_map(|told| &told.folders);
    std::iter::once(history.known.record.cwd.as_str())
        .chain(told.map(String::as_str))
        .chain(programs.map(|program| program.cwd.as_str()))
}

/// The same, and those of its commands.
pub(super) fn folders(read: &Read) -> Vec<String> {
    let history = &read.history;
    let home = history.known.record.cwd.as_str();
    let commands = read.marks.iter().filter_map(|mark| match &mark.what {
        What::Command(command) => command.dir.as_deref(),
        _ => None,
    });
    let mut all: Vec<String> = Vec::new();
    for folder in own(history).chain(commands) {
        // A command changes to a folder below the one it began in.
        let folder = match folder.starts_with(['/', '~']) || folder.is_empty() {
            true => folder.to_owned(),
            false => format!("{}/{folder}", home.trim_end_matches('/')),
        };
        // `$HOME/x` is a name that only the shell knew.
        let is_path = folder.starts_with(['/', '~']) && !folder.contains('$');
        if is_path && !all.contains(&folder) && all.len() < FOLDERS {
            all.push(folder);
        }
    }
    all
}

/// Gives every commit to the terminal that made it, and lets the terminals of these
/// repositories tell no others.
pub(super) fn credit(all: &mut [Read], found: &mut Repositories) {
    let places: Vec<(Vec<usize>, bool)> = all
        .iter()
        .map(|read| {
            let folders = folders(read);
            let mut own: Vec<usize> = Vec::new();
            for (folder, index) in &found.places {
                if folders.contains(folder) && !own.contains(index) {
                    own.push(*index);
                }
            }
            let unread = found.unread.iter().map(|one| &one.folder);
            let mut unread = unread.chain(&found.excluded);
            (own, unread.any(|folder| folders.contains(folder)))
        })
        .collect();
    // A folder that only a command names may never have been there.
    let is_own = |folder: &str| {
        let mut all = all.iter();
        all.any(|read| own(&read.history).any(|own| own == folder))
    };
    found.unread.retain(|one| is_own(&one.folder));
    found.excluded.retain(|folder| is_own(folder));
    let mut made: Vec<Vec<Mark>> = vec![Vec::new(); all.len()];
    for (index, repository) in found.all.iter_mut().enumerate() {
        let there = |at: &usize| places[*at].0.contains(&index);
        let there: Vec<usize> = (0..all.len()).filter(there).collect();
        repository.terminals = there.iter().map(|at| all[*at].history.uid()).collect();
        for commit in &mut repository.commits {
            let Some(maker) = maker(all, &there, commit) else {
                continue;
            };
            commit.by = Some(all[maker].history.uid());
            made[maker].extend(mark(&all[maker], commit));
        }
    }
    let known: HashSet<&str> = found
        .all
        .iter()
        .flat_map(|one| &one.commits)
        .flat_map(|one| std::iter::once(&one.id).chain(&one.was))
        .map(|id| short(id))
        .collect();
    for ((read, made), (own, unread)) in all.iter_mut().zip(made).zip(places) {
        if own.is_empty() {
            continue;
        }
        // What was made in a folder that Git could not be asked about is known from
        // the screen alone.
        read.history.counted = !unread;
        read.marks.retain(|mark| match &mark.what {
            What::Commit { id, .. } => unread && !id.is_empty() && !known.contains(short(id)),
            _ => true,
        });
        read.marks.extend(made);
        read.marks
            .sort_by_key(|mark| (mark.place.at, mark.place.uid, mark.place.seq));
    }
}

/// The first digits of an id, which any way of writing it has.
fn short(id: &str) -> &str {
    id.get(..7).unwrap_or(id)
}

/// The terminal among `there` whose work a commit is, when one is the most likely.
fn maker(all: &[Read], there: &[usize], commit: &Commit) -> Option<usize> {
    let sure = there.iter().map(|at| (proof(&all[*at], commit), *at));
    let best = sure
        .filter(|(proof, _)| *proof > 0)
        // A helper made what its supervisor tells of as well.
        .map(|(proof, at)| ((proof, depth(all, at)), at));
    let best: Vec<_> = best.collect();
    let most = best.iter().map(|(sure, _)| *sure).max()?;
    let mut makers = best.into_iter().filter(|(sure, _)| *sure == most);
    let (_, maker) = makers.next()?;
    makers.next().is_none().then_some(maker)
}

/// How sure it is that a commit was made here: 3 when Git's own words stand there, 2
/// when a command ran that commits, 1 when an agent was at work that speaks of
/// commits, 0 when it was not. Somebody else can commit beside an agent at work.
fn proof(read: &Read, commit: &Commit) -> u8 {
    let (from, to) = (commit.at, commit.at.plus(SECOND));
    let named = |mark: &&Mark| {
        matches!(&mark.what, What::Commit { id, .. }
            if short(id) == short(&commit.id) || commit.was.iter().any(|was| short(was) == short(id)))
    };
    if read.marks.iter().any(|mark| named(&mark)) {
        return 3;
    }
    // A record knows when a command ended, and has all of them.
    let told = read.history.told.is_some();
    let begun = |mark: &&Mark| mark.shown.unwrap_or(mark.place).at <= to;
    let ran = read
        .marks
        .iter()
        .filter(begun)
        .filter_map(|mark| match &mark.what {
            What::Command(command) => {
                let end = if told {
                    mark.until
                } else {
                    mark.place.at.plus(COMMAND_MS)
                };
                (end.plus(SECOND) >= from).then_some(command)
            }
            _ => None,
        });
    let commands: Vec<_> = ran.collect();
    if commands.iter().any(|command| !command.commits.is_empty()) {
        2
    } else if told {
        // A program that gets the command as its argument.
        let passes = |one: &&Arc<Command>| !one.known && one.line.contains("git commit");
        u8::from(commands.iter().any(passes))
    } else {
        u8::from(read.agent && read.speaks_of_commits && read.works(from, to))
    }
}

fn mark(read: &Read, commit: &Commit) -> Option<Mark> {
    // The line in which Git or the agent's program named it, if there was one.
    let shown = read.marks.iter().find(
        |mark| matches!(&mark.what, What::Commit { id, .. } if short(id) == short(&commit.id)),
    );
    let place = read
        .history
        .place_at(commit.at.plus(SECOND))
        .unwrap_or_else(|| read.history.first());
    Some(Mark {
        place,
        until: shown.map_or(place.at, |mark| mark.until),
        quote: shown.map(|mark| mark.quote.clone()).unwrap_or_default(),
        shown: shown.map(|mark| mark.shown.unwrap_or(mark.place)),
        by: By::Git,
        what: What::Commit {
            id: commit.id.clone(),
            subject: commit.subject.clone(),
            amends: false,
        },
    })
}
