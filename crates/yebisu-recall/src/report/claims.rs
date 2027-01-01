//! The commits and pull requests that an agent says it made, in a sentence or in a
//! list below one. Of commits that is asked only where Git cannot be.

use super::{
    asking::unmarked,
    closing::{self, Text},
    marks, words,
};

/// A commit or a pull request in the words that claim it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Claim {
    /// The id of a commit, or the name of a pull request; empty when it has none.
    pub name: String,
    pub subject: String,
    pub quote: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Claims {
    pub commits: Vec<Claim>,
    pub requests: Vec<Claim>,
    /// Pull requests that it says it merged.
    pub merged: Vec<Claim>,
}

pub(super) fn claims(closing: &[String]) -> Claims {
    let mut all = Claims::default();
    // Whether the words above a list say that it names commits.
    let mut listed = false;
    // The same of pull requests: `I opened two pull requests:`.
    let mut opened = false;
    let mut said = None;
    let request = |name: String, sentence: &str| Claim {
        name,
        subject: String::new(),
        quote: words::quote(sentence),
    };
    for paragraph in closing {
        if let Some(url) = marks::pull_request(paragraph).filter(|_| opened) {
            all.requests.push(request(url, paragraph));
            continue;
        }
        if let Some(claim) = item(paragraph).filter(|_| listed) {
            all.commits.push(claim);
            continue;
        }
        if !words::is_item(paragraph) {
            listed = false;
            opened = false;
        }
        for sentence in words::sentences(paragraph) {
            let plain = unmarked(sentence);
            let named = marks::pull_request(plain).or_else(|| numbered(plain));
            if closing::opens(plain) {
                opened |= named.is_none() && about_requests(plain);
                all.requests
                    .extend(named.map(|name| request(name, sentence)));
            } else if closing::merges(plain) {
                let all_named = every_number(plain).into_iter();
                let all_named = named.into_iter().chain(all_named);
                for name in all_named {
                    let known = |one: &Claim| one.name.ends_with(name.trim_start_matches('#'));
                    if !all.merged.iter().any(known) {
                        all.merged.push(request(name, sentence));
                    }
                }
            }
            listed |= heads_commits(plain);
            if !(closing::commits(plain) || behind_a_request(plain) || done_in(plain)) {
                continue;
            }
            let quote = words::quote(sentence);
            let named = ids(plain);
            if named.is_empty() {
                said = said.or(Some(quote.clone()));
            }
            all.commits.extend(named.into_iter().map(|name| Claim {
                name,
                subject: String::new(),
                quote: quote.clone(),
            }));
        }
    }
    // Words without an id are kept only when nothing says more.
    if all.commits.is_empty()
        && let Some(quote) = said
    {
        all.commits.push(Claim {
            name: String::new(),
            subject: String::new(),
            quote,
        });
    }
    all
}

/// `1ece6ed Add an option`, an item of a list of commits.
fn item(paragraph: &str) -> Option<Claim> {
    let text = unmarked(paragraph).trim_start_matches(['`', '[', '(']);
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(text.len());
    let (id, rest) = text.split_at(end);
    if !is_id(id) {
        return None;
    }
    let rest = rest.trim_start_matches(['`', ']', ')', ':', '：', '-', '—', '–', '*', ' ', ',']);
    let subject = words::sentences(rest).next().unwrap_or_default();
    Some(Claim {
        name: id.to_owned(),
        subject: words::name(subject.trim_end_matches('.')),
        quote: words::quote(words::sentences(paragraph).find(|one| one.contains(id))?),
    })
}

/// An abbreviated id, not a word such as `defaced` or a number.
fn is_id(word: &str) -> bool {
    marks::named_commit(word).is_some_and(|id| id == word)
}

/// The ids that a sentence names as its own: one, `a and b`, or the two ends of
/// `a..b`. Words between two ids say that the second is another's: `1a2b3c4 on top
/// of ...`.
fn ids(sentence: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(id) = marks::named_commit(&sentence[from..]) {
        let Some(at) = sentence[from..].find(id).map(|at| from + at) else {
            break;
        };
        let between = sentence[from..at].trim_matches([' ', '`', '*', '(', ')', '（', '）', ',']);
        let goes_on = matches!(between, "and" | "と" | "から")
            || !between.contains(|c: char| c.is_alphanumeric());
        if !(all.is_empty() || goes_on) {
            break;
        }
        all.push(id.to_owned());
        from = at + id.len();
    }
    all
}

/// `Fixed in 1a2b3c4.`, but not `The bug was fixed in 1a2b3c4`.
fn done_in(sentence: &str) -> bool {
    let lower = closing::lowered(sentence);
    let done = [
        "fixed",
        "done",
        "added",
        "implemented",
        "resolved",
        "changed",
        "updated",
        "landed",
        "pushed",
        "both fixed",
        "all fixed",
    ];
    let rest = done.iter().find_map(|done| lower.strip_prefix(done));
    rest.and_then(|rest| {
        let rest = rest.strip_prefix(" it").unwrap_or(rest);
        rest.strip_prefix(" in ")
            .or_else(|| rest.strip_prefix(" as "))
    })
    .map(|rest| rest.trim_start_matches(['`', '*']))
    .and_then(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric()).next())
    .is_some_and(is_id)
}

/// `PR: https://… (branch dry-run, commit 5f45062)`: what was delivered with it.
fn behind_a_request(sentence: &str) -> bool {
    let lower = closing::lowered(sentence);
    let own = [
        "(commit ",
        ", commit ",
        "（commit ",
        "、commit ",
        "(コミット",
        "（コミット",
        "、コミット",
    ];
    let named = own.iter().any(|own| {
        lower
            .split_once(own)
            .is_some_and(|(_, rest)| !ids(rest.trim_start_matches([' ', ':', '`'])).is_empty())
    });
    let delivered = Text::of(sentence).any(&["pr", "pull request", "pushed", "branch", "プッシュ"]);
    named && delivered && !Text::of(sentence).any(&["reverts", "introduced", "regression", "原因"])
}

/// Words above a list whose items begin with ids: `Commits:`, `I made two commits.`
fn heads_commits(sentence: &str) -> bool {
    let text = Text::of(sentence);
    text.any(&["commit", "commits", "committed", "コミット"])
        && !text.any(&[
            "suspect", "suspects", "bad", "broke", "原因", "upstream", "since", "ahead", "behind",
        ])
}

fn about_requests(sentence: &str) -> bool {
    Text::of(sentence).any(&[
        "pr",
        "prs",
        "pull request",
        "pull requests",
        "プルリクエスト",
        "pr を",
    ]) || closing::lowered(sentence).starts_with("pr")
}

/// `#61 and #62` of a sentence about merges.
fn every_number(sentence: &str) -> Vec<String> {
    let parts = sentence.split('#').skip(1);
    parts
        .filter_map(|part| words::leading_number(part).map(|number| format!("#{number}")))
        .collect()
}

/// `PR #12`, where no address says more.
fn numbered(sentence: &str) -> Option<String> {
    let lower = closing::lowered(sentence);
    ["pr #", "pull request #", "pr#"].iter().find_map(|name| {
        let at = lower.find(name)? + name.len();
        words::leading_number(&lower[at..]).map(|number| format!("#{number}"))
    })
}

#[cfg(test)]
#[path = "claims_tests.rs"]
mod tests;
