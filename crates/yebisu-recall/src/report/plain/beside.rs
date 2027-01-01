//! What Git and the agents' own records say, in words.

use super::{MINUTE_MS, Page, length, many};
use crate::{
    model::Moment,
    report::{Commit, Joined, Repository, Row, Span, State, Why, words},
};
use std::fmt::{self, Write};

/// Commits of a task that are named; of more only the first and the last ones.
const NAMED: usize = 6;
/// Repositories without news, and sessions without a terminal, that are named.
const OTHERS: usize = 16;
/// A commit and the end of the task that made it are not further apart.
const AROUND_MS: u64 = 60_000;
/// A shorter rest of a supervisor is not worth a word.
const REST_MS: u64 = 10 * 60_000;

impl Page<'_> {
    /// Whether Git tells the commits of a row's terminal.
    pub(super) fn is_counted(&self, row: &Row) -> bool {
        let mut all = self.beside.repositories.iter();
        all.any(|one| one.terminals.contains(&row.uid))
    }

    /// The commits of a task, by Git: where they are, and what they say. False when
    /// Git does not know.
    pub(super) fn committed(&self, row: &Row, out: &mut String) -> Result<bool, fmt::Error> {
        let later = |at: Moment| {
            let mut rows = self.report.rows.iter();
            rows.any(|other| other.uid == row.uid && other.from > row.from && other.from <= at)
        };
        let mut any = false;
        for repository in &self.beside.repositories {
            let own = repository.commits.iter().filter(|one| {
                one.by == Some(row.uid)
                    && one.at.plus(AROUND_MS) >= row.from
                    && one.at <= row.until.plus(AROUND_MS)
                    && !later(one.at)
            });
            let own: Vec<&Commit> = own.collect();
            let mut rest = own.as_slice();
            // Those in one place are told together.
            while let Some(first) = rest.first() {
                let place = place(first, repository);
                let same = rest
                    .iter()
                    .take_while(|one| self::place(one, repository) == place);
                let (group, others) = rest.split_at(same.count());
                rest = others;
                any = true;
                let named = match own.len() < row.commits as usize {
                    true => "the last ones: ",
                    false => "",
                };
                writeln!(out, "    committed {place}: {named}{}", list(group))?;
            }
        }
        Ok(any)
    }

    /// Waits of a task that somebody ended.
    pub(super) fn answered(&self, row: &Row, out: &mut String) -> fmt::Result {
        let own = self
            .beside
            .answered
            .iter()
            .filter(|one| one.uid == row.uid && one.from >= row.from && one.from <= row.until);
        for one in own {
            let what = match one.kind.as_deref() {
                Some("permission") => "permission",
                Some("question") => "an answer",
                Some("auth") => "a sign-in",
                _ => "a person",
            };
            write!(
                out,
                "    waited {} for {what}, {} to {}, and got it",
                length(one.to.since(one.from)),
                self.clock(one.from),
                self.clock(one.to)
            )?;
            match one.said.is_empty() {
                true => writeln!(out)?,
                false => writeln!(out, ": {}", one.said)?,
            }
        }
        Ok(())
    }

    /// Every repository in which something was made, or is left to commit.
    pub(super) fn repositories(&self, out: &mut String) -> fmt::Result {
        let told = |one: &Repository| {
            one.count > 0 || one.gone > 0 || one.changes > 0 || one.new > 0 || !one.tags.is_empty()
        };
        let (all, quiet): (Vec<&Repository>, Vec<&Repository>) =
            self.beside.repositories.iter().partition(|one| told(one));
        let excluded = self.beside.excluded;
        if self.beside.repositories.is_empty() && self.beside.unread.is_empty() && excluded == 0 {
            return Ok(());
        }
        writeln!(out, "\nGIT, as it is now")?;
        for one in all {
            let mut names: Vec<String> = Vec::new();
            for uid in &one.terminals {
                let name = self.name(*uid);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            write!(out, "* {}", words::base_name(&one.folder))?;
            if !names.is_empty() {
                write!(out, " ({})", names.join(", "))?;
            }
            writeln!(out, ": {}", state(one))?;
        }
        if !quiet.is_empty() {
            let more = quiet.len().saturating_sub(OTHERS);
            let names = quiet.iter().take(OTHERS);
            let names: Vec<&str> = names.map(|one| words::base_name(&one.folder)).collect();
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            writeln!(
                out,
                "* no commit and nothing changed: {}{more}",
                names.join(", ")
            )?;
        }
        for one in &self.beside.unread {
            let why = match one.why {
                Why::Gone => "the folder is gone",
                Why::NoGit => "Git is not installed",
                Why::Unreadable => "Git could not read it",
            };
            writeln!(out, "* not asked about {}: {why}", one.folder)?;
        }
        if excluded > 0 {
            let folders = many(excluded, "folder");
            writeln!(out, "* not asked about {folders} that you excluded")?;
        }
        Ok(())
    }

    /// Whose records were read beside the recording.
    pub(super) fn records(&self, out: &mut String) -> fmt::Result {
        let records = &self.beside.records;
        if records.is_empty() {
            return Ok(());
        }
        let (own, others): (Vec<&Joined>, Vec<&Joined>) =
            records.iter().partition(|one| one.uid.is_some());
        writeln!(out, "\nRECORDS OF AGENTS")?;
        if !own.is_empty() {
            let own = own.iter().map(|one| {
                let name = one.uid.map_or_else(String::new, |uid| self.name(uid));
                let id = if one.by_id { "by its id and " } else { "by " };
                format!("{name} ({id}{} of {} sentences)", one.shown, one.of)
            });
            let own: Vec<String> = own.collect();
            writeln!(out, "* read as well, and matched: {}", own.join(", "))?;
        }
        if !others.is_empty() {
            let more = others.len().saturating_sub(OTHERS);
            let others = others.iter().take(OTHERS).map(|one| {
                let (from, to) = (self.clock(one.from), self.clock(one.to));
                format!("{} {from} to {to}", words::base_name(&one.folder))
            });
            let others: Vec<String> = others.collect();
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            writeln!(
                out,
                "* sessions that no recorded terminal showed: {}{more}",
                others.join(", ")
            )?;
        }
        Ok(())
    }

    /// The part of a silence in which nothing was recorded.
    pub(super) fn unseen(&self, row: &Row, from: Moment, to: Moment) -> String {
        let gaps = self.report.missing.iter().filter(|gap| {
            !gap.is_late_start() && (gap.uids.is_empty() || gap.uids.contains(&row.uid))
        });
        let mut inside: Vec<(Moment, Moment)> = gaps
            .map(|gap| (gap.from.max(from), gap.to.min(to)))
            .filter(|(from, to)| to.since(*from) >= MINUTE_MS / 2)
            .collect();
        inside.sort_unstable();
        inside.dedup_by(|next, last| next.0 <= last.1);
        let all: u64 = inside.iter().map(|(from, to)| to.since(*from)).sum();
        match all {
            0 => String::new(),
            all => format!(", {} of it not recorded", length(all)),
        }
    }

    /// The longest time in which a supervisor was not at work and a helper was.
    pub(super) fn longest_rest(&self) -> Option<(String, Moment, Moment)> {
        let report = self.report;
        let works = |uid| {
            let lane = report.lanes.iter().find(|lane| lane.uid == uid);
            lane.map_or_else(Vec::new, |lane| at_work(&lane.spans))
        };
        let mut best: Option<(String, Moment, Moment)> = None;
        for one in &report.supervisors {
            let own = works(one.uid);
            for (from, to) in one.helpers.iter().flat_map(|helper| works(*helper)) {
                // What the supervisor did in this time cuts it into pieces.
                let mut at = from;
                for (start, end) in own.iter().copied().chain([(to, to)]) {
                    let until = start.min(to);
                    let longest = best
                        .as_ref()
                        .map_or(REST_MS, |(_, from, to)| to.since(*from) + 1);
                    if until.since(at) >= longest {
                        best = Some((one.terminal.clone(), at, until));
                    }
                    at = at.max(end);
                }
            }
        }
        best
    }
}

