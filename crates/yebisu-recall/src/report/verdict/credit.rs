//! What a task brought about: its commits and pull requests, each once, by
//! whatever name git, gh, the agent or its closing words call it.

use super::{
    super::{
        Fact, Outcome,
        claims::{self, Claims},
        marks::{Mark, What},
    },
    Case, Draft,
};
use std::collections::{HashMap, HashSet};

/// Commits and pull requests named in one row.
const NAMED: usize = 4;

/// The commits and pull requests of a task.
#[derive(Debug, Default)]
pub(in crate::report) struct Credit {
    /// Commits by [`commit_key`].
    pub commits: Vec<u32>,
    /// Commits whose id nobody saw.
    pub unnamed: u32,
    /// Pull requests by the names that [`Requests`] knows.
    pub requests: Vec<String>,
}

/// Pull requests by their names. Claude Code tells only the number of one
/// (`Created PR #89`); it is then the one whose address ends in that number.
#[derive(Debug, Default)]
pub(in crate::report) struct Requests {
    names: Vec<String>,
    by_name: HashMap<String, usize>,
    by_number: HashMap<String, usize>,
}

impl Requests {
    /// The index of a request, and whether it was unknown until now.
    pub fn add(&mut self, name: &str) -> (usize, bool) {
        let name = request_key(name);
        if let Some(at) = self.by_name.get(&name) {
            return (*at, false);
        }
        let number = name.rsplit('#').next().unwrap_or_default().to_owned();
        if let Some(at) = self.by_number.get(&number)
            && (self.is_bare(*at) || name.starts_with('#'))
        {
            let at = *at;
            if self.is_bare(at) {
                self.names[at].clone_from(&name);
            }
            self.by_name.insert(name, at);
            return (at, false);
        }
        let at = self.names.len();
        self.by_name.insert(name.clone(), at);
        self.by_number.insert(number, at);
        self.names.push(name);
        (at, true)
    }

    /// Whether only the number of a request is known.
    fn is_bare(&self, at: usize) -> bool {
        self.names[at].starts_with('#')
    }
}

