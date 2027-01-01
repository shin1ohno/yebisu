//! What Git and the agents' own records say, worded as in the file of the same
//! name below `yebisu_recall::report::plain`.
use super::{MINUTE_MS, Zone, clean, clean_to, length, many, with};
use std::collections::BTreeMap;
use yebisu_recall::{
    model::{Moment, TerminalUid},
    report::{Answered, Beside, Commit, FullReport, Joined, Repository, Row, Unread, Why},
};

/// A commit and the end of the task that made it are not further apart.
const AROUND_MS: u64 = MINUTE_MS;
/// A folder, a branch or a tag is no longer than that in a line.
const NAME: usize = 120;

/// The last part of a path.
fn base_name(path: &str) -> &str {
    let parts = path.trim_end_matches(['/', '\\']);
    parts.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// On which branch a commit is, and how far it came.
fn place(commit: &Commit, repository: &Repository) -> String {
    let main = repository.main.as_str();
    let mut place = match commit.branch.as_str() {
        "" => "on a branch that is gone".to_owned(),
        branch => format!("on {branch}"),
    };
    if !main.is_empty() && commit.branch != main {
        let sign = if commit.merged {
            ", merged into "
        } else {
            ", not in "
        };
        place.push_str(sign);
        place.push_str(main);
    }
    if repository.remote {
        place.push_str(if commit.pushed {
            ", pushed"
        } else {
            ", not pushed"
        });
    }
    place
}

/// A commit, with the ids it had before.
pub(in super::super) fn commit(one: &Commit) -> String {
    let was = match one.was.as_slice() {
        [] => String::new(),
        was => format!(" ({} before it was amended)", was.join(", ")),
    };
    format!("{}{was} {}", one.id, one.subject)
}

/// Commits of one task that are in one place.
#[derive(Debug, PartialEq, Eq)]
pub(in super::super) struct Made<'a> {
    repository: &'a Repository,
    pub(in super::super) place: String,
    pub(in super::super) commits: Vec<&'a Commit>,
}

/// Who made what, found by the terminal: a night can have thousands of commits.
#[derive(Debug, Default)]
pub(in super::super) struct Makers<'a> {
    commits: BTreeMap<TerminalUid, Vec<(&'a Repository, &'a Commit)>>,
    /// When each terminal's tasks began.
    begins: BTreeMap<TerminalUid, Vec<Moment>>,
    answered: BTreeMap<TerminalUid, Vec<&'a Answered>>,
}

impl<'a> Makers<'a> {
    pub(in super::super) fn of(full: &'a FullReport) -> Self {
        let mut all = Self::default();
        for repository in &full.beside.repositories {
            for commit in &repository.commits {
                let Some(by) = commit.by else { continue };
                all.commits
                    .entry(by)
                    .or_default()
                    .push((repository, commit));
            }
        }
        for row in &full.rows {
            all.begins.entry(row.uid).or_default().push(row.from);
        }
        for one in &full.beside.answered {
            all.answered.entry(one.uid).or_default().push(one);
        }
        all
    }

    /// The commits of a task by Git, those in one place together; none when Git
    /// does not know.
    pub(in super::super) fn made(&self, row: &Row) -> Vec<Made<'a>> {
        let begins = self.begins.get(&row.uid).map_or(&[][..], Vec::as_slice);
        let later = |at: Moment| begins.iter().any(|from| *from > row.from && *from <= at);
        let mut all: Vec<Made<'a>> = Vec::new();
        for (repository, commit) in self.commits.get(&row.uid).into_iter().flatten() {
            let inside = commit.at.plus(AROUND_MS) >= row.from
                && commit.at <= row.until.plus(AROUND_MS)
                && !later(commit.at);
            if !inside {
                continue;
            }
            let place = place(commit, repository);
            match all.last_mut() {
                Some(made) if made.place == place && std::ptr::eq(made.repository, *repository) => {
                    made.commits.push(commit);
                }
                _ => all.push(Made {
                    repository,
                    place,
                    commits: vec![commit],
                }),
            }
        }
        all
    }

    /// Waits of a task that somebody ended.
    pub(in super::super) fn answered(&self, row: &Row) -> Vec<&'a Answered> {
        let own = self.answered.get(&row.uid).into_iter().flatten();
        own.filter(|one| one.from >= row.from && one.from <= row.until)
            .copied()
            .collect()
    }
}