/// When somebody worked, across the gaps in the recording.
fn at_work(spans: &[Span]) -> Vec<(Moment, Moment)> {
    let mut all: Vec<(Moment, Moment)> = Vec::new();
    let mut gap = false;
    for span in spans {
        match span.0 {
            State::Working => match all.last_mut().filter(|_| gap) {
                Some(last) => last.1 = span.2,
                None => all.push((span.1, span.2)),
            },
            State::Gap => {}
            _ => gap = false,
        }
        gap = span.0 == State::Working || span.0 == State::Gap && gap;
    }
    all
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
            "merged into"
        } else {
            "not in"
        };
        let _ = write!(place, ", {sign} {main}");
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

fn list(commits: &[&Commit]) -> String {
    let name = |one: &&Commit| {
        let subject = words::name(&one.subject);
        match one.was.as_slice() {
            [] => format!("{} {subject}", one.id),
            was => format!(
                "{} ({} before it was amended) {subject}",
                one.id,
                was.join(", ")
            ),
        }
    };
    let all: Vec<String> = commits.iter().map(name).collect();
    if all.len() <= NAMED {
        return all.join("; ");
    }
    let (first, last) = (&all[..NAMED / 2], &all[all.len() - NAMED / 2..]);
    let between = all.len() - NAMED / 2 * 2;
    format!("{}; {between} more; {}", first.join("; "), last.join("; "))
}

/// Everything about one repository in a line.
fn state(one: &Repository) -> String {
    let mut parts: Vec<String> = Vec::new();
    let older = (one.count as usize).saturating_sub(one.commits.len());
    if older > 0 {
        let older = u32::try_from(older).unwrap_or(u32::MAX);
        parts.push(format!(
            "{} that are not listed",
            many(older, "older commit")
        ));
    }
    let mut groups: Vec<(String, u32)> = Vec::new();
    for commit in &one.commits {
        let place = place(commit, one);
        match groups.iter_mut().find(|(known, _)| *known == place) {
            Some((_, count)) => *count += 1,
            None => groups.push((place, 1)),
        }
    }
    parts.extend(
        groups
            .iter()
            .map(|(place, count)| format!("{} {place}", many(*count, "commit"))),
    );
    // The names beside the folder are who worked there, not who made these.
    let unclaimed = one.commits.iter().filter(|commit| commit.by.is_none());
    match unclaimed.count() {
        0 => {}
        all if all == one.commits.len() => {
            parts.push("made by nobody that was recorded".to_owned());
        }
        some => parts.push(format!("{some} of them by nobody that was recorded")),
    }
    if one.count == 0 {
        parts.push("no commit".to_owned());
    }
    if one.gone > 0 {
        parts.push(format!(
            "{} that no branch has any more",
            many(one.gone, "other commit")
        ));
    }
    if !one.tags.is_empty() {
        parts.push(format!("tagged {}", one.tags.join(", ")));
    }
    if one.changes > 0 {
        let more = one.changes as usize > one.changed.len();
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
