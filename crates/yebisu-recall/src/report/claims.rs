//! The commits and pull requests that an agent says it made: in a sentence, in
//! a list below one, as a range, or only as a number. Claude Code folds the
//! output of its commands away, so these words are often all there is.

use super::{
    asking::unmarked,
    closing::{self, Text},
    marks, words,
};

/// A commit or a pull request in the words that claim it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Claim {
    /// The id of a commit, `first..last` of several, or the name of a pull
    /// request; empty when it has none.
    pub name: String,
    pub subject: String,
    pub quote: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Claims {
    pub commits: Vec<Claim>,
    /// How many commits there are by these words; more than are named, perhaps.
    pub count: u32,
    pub requests: Vec<Claim>,
    /// Pull requests that it says it merged.
    pub merged: Vec<Claim>,
}

/// Numbers that agents write as words.
const NUMBERS: [&str; 13] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve",
];
/// No message counts more than this and is right.
const MOST: u32 = 200;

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
            let counted = count(plain);
            listed |= counted.is_some() || heads_commits(plain);
            let made = closing::commits(plain) || behind_a_request(plain) || done_in(plain);
            if !made && counted.is_none() {
                continue;
            }
            all.count = all.count.max(counted.unwrap_or(1));
            let quote = words::quote(sentence);
            let named = if made { ids(plain) } else { Vec::new() };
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
    let named = all.commits.iter();
    let named: usize = named.map(|one| 1 + one.name.matches("..").count()).sum();
    all.count = all.count.max(u32::try_from(named).unwrap_or(MOST));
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

/// The ids that a sentence names as its own: one, `a and b`, or `a..b`. Words
/// between two ids say that the second is another's: `1a2b3c4 on top of ...`.
fn ids(sentence: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut from = 0;
    let mut end = 0;
    while let Some(id) = marks::named_commit(&sentence[from..]) {
        let Some(at) = sentence[from..].find(id).map(|at| from + at) else {
            break;
        };
        let between = sentence[end..at].trim_matches([' ', '`', '*', '(', ')', '（', '）']);
        match all.last_mut() {
            None => all.push(id.to_owned()),
            Some(last) if is_range(between) => *last = format!("{last}..{id}"),
            Some(_)
                if matches!(
                    between,
                    "," | "and" | ", and" | "&" | "/" | "+" | "と" | "、"
                ) =>
            {
                all.push(id.to_owned());
            }
            Some(_) => break,
        }
        end = at + id.len();
        from = end;
    }
    all
}

fn is_range(between: &str) -> bool {
    between == "から"
        || !between.is_empty()
            && between.chars().all(|c| {
                matches!(
                    c,
                    '〜' | '～' | '~' | '–' | '—' | '-' | '.' | '…' | '→' | ' '
                )
            })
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

/// A heading above commits: `Commits:`.
fn heads_commits(sentence: &str) -> bool {
    let text = Text::of(sentence);
    let about = text.any(&["commit", "commits", "committed", "コミット"]);
    about
        && (closing::commits(sentence)
            || sentence.trim_end_matches(['*', ' ']).ends_with([':', '：']))
        && !text.any(&[
            "suspect", "suspects", "bad", "broke", "原因", "upstream", "since",
        ])
}

/// How many commits a sentence says there are: `Four commits on main`,
/// `コミットは2つに分けています`, or one for each of several things.
fn count(sentence: &str) -> Option<u32> {
    let text = Text::of(sentence);
    let others = [
        "ahead", "behind", "last", "previous", "earlier", "existing", "upstream", "squash",
        "should", "would", "not", "no", "didn't", "don't", "haven't", "won't",
    ];
    // `on top of the existing three` says nothing about these four.
    let head = text.0.split(" on top of").next().unwrap_or_default();
    let head = Text(format!("{head} "));
    if head.any(&others) || head.any(&["以前", "既存の", "ません"]) {
        return None;
    }
    let number = per_thing(&head.0)
        .or_else(|| in_english(&head.0))
        .or_else(|| in_japanese(&head.0))?;
    (1..=MOST).contains(&number).then_some(number)
}

fn in_english(text: &str) -> Option<u32> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ',' | ':'))
        .filter(|word| !word.is_empty())
        .collect();
    let at = words
        .iter()
        .position(|word| word.trim_end_matches(['.', ')', '*']) == "commits")?;
    // `two small, separate commits`
    words[at.saturating_sub(4)..at]
        .iter()
        .rev()
        .find_map(|word| number(word.trim_matches('*')))
}

fn in_japanese(text: &str) -> Option<u32> {
    let behind = text.match_indices("コミット").find_map(|(at, word)| {
        let rest = text[at + word.len()..].trim_start_matches(['は', 'を', 'も', ' ', ':', '：']);
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let unit = rest[digits..].trim_start();
        (unit.starts_with(['つ', '件', '個', '回']) || unit.starts_with("本"))
            .then(|| rest[..digits].parse().ok())?
    });
    behind.or_else(|| {
        text.match_indices("コミット").find_map(|(at, _)| {
            let before = text[..at].trim_end_matches(['の', ' ']);
            let before = before
                .trim_end_matches(['つ', '件', '個', '回', '本'])
                .trim_end();
            let digits = before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            // `章ごとに1コミット` counts for each of them.
            (!before[..digits].trim_end().ends_with(['に', '各']))
                .then(|| before[digits..].parse().ok())?
        })
    })
}

/// `1〜5章を書いて、章ごとに1コミット`, `three fixes, one commit per fix`: as many
/// as there are things.
fn per_thing(text: &str) -> Option<u32> {
    if let Some((before, after)) = text.split_once("ごとに")
        && after.contains("コミット")
    {
        let from = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| !matches!(c, '、' | '。' | ' ' | 'を' | 'は' | 'て' | 'で' | '・'))
            .last()
            .map_or(before.len(), |(at, _)| at);
        let thing = before[from..].trim_start_matches(|c: char| c.is_ascii_digit());
        return things(&before[..from], thing);
    }
    let thing = [
        "commit per ",
        "commit for each ",
        "commits for each ",
        "commit for every ",
    ]
    .iter()
    .find_map(|words| text.split_once(words))
    .map(|(_, rest)| rest)?;
    let thing = thing.split(|c: char| !c.is_alphanumeric()).next()?;
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
        .collect();
    let many = [format!("{thing}s"), format!("{thing}es")];
    let at = words
        .iter()
        .position(|word| many.iter().any(|many| many == word))?;
    words[at.saturating_sub(3)..at]
        .iter()
        .rev()
        .find_map(|word| number(word))
}

/// The number in front of a Japanese counter, `5章` or `1〜5章`.
fn things(text: &str, thing: &str) -> Option<u32> {
    if thing.is_empty() {
        return None;
    }
    let digits = |text: &str| -> (usize, Option<u32>) {
        let at = text.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (at, text[at..].parse().ok())
    };
    text.match_indices(thing).find_map(|(at, _)| {
        let (start, last) = digits(&text[..at]);
        let last = last?;
        let before = text[..start].trim_end_matches(['〜', '～', '~', '-', '–']);
        if before.len() == start {
            return Some(last);
        }
        let first = digits(before.trim_end_matches(thing)).1?;
        last.checked_sub(first).map(|more| more + 1)
    })
}

fn number(word: &str) -> Option<u32> {
    let known = NUMBERS.iter().position(|number| *number == word);
    known
        .and_then(|at| u32::try_from(at).ok())
        .or_else(|| word.parse().ok())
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