/// A wait that is over.
pub(in super::super) fn answered(one: &Answered, zone: Zone) -> String {
    let what = match one.kind.as_deref() {
        Some("permission") => "permission",
        Some("question") => "an answer",
        Some("auth") => "a sign-in",
        _ => "a person",
    };
    let waited = format!(
        "waited {} for {what}, {} to {}, and got it",
        length(one.to.since(one.from)),
        zone.clock(one.from),
        zone.clock(one.to)
    );
    with(&waited, &one.said)
}

/// Whether there is anything to say about a repository.
pub(in super::super) fn has_news(one: &Repository) -> bool {
    one.count > 0 || one.gone > 0 || one.changes > 0 || one.new > 0 || !one.tags.is_empty()
}

/// A repository and who worked there, as the plain report names it.
pub(in super::super) fn folder(one: &Repository, names: &[String]) -> String {
    let folder = clean_to(base_name(&one.folder), NAME);
    match names {
        [] => folder,
        names => format!("{folder} ({})", names.join(", ")),
    }
}

/// Everything about one repository in a line.
pub(in super::super) fn state(one: &Repository) -> String {
    let count = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    let mut parts: Vec<String> = Vec::new();
    let older = one.count.saturating_sub(count(one.commits.len()));
    if older > 0 {
        let older = many(older, "older commit");
        parts.push(format!("{older} that are not listed"));
    }
    let mut groups: Vec<(String, u32)> = Vec::new();
    for commit in &one.commits {
        let place = place(commit, one);
        match groups.iter_mut().find(|(known, _)| *known == place) {
            Some((_, count)) => *count += 1,
            None => groups.push((place, 1)),
        }
    }
    let groups = groups.iter();
    parts.extend(groups.map(|(place, count)| format!("{} {place}", many(*count, "commit"))));
    // The names beside the folder are who worked there, not who made these.
    let unclaimed = one.commits.iter().filter(|commit| commit.by.is_none());
    match unclaimed.count() {
        0 => {}
        all if all == one.commits.len() => {
            parts.push("made by nobody that was recorded".into());
        }
        some => parts.push(format!("{some} of them by nobody that was recorded")),
    }
    if one.count == 0 {
        parts.push("no commit".into());
    }
    if one.gone > 0 {
        let gone = many(one.gone, "other commit");
        parts.push(format!("{gone} that no branch has any more"));
    }
    if !one.tags.is_empty() {
        parts.push(format!("tagged {}", one.tags.join(", ")));
    }
    if one.changes > 0 {
        let more = count(one.changed.len()) < one.changes;
        let more = if more { " and more" } else { "" };
        parts.push(format!(
            "{} changed and not committed: {}{more}",
            many(one.changes, "file"),
            one.changed.join(", ")
        ));
    }
    if one.new > 0 {
        parts.push(format!("{} not in Git", many(one.new, "new file")));
    }
    parts.join("; ")
}

/// Repositories and sessions of which there is nothing more to say: some names, and
/// how many more there are.
fn listed(names: impl ExactSizeIterator<Item = String>) -> String {
    const OTHERS: usize = 16;
    let more = names.len().saturating_sub(OTHERS);
    let names: Vec<String> = names.take(OTHERS).collect();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{more}", names.join(", "))
}

pub(in super::super) fn quiet(all: &[&Repository]) -> String {
    let names = all.iter().map(|one| clean_to(base_name(&one.folder), NAME));
    format!("no commit and nothing changed: {}", listed(names))
}

pub(in super::super) fn unread(one: &Unread) -> String {
    let why = match one.why {
        Why::Gone => "the folder is gone",
        Why::NoGit => "Git is not installed",
        Why::Unreadable => "Git could not read it",
    };
    // Its name went with a forgotten terminal.
    let folder = match one.folder.as_str() {
        "" => "a folder",
        folder => folder,
    };
    format!("not asked about {folder}: {why}")
}

pub(in super::super) fn excluded(count: u32) -> String {
    format!(
        "not asked about {} that you excluded",
        many(count, "folder")
    )
}

