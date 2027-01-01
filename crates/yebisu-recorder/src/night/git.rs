//! What Git says about the folders of a night: the commits that were made, what
//! became of them, and what is not committed.
//!
//! A repository is untrusted input, and its settings can name programs. So Git is
//! asked with fixed arguments, without any setting that starts one, without a
//! network, for a short time and for so many bytes. Nothing is written: no index,
//! no lock, no hook.

mod ask;
mod reflog;

use crate::config::Exclude;
use ask::{Git, text};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::{Moment, Record},
    report::{Commit, Repositories, Repository, Unread, Why},
};

/// Folders that are asked about. A night has as many as it has terminals.
const MAX_FOLDERS: usize = 256;
/// Repositories that are read at once.
const THREADS: usize = 4;
/// All of this takes no longer; what is left then is said to be unread.
const MOST: Duration = Duration::from_secs(8);
/// Commits of one repository that are named. All are counted.
const MAX_COMMITS: usize = 200;
/// Changed files, and tags, that are named.
const MAX_NAMES: usize = 8;
const DAY: u64 = 86_400;

/// What is asked, and for whom.
pub(super) struct Wanted<'a> {
    pub exclude: &'a Exclude,
    pub mask: &'a (dyn Fn(&str) -> String + Sync),
    pub times: (Moment, Moment),
    /// Nobody waits for the answer any more.
    pub gone: &'a AtomicBool,
}

/// What a folder turned out to be.
enum Found {
    /// In no repository.
    Plain,
    Unread(Why),
    Excluded,
    In(Tree),
}

/// A working tree, and the repository it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Tree {
    top: PathBuf,
    common: PathBuf,
}

pub(super) fn repositories(folders: &[String], wanted: &Wanted<'_>) -> Repositories {
    let until = Instant::now() + MOST;
    let program = ask::program();
    let gone = wanted.gone;
    let git = program.as_deref().map(|program| Git {
        program,
        until,
        gone,
    });
    let folders = &folders[..folders.len().min(MAX_FOLDERS)];
    let found = each(folders, wanted.gone, |folder| {
        look(Path::new(folder), git.as_ref(), wanted)
    });
    // Terminals of one project ask about the same.
    let mut trees: Vec<&Tree> = Vec::new();
    for (_, one) in &found {
        if let Found::In(tree) = one
            && !trees.contains(&tree)
        {
            trees.push(tree);
        }
    }
    let read = each(&trees, wanted.gone, |tree| {
        read(git.as_ref()?, &tree.top, wanted)
    });
    let mut all = Repositories::default();
    // Two working trees can be of one repository.
    let mut known: HashMap<&Path, usize> = HashMap::new();
    let mut places: HashMap<&Tree, usize> = HashMap::new();
    for (at, repository) in read {
        let (Some(repository), tree) = (repository, trees[at]) else {
            continue;
        };
        let index = *known.entry(&tree.common).or_insert(all.all.len());
        match all.all.get_mut(index) {
            Some(one) => join(one, repository),
            None => all.all.push(repository),
        }
        places.insert(tree, index);
    }
    for (at, one) in &found {
        let why = match one {
            Found::Plain => continue,
            Found::Excluded => {
                all.excluded.push(folders[*at].clone());
                continue;
            }
            Found::Unread(why) => *why,
            Found::In(tree) => match places.get(tree) {
                Some(index) => {
                    all.places.push((folders[*at].clone(), *index));
                    continue;
                }
                None => Why::Unreadable,
            },
        };
        let folder = (wanted.mask)(&folders[*at]);
        all.unread.push(Unread { folder, why });
    }
    all
}

/// Does something with each of them, several at once, and returns the answers in
/// their order.
pub(super) fn each<T: Sync, A: Send>(
    all: &[T],
    gone: &AtomicBool,
    work: impl Fn(&T) -> A + Sync,
) -> Vec<(usize, A)> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(all.len()));
    let run = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(one) = all.get(at).filter(|_| !gone.load(Ordering::Relaxed)) else {
                return;
            };
            let answer = work(one);
            let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
            done.push((at, answer));
        }
    };
    thread::scope(|scope| {
        for _ in 1..THREADS.min(all.len()) {
            scope.spawn(run);
        }
        run();
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(at, _)| *at);
    done
}

/// Takes from another working tree of a repository what is its own.
fn join(one: &mut Repository, other: Repository) {
    if one.folder == other.folder {
        return;
    }
    for commit in other.commits {
        if !one.commits.iter().any(|known| known.id == commit.id) {
            one.commits.push(commit);
            one.count = one.count.saturating_add(1);
        }
    }
    one.commits.sort_by_key(|commit| commit.at);
    for name in other.changed {
        if one.changed.len() < MAX_NAMES && !one.changed.contains(&name) {
            one.changed.push(name);
        }
    }
    one.changes = one.changes.saturating_add(other.changes);
    one.new = one.new.saturating_add(other.new);
}