impl Case<'_> {
    /// Whether anything shows that the work came to something.
    pub(super) fn achieved(&self) -> bool {
        let tally = &self.task.tally;
        tally.passing().is_some()
            || tally.built().is_some()
            || self
                .task_marks()
                .any(|mark| matches!(mark.what, What::Commit { .. } | What::PullRequest { .. }))
            || {
                let claims = self.claims();
                claims.count > 0 || !claims.requests.is_empty()
            }
    }

    fn task_marks(&self) -> impl Iterator<Item = &Mark> {
        self.task.marks.iter().filter_map(|at| self.marks.get(*at))
    }

    /// Commits and pull requests that the closing words claim as their own.
    /// One that is only mentioned was made by somebody else.
    fn claims(&self) -> Claims {
        claims::claims(&self.glance.closing)
    }

    /// Whether the commands that were to commit failed: those of their group or,
    /// when no screen showed them, of the last one.
    fn commit_failed(&self) -> bool {
        let mut waits = false;
        let mut seen = false;
        let mut failed = false;
        for mark in self.task_marks() {
            match &mark.what {
                What::Command(command) if !command.commits.is_empty() => waits = true,
                What::Folded(fold) => {
                    if waits || !seen {
                        failed = fold.failed > 0 && fold.commits.is_empty();
                    }
                    seen |= std::mem::take(&mut waits);
                }
                _ => {}
            }
        }
        failed
    }

    /// Adds what the task brought about, the newest first, and returns all of
    /// its commits and pull requests.
    pub(super) fn achievements(&mut self, outcome: Outcome) -> Credit {
        let mut commits: Vec<(Option<u32>, Named<'_>)> = Vec::new();
        let mut known: HashSet<u32> = HashSet::new();
        let mut names = Requests::default();
        let mut requests: Vec<Named<'_>> = Vec::new();
        for mark in self.task_marks() {
            match &mark.what {
                What::Commit { id, amends, .. } => {
                    // The commit before it is gone, unless another task made it.
                    let same = |(_, one): &mut (Option<u32>, Named<'_>)| {
                        one.mark.is_some_and(|one| one.place.uid == mark.place.uid)
                    };
                    if *amends && let Some((old, _)) = commits.pop_if(same) {
                        old.map(|old| known.remove(&old));
                    }
                    let key = (!id.is_empty()).then(|| commit_key(id));
                    if key.is_none_or(|key| known.insert(key)) {
                        commits.push((key, Named::of(mark)));
                    }
                }
                What::PullRequest { url, merged } => {
                    let bare = |one: &Named<'_>| one.mark.is_some_and(|mark| is_bare(&mark.what));
                    let (at, new) = names.add(url);
                    match requests.get_mut(at) {
                        _ if new => requests.push(Named::of(mark)),
                        Some(one) if *merged => one.merged = Some(mark),
                        // An address says more than a number.
                        Some(one) if bare(one) => one.mark = Some(mark),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let claims = self.claims();
        let request = |(one, merged): (&'_ claims::Claim, bool)| {
            let url = one.name.clone();
            (Fact::PullRequest { url, merged }, one.quote.clone())
        };
        let told: Vec<(Fact, String)> = claims
            .commits
            .iter()
            .map(|one| {
                let fact = Fact::Commit {
                    id: one.name.clone(),
                    subject: one.subject.clone(),
                };
                (fact, one.quote.clone())
            })
            .chain(claims.requests.iter().map(|one| (one, false)).map(request))
            .chain(claims.merged.iter().map(|one| (one, true)).map(request))
            .collect();
        for (fact, quote) in &told {
            let named = Named {
                mark: None,
                merged: None,
                claim: Some((fact, quote)),
            };
            match fact {
                // Of a commit that is only told no more is known. Where its command
                // failed, the words are wrong.
                Fact::Commit { id, .. } if id.is_empty() => {
                    if commits.is_empty() && !self.commit_failed() {
                        commits.push((None, named));
                    }
                }
                // Of `first..last` both ends are known, and the words stand once.
                Fact::Commit { id, .. } => {
                    for (at, id) in id.split("..").enumerate() {
                        let key = commit_key(id);
                        let named = if at == 0 { named } else { Named::default() };
                        if !known.insert(key) {
                            continue;
                        }
                        // It is most likely one whose id nobody saw yet.
                        let unnamed = commits.iter_mut().find(|(key, _)| key.is_none());
                        match unnamed {
                            Some(commit) => *commit = (Some(key), named),
                            None => commits.push((Some(key), named)),
                        }
                    }
                }
                Fact::PullRequest { url, merged } => {
                    let (at, new) = names.add(url);
                    match requests.get_mut(at) {
                        _ if new => requests.push(named),
                        Some(one)
                            if one.merged.is_none()
                                && (*merged
                                    || one.mark.is_some_and(|mark| is_bare(&mark.what))) =>
                        {
                            *one = named;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let newest = |list: &mut dyn DoubleEndedIterator<Item = &Named<'_>>| -> Vec<Draft> {
            list.rev()
                .filter(|named| named.mark.is_some() || named.claim.is_some())
                .take(NAMED)
                .map(|named| self.named(named))
                .collect()
        };
        let mut facts = newest(&mut requests.iter());
        facts.extend(newest(&mut commits.iter().map(|(_, named)| named)));
        let tally = &self.task.tally;
        let passing = tally.passing().and_then(|run| self.result(run));
        let built = tally
            .built()
            .filter(|_| passing.is_none() && outcome == Outcome::Finished)
            .and_then(|run| self.result(run));
        facts.extend(passing);
        facts.extend(built);
        let ids: Vec<u32> = commits.iter().filter_map(|(key, _)| *key).collect();
        // The words may count more than the screens showed.
        let all = u32::try_from(commits.len()).unwrap_or(u32::MAX);
        let named = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        let told = if all == 0 { 0 } else { claims.count };
        let unnamed = all.max(told).saturating_sub(named);
        self.facts.extend(facts);
        if self.facts.is_empty() {
            self.gave_back();
        }
        Credit {
            commits: ids,
            unnamed,
            requests: names.names,
        }
    }

    /// The statement about one commit or pull request.
    fn named(&self, named: &Named<'_>) -> Draft {
        if let Some((fact, quote)) = named.claim {
            return Draft::new(fact.clone())
                .shown(self.at, quote)
                .shown(self.drawn(), quote);
        }
        let fact = |what: Option<&What>, merged: bool| match what {
            Some(What::Commit { id, subject, .. }) => Fact::Commit {
                id: id.clone(),
                subject: subject.clone(),
            },
            Some(What::PullRequest { url, .. }) => Fact::PullRequest {
                url: url.clone(),
                merged,
            },
            _ => Fact::Other,
        };
        let what = named.mark.map(|mark| &mark.what);
        let merged = named.merged.or(named.mark.filter(|_| is_merged(what)));
        match (merged, named.mark) {
            (Some(mark), _) => self.marked(fact(what, true), mark),
            (None, Some(mark)) => self.marked(fact(what, false), mark),
            (None, None) => Draft::new(Fact::Other),
        }
    }
}

/// `#12`: nobody saw of which project.
fn is_bare(what: &What) -> bool {
    matches!(what, What::PullRequest { url, .. } if url.starts_with('#'))
}

fn is_merged(what: Option<&What>) -> bool {
    matches!(what, Some(What::PullRequest { merged: true, .. }))
}

/// A commit or a pull request, by the line or the sentence that names it.
#[derive(Clone, Copy, Default)]
struct Named<'a> {
    mark: Option<&'a Mark>,
    /// The line that says that it was merged.
    merged: Option<&'a Mark>,
    claim: Option<(&'a Fact, &'a String)>,
}

impl<'a> Named<'a> {
    fn of(mark: &'a Mark) -> Self {
        Self {
            mark: Some(mark),
            merged: None,
            claim: None,
        }
    }
}

/// A commit by the first seven digits of its id, the shortest that git prints.
/// It shortens an id differently from one command to the next.
fn commit_key(id: &str) -> u32 {
    id.get(..7)
        .and_then(|start| u32::from_str_radix(start, 16).ok())
        .unwrap_or_default()
}

/// `https://github.com/a/b/pull/12` and gh's `a/b#12` are the same.
pub(in crate::report) fn request_key(name: &str) -> String {
    let parts = name
        .rsplit_once('#')
        .or_else(|| name.split_once("/pull/"))
        .or_else(|| name.split_once("/-/merge_requests/"))
        .or_else(|| name.split_once("/merge_requests/"));
    let Some((repository, number)) = parts else {
        return name.to_owned();
    };
    if repository.is_empty() {
        return name.to_owned();
    }
    let mut path = repository.rsplit('/');
    let project = path.next().unwrap_or_default();
    let owner = path.next().unwrap_or_default();
    format!("{owner}/{project}#{number}").to_lowercase()
}

#[cfg(test)]
#[path = "credit_tests.rs"]
mod tests;