/// Git's part in a line, for who does not open it: what was made, what is only
/// here, and of what nothing is known.
pub(in super::super) fn git(beside: &Beside) -> Option<String> {
    let count = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    let all = &beside.repositories;
    let sum = |of: fn(&Repository) -> u32| all.iter().map(of).fold(0_u32, u32::saturating_add);
    let lacks = count(beside.unread.len()).saturating_add(beside.excluded);
    if all.is_empty() && lacks == 0 {
        return None;
    }
    let made = count(all.iter().filter(|one| one.count > 0).count());
    let repositories = match made {
        1 => "1 repository".to_owned(),
        made => format!("{made} repositories"),
    };
    let mut parts = vec![match sum(|one| one.count) {
        0 => "no commit".to_owned(),
        commits => format!("{} in {repositories}", many(commits, "commit")),
    }];
    let remote = all.iter().filter(|one| one.remote);
    let here = remote.flat_map(|one| &one.commits);
    let here = here.filter(|one| !one.pushed).count();
    if here > 0 {
        parts.push(format!("{here} not pushed"));
    }
    let changes = sum(|one| one.changes);
    if changes > 0 {
        let files = many(changes, "file");
        parts.push(format!("{files} changed and not committed"));
    }
    if lacks > 0 {
        parts.push(format!("not asked about {}", many(lacks, "folder")));
    }
    Some(parts.join(" · "))
}

/// A record that belongs to a terminal called `name`.
fn matched(one: &Joined, name: &str) -> String {
    let id = if one.by_id { "by its id and " } else { "by " };
    format!("{name} ({id}{} of {} sentences)", one.shown, one.of)
}

/// Whose records were read beside the recording, and which belong to nobody.
pub(in super::super) fn records(
    all: &[Joined],
    name: &dyn Fn(TerminalUid) -> String,
    zone: Zone,
) -> Vec<String> {
    let own = all.iter().filter_map(|one| Some((one, one.uid?)));
    let own: Vec<String> = own.map(|(one, uid)| matched(one, &name(uid))).collect();
    let others: Vec<&Joined> = all.iter().filter(|one| one.uid.is_none()).collect();
    let mut lines = Vec::new();
    if !own.is_empty() {
        lines.push(format!("read as well, and matched: {}", own.join(", ")));
    }
    if !others.is_empty() {
        let others = others.iter().map(|one| {
            let (from, to) = (zone.clock(one.from), zone.clock(one.to));
            let folder = clean_to(base_name(&one.folder), NAME);
            format!("{folder} {from} to {to}")
        });
        let others = listed(others);
        lines.push(format!(
            "sessions that no recorded terminal showed: {others}"
        ));
    }
    lines
}

/// The records in a line, for who does not open them.
pub(in super::super) fn read(all: &[Joined]) -> Option<String> {
    let own = all.iter().filter(|one| one.uid.is_some()).count();
    let others = all.len() - own;
    let others = match others {
        0 => String::new(),
        others => format!(" · {others} that no recorded terminal showed"),
    };
    let own = u32::try_from(own).unwrap_or(u32::MAX);
    (!all.is_empty()).then(|| format!("{} read as well{others}", many(own, "record")))
}

/// What of a stretch without supervision was not recorded.
pub(in super::super) fn unseen(full: &FullReport, row: &Row, from: Moment, to: Moment) -> String {
    let gaps = full
        .missing
        .iter()
        .filter(|gap| !gap.is_late_start() && (gap.uids.is_empty() || gap.uids.contains(&row.uid)));
    let mut inside: Vec<(Moment, Moment)> = gaps
        .map(|gap| (gap.from.max(from), gap.to.min(to)))
        .filter(|(from, to)| to.since(*from) >= MINUTE_MS / 2)
        .collect();
    inside.sort_unstable();
    inside.dedup_by(|next, last| next.0 <= last.1);
    match inside.iter().map(|(from, to)| to.since(*from)).sum() {
        0 => String::new(),
        all => format!(", {} of it not recorded", length(all)),
    }
}

/// How much the lists beside the tasks leave out.
pub(in super::super) fn omitted(beside: &Beside) -> Option<String> {
    let count = beside.omitted_beside;
    (count > 0).then(|| {
        clean(&format!(
            "{} of these lists not shown: the report would be too long.",
            many(count, "more line")
        ))
    })
}

#[cfg(test)]
#[path = "beside_tests.rs"]
mod tests;