/// Whether no folder above this one, nor itself, is a repository.
fn is_plain(folder: &Path) -> bool {
    !folder
        .ancestors()
        .any(|folder| folder.join(".git").symlink_metadata().is_ok())
}

/// Whether the owner does not want to hear of this folder.
fn is_out(path: &Path, exclude: &Exclude) -> bool {
    let record = Record {
        cwd: path.to_string_lossy().into_owned(),
        ..Record::default()
    };
    exclude.applies(&record, "")
}

fn look(folder: &Path, git: Option<&Git<'_>>, wanted: &Wanted<'_>) -> Found {
    let is_out = |path: &Path| is_out(path, wanted.exclude);
    if is_out(folder) {
        return Found::Excluded;
    }
    if !folder.is_absolute() {
        return Found::Plain;
    }
    // A link can lead into a folder that is excluded.
    let Ok(real) = folder.canonicalize() else {
        return Found::Unread(Why::Gone);
    };
    if is_out(&real) {
        return Found::Excluded;
    }
    if is_plain(&real) {
        return Found::Plain;
    }
    let Some(git) = git else {
        return Found::Unread(Why::NoGit);
    };
    match tree(git, &real) {
        Some(tree) if is_out(&tree.top) || is_out(&tree.common) => Found::Excluded,
        // A repository can claim a working tree anywhere on the disk.
        Some(tree) if real.starts_with(&tree.top) => Found::In(tree),
        _ => Found::Unread(Why::Unreadable),
    }
}

/// The working tree that a folder is in, and the repository it belongs to.
fn tree(git: &Git<'_>, folder: &Path) -> Option<Tree> {
    let args = [
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-common-dir",
    ];
    let told = text(git.ask(folder, &[], &args)?);
    let mut lines = told.lines().map(PathBuf::from);
    let (top, common) = (lines.next()?, lines.next()?);
    let is_whole = lines.next().is_none() && top.is_absolute() && common.is_absolute();
    is_whole.then_some(Tree { top, common })
}

fn read(git: &Git<'_>, top: &Path, wanted: &Wanted<'_>) -> Option<Repository> {
    let (from, to) = (wanted.times.0.0 / 1000, wanted.times.1.0 / 1000);
    let mask = |words: &str| (wanted.mask)(words);
    let refs = refs(git, top)?;
    let settings = settings(git, top)?;
    let mut made = reflog::made(git, top, from, to)?;
    // A commit has the date at which it was made, but a clock can be wrong.
    let age = format!("--max-age={}", from.saturating_sub(DAY));
    let ids = |of: &[String]| -> Option<HashSet<String>> {
        if made.is_empty() || of.is_empty() {
            return Some(HashSet::new());
        }
        let mut args = vec!["rev-list", &age];
        args.extend(of.iter().map(String::as_str));
        let told = text(git.ask(top, &[], &args)?);
        Some(told.lines().map(str::to_owned).collect())
    };
    let standing = ids(&["--all".to_owned()])?;
    let in_main = ids(&refs.of_main())?;
    let pushed = match refs.remotes.is_empty() {
        true => HashSet::new(),
        false => ids(&["--remotes".to_owned()])?,
    };
    let gone = reflog::settle(&mut made, &standing);
    let status = status(git, top, &settings);
    let files = status.iter().flat_map(|(files, _)| files);
    let changed = files.filter(|name| !is_out(&top.join(name), wanted.exclude));
    let count = u32::try_from(made.len()).unwrap_or(u32::MAX);
    let cut = made.len().saturating_sub(MAX_COMMITS);
    let commits = made.into_iter().skip(cut).map(|one| Commit {
        at: Moment(one.at.saturating_mul(1000)),
        subject: mask(&one.subject),
        branch: mask(&one.branch),
        merged: in_main.contains(&one.id),
        pushed: pushed.contains(&one.id),
        was: one.was,
        id: one.short,
        by: None,
    });
    let tags = refs.tags.iter().filter(|(_, at)| (from..=to).contains(at));
    Some(Repository {
        folder: mask(&top.to_string_lossy()),
        main: refs.main().map(mask).unwrap_or_default(),
        remote: !refs.remotes.is_empty() || settings.has_remote,
        commits: commits.collect(),
        count,
        gone,
        tags: tags.take(MAX_NAMES).map(|(name, _)| mask(name)).collect(),
        changes: u32::try_from(changed.clone().count()).unwrap_or(u32::MAX),
        changed: changed.take(MAX_NAMES).map(|name| mask(name)).collect(),
        new: status.as_ref().map_or(0, |(_, new)| *new),
        terminals: Vec::new(),
    })
}

/// The names of a repository that matter.
#[derive(Default)]
struct Refs {
    /// What the other side calls its main branch.
    head: Option<String>,
    local: Vec<String>,
    /// The other repositories whose branches were seen.
    remotes: Vec<String>,
    /// Their branches: whose, and which.
    others: Vec<(String, String)>,
    tags: Vec<(String, u64)>,
}

fn refs(git: &Git<'_>, top: &Path) -> Option<Refs> {
    let args = [
        "for-each-ref",
        "--count=5000",
        "--sort=-creatordate",
        "--format=%(refname)%00%(symref)%00%(creatordate:unix)",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
    ];
    let told = text(git.ask(top, &[], &args)?);
    let mut refs = Refs::default();
    for line in told.lines() {
        let mut parts = line.split('\0');
        let name = parts.next().unwrap_or_default();
        let to = parts.next().unwrap_or_default();
        let at = parts.next().and_then(|at| at.parse().ok()).unwrap_or(0);
        if let Some(name) = name.strip_prefix("refs/heads/") {
            refs.local.push(name.to_owned());
        } else if let Some(name) = name.strip_prefix("refs/tags/") {
            refs.tags.push((name.to_owned(), at));
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            let Some((remote, branch)) = name.split_once('/') else {
                continue;
            };
            if !refs.remotes.iter().any(|known| known == remote) {
                refs.remotes.push(remote.to_owned());
            }
            refs.others.push((remote.to_owned(), branch.to_owned()));
            let to = to.strip_prefix("refs/remotes/");
            let to = to.and_then(|to| to.strip_prefix(remote)?.strip_prefix('/'));
            if branch == "HEAD" && (refs.head.is_none() || remote == "origin") {
                refs.head = to.map(str::to_owned).or(refs.head.take());
            }
        }
    }
    Some(refs)
}

impl Refs {
    /// The branch that others build on.
    fn main(&self) -> Option<&str> {
        let usual = ["main", "master", "trunk"];
        let local = |name: &&str| self.local.iter().any(|local| local == name);
        let only = self.local.first().filter(|_| self.local.len() == 1);
        self.head
            .as_deref()
            .or_else(|| usual.into_iter().find(local))
            .or(only.map(String::as_str))
    }

    /// The same by whole names: here, and as others had it last. None of them can
    /// be taken for an option.
    fn of_main(&self) -> Vec<String> {
        let Some(main) = self.main() else {
            return Vec::new();
        };
        let local = self.local.iter().filter(|local| *local == main);
        let local = local.map(|local| format!("refs/heads/{local}"));
        let others = self.others.iter().filter(|(_, branch)| branch == main);
        let others = others.map(|(remote, branch)| format!("refs/remotes/{remote}/{branch}"));
        local.chain(others).collect()
    }
}

/// What the settings of a repository say that matters here.
#[derive(Default)]
struct Settings {
    /// Settings that take its filters away: a filter is a program.
    without_filters: Vec<String>,
    has_remote: bool,
}

fn settings(git: &Git<'_>, top: &Path) -> Option<Settings> {
    let args = [
        "config",
        "-z",
        "--name-only",
        "--get-regexp",
        r"^(filter\..*|remote\..*\.url)$",
    ];
    let mut settings = Settings::default();
    // It fails when there is none.
    let told = git.ask_any(top, &[], &args)?;
    for name in text(told).split('\0').filter(|name| !name.is_empty()) {
        if name.starts_with("remote.") {
            settings.has_remote = true;
        } else if name.ends_with(".required") {
            settings.without_filters.push(format!("{name}=false"));
        } else {
            settings.without_filters.push(format!("{name}="));
        }
    }
    Some(settings)
}

/// The files that are changed and not committed, and how many are new.
fn status(git: &Git<'_>, top: &Path, settings: &Settings) -> Option<(Vec<String>, u32)> {
    let args = [
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=normal",
        "--ignore-submodules=all",
        "--no-renames",
    ];
    let told = text(git.ask(top, &settings.without_filters, &args)?);
    let mut changed = Vec::new();
    let mut new = 0_u32;
    for row in told.split('\0') {
        match row.split_at_checked(3) {
            Some(("?? ", _)) => new = new.saturating_add(1),
            Some((_, name)) => changed.push(name.to_owned()),
            None => {}
        }
    }
    Some((changed, new))
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
