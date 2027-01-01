//! The few closing words of an agent that a reader asks for in the morning.
//!
//! The first sentence tells what was done, and often only that it is done. What
//! matters stands further down: that the tests pass, what changes for others,
//! what was left alone, which way is recommended, why it stopped. Each of these
//! is told by the form of its sentence, and each is shown in the agent's own
//! words, in their order.

use super::{
    asking::{self, unmarked},
    closing::{self, Text},
    words,
};
use unicode_width::UnicodeWidthStr;

/// Sentences besides the first one.
const MORE: usize = 4;
/// Items below a heading that are shown.
const PARTS: usize = 3;
/// A heading or a remark of fewer letters needs the sentence behind it.
const SHORT: usize = 48;
/// A first sentence of fewer columns brings the second one.
const SHORT_FIRST: usize = 110;

/// What a sentence is good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Kind {
    /// What is left for the reader to do.
    Todo,
    /// What the reader has to know before using the work.
    Caution,
    /// The way that the agent recommends.
    Advice,
    /// What the agent did not do, or left as it was.
    Undone,
    /// What tests said, in the agent's words.
    Tests,
    /// Why something stopped or went wrong.
    Cause,
    /// On which branch the work is, and how far it was delivered.
    Delivery,
    /// What the agent decided by itself.
    Own,
}

/// How many sentences of each kind are shown, the most wanted kind first.
const WANTED: [(Kind, usize); 8] = [
    (Kind::Todo, 1),
    (Kind::Caution, 1),
    (Kind::Advice, 1),
    (Kind::Cause, 1),
    (Kind::Undone, 2),
    (Kind::Tests, 1),
    (Kind::Delivery, 1),
    (Kind::Own, 1),
];

struct Found {
    /// Its place among all sentences.
    at: usize,
    /// The paragraph and its bytes that it takes, when it is a part of one.
    span: Option<(usize, usize, usize)>,
    kind: Option<Kind>,
    text: String,
}

/// The closing words in a few sentences, the first that says something in front.
/// `known` are quoted already; `tests` tells that a run on the screen speaks for
/// the tests, and `headless` that the first rows of the message are not there.
pub(super) fn digest(
    closing: &[String],
    known: &[&str],
    tests: bool,
    headless: bool,
) -> Vec<String> {
    let mut found: Vec<Found> = Vec::new();
    let mut number = 0;
    // A heading such as `Not included`, and how many parts of it are still wanted.
    let mut section: Option<(Kind, &str)> = None;
    for (at, paragraph) in closing.iter().enumerate() {
        let sentences: Vec<&str> = words::sentences(paragraph).collect();
        if let Some(head) = heading(paragraph).filter(|_| at + 1 < closing.len()) {
            number += sentences.len();
            section = Kind::of_section(head).map(|kind| (kind, paragraph.as_str()));
            continue;
        }
        if let Some((kind, head)) = section.take()
            && let Some(first) = sentences.first()
            && let parts = parts(&closing[at..])
            && !words::is_question(first)
            // A sentence that says it by itself stands alone.
            && self::kind(first, paragraph).is_none()
        {
            // A heading gives its parts their meaning, so it stands with them.
            found.push(Found {
                at: number,
                span: None,
                kind: Some(kind),
                text: words::passage(&format!("{head} {parts}")),
            });
        }
        for (index, sentence) in sentences.iter().enumerate() {
            number += 1;
            let Some(kind) = kind(sentence, paragraph) else {
                continue;
            };
            if kind == Kind::Tests && tests {
                continue;
            }
            let next = sentences.get(index + 1).copied();
            let (from, to) = with_next(paragraph, sentence, next, kind);
            found.push(Found {
                at: number,
                span: Some((at, from, to)),
                kind: Some(kind),
                text: words::passage(words::without_dash(&paragraph[from..to])),
            });
            if kind == Kind::Advice {
                found.extend(named_way(closing, at, sentence).map(|text| Found {
                    at: number,
                    span: None,
                    kind: Some(kind),
                    text,
                }));
            }
        }
    }
    let is_known = |text: &str| known.iter().any(|one| overlap(one, text));
    found.retain(|one| !is_known(&one.text));
    let mut chosen: Vec<Found> = Vec::new();
    let first = summary(closing, !found.is_empty())
        // A sentence from the middle is shown only when there is no other.
        .filter(|_| !headless || found.is_empty());
    if let Some((at, from, to)) = first {
        let text = words::passage(words::without_dash(&closing[at][from..to]));
        if !is_known(&text) {
            chosen.push(Found {
                at: 0,
                span: first,
                kind: None,
                text,
            });
        }
    }
    let first = chosen.len();
    for (kind, most) in WANTED {
        // The heading of the way that is recommended comes with it.
        let most = most + usize::from(kind == Kind::Advice);
        let mut taken = 0;
        for one in &mut found {
            let new = one.kind == Some(kind)
                && !chosen
                    .iter()
                    .any(|other| overlap(&other.text, &one.text) || other.meets(one));
            if new && taken < most && chosen.len() < first + MORE {
                taken += 1;
                chosen.push(Found {
                    at: one.at,
                    span: one.span,
                    kind: one.kind.take(),
                    text: std::mem::take(&mut one.text),
                });
            }
        }
    }
    chosen.sort_by_key(|one| one.at);
    chosen.into_iter().map(|one| one.text).collect()
}

impl Found {
    /// Whether the two take the same words of the message.
    fn meets(&self, other: &Self) -> bool {
        let spans = self.span.zip(other.span);
        spans.is_some_and(|(one, other)| one.0 == other.0 && one.1 < other.2 && other.1 < one.2)
    }
}

/// Whether one holds the other: the same words are not said twice. A word or two
/// are in many sentences.
fn overlap(one: &str, other: &str) -> bool {
    let long = one.width().min(other.width()) >= 12;
    one == other || long && (one.contains(other) || other.contains(one))
}

/// The first sentence that says something, with the next one when it is short.
/// `more` tells that other sentences will be shown, so that one that says nothing
/// can be left out.
fn summary(closing: &[String], more: bool) -> Option<(usize, usize, usize)> {
    let only_items = closing.iter().all(|one| words::is_item(one));
    let mut first = None;
    let mut announced = false;
    for (at, paragraph) in closing.iter().enumerate() {
        if words::is_item(paragraph) && !only_items {
            // What a list says needs the words before it: `Here is what I did:`.
            // What follows a list is no summary.
            if announced {
                let label = words::choice(paragraph).map(|(_, label)| label);
                let text = label.unwrap_or(words::without_dash(paragraph));
                let from = paragraph.len() - text.len();
                return Some((at, from, paragraph.len()));
            }
            if more || first.is_some() {
                break;
            }
            continue;
        }
        if heading(paragraph).is_some() && closing.len() > at + 1 {
            announced |= tells_of_work(paragraph);
            continue;
        }
        let mut from = 0;
        for sentence in words::sentences(paragraph) {
            from += paragraph[from..].find(sentence).unwrap_or_default();
            if !words::is_question(sentence) && !is_empty(sentence) {
                return Some((at, from, with_second(paragraph, from, sentence)));
            }
            announced |= announces_a_list(sentence);
            first = first.or(Some((at, from, from + sentence.len())));
            from += sentence.len();
        }
        // Behind words that announce something else stand its parts.
        if more && first.is_some() && !announced {
            return None;
        }
    }
    let any = || {
        let paragraph = closing.first()?;
        Some((0, 0, words::sentences(paragraph).next()?.len()))
    };
    first.or_else(any).filter(|_| !more)
}

/// What stands below a heading: a sentence, or the first items of a list as far
/// as they fit.
fn parts(below: &[String]) -> String {
    let first = |one: &String| {
        // The number of an item is no sentence.
        let label = words::choice(one).map_or(one.as_str(), |(_, label)| label);
        let sentence = words::sentences(label).next().unwrap_or_default();
        let end = one.find(sentence).unwrap_or_default() + sentence.len();
        one[..end].to_owned()
    };
    let mut all = below.first().map(first).unwrap_or_default();
    for (before, item) in below.iter().zip(&below[1..]).take(PARTS - 1) {
        let next = first(item);
        // Only whole items stand next to each other on the screen.
        let fits = all.chars().count() + next.chars().count() <= words::PASSAGE * 3 / 4;
        if !(fits && words::is_item(before) && words::is_item(item) && all.ends_with(before)) {
            break;
        }
        all.push(' ');
        all.push_str(&next);
    }
    all
}

/// The end of a short first sentence, or of the one behind it: `Fixed in 1a2b3c4. It read the
/// number as hours.`
fn with_second(paragraph: &str, from: usize, sentence: &str) -> usize {
    let end = from + sentence.len();
    let rest = &paragraph[end..];
    words::sentences(rest)
        .next()
        .filter(|next| sentence.width() <= SHORT_FIRST && !words::is_question(next))
        .and_then(|next| Some(end + rest.find(next)? + next.len()))
        .filter(|both| paragraph[from..*both].chars().count() <= words::PASSAGE)
        .unwrap_or(end)
}

/// `Here's a summary of what changed:`, `変更点は次のとおりです。`
fn announces_a_list(sentence: &str) -> bool {
    is_empty(sentence) && tells_of_work(sentence)
}

/// Whether a heading stands above what was done.
fn tells_of_work(heading: &str) -> bool {
    let text = Text::of(heading);
    text.any(&[
        "summary",
        "changed",
        "changes",
        "did",
        "done",
        "fixed",
        "added",
        "updated",
        "変更",
        "対応",
        "行った",
        "直した",
        "やった",
        "したこと",
        "まとめ",
    ]) && Kind::of_section(heading).is_none()
}

/// A short row without an end, such as `What changed`, `**Not included:**` or
/// `現状`.
fn heading(paragraph: &str) -> Option<&str> {
    let text = unmarked(paragraph).trim_end_matches(['*', '_', ' ', '`', ':', '：']);
    let heads = !words::is_item(paragraph)
        && text.width() <= 48
        && !text.ends_with(['.', '。', '!', '！', '?', '？', ')', '）'])
        && !text.contains([':', '：', '。'])
        && !text.contains(". ");
    heads.then_some(text)
}

/// `Done.`, `Here's what I found:`: words that only lead to others.
fn is_empty(sentence: &str) -> bool {
    let text = unmarked(sentence);
    let end = text.trim_end_matches(['*', '_', ' ']);
    let lower = closing::lowered(text);
    end.width() < 12
        || end.ends_with([':', '：'])
        || [
            "here's",
            "here is",
            "here are",
            "below is",
            "below are",
            "i've finished",
            "all done",
            "以下",
            "次のとおり",
            "完了しました。",
        ]
        .iter()
        .any(|start| lower.starts_with(start))
}

/// A sentence, and the next one where it says too little by itself: `My
/// recommendation: C.`, `Note: results may be lost.`
fn with_next(paragraph: &str, sentence: &str, next: Option<&str>, kind: Kind) -> (usize, usize) {
    let start = paragraph.find(sentence).unwrap_or_default();
    let needs = matches!(
        kind,
        Kind::Todo | Kind::Caution | Kind::Advice | Kind::Cause
    ) && sentence.chars().count() <= SHORT;
    if needs
        && let Some(next) = next.filter(|next| !words::is_question(next))
        && let Some(at) = paragraph[start + sentence.len()..].find(next)
    {
        let end = start + sentence.len() + at + next.len();
        return (start, end);
    }
    (start, start + sentence.len())
}

/// `Option C` or `1` in a recommendation: the words that say what that is.
fn named_way(closing: &[String], advice: usize, sentence: &str) -> Option<String> {
    let lower = closing::lowered(sentence);
    let names = |name: &str| {
        let at = lower.find(name)?;
        let after = lower[at + name.len()..].chars().next();
        let ends = after.is_none_or(|c| !c.is_ascii_alphanumeric());
        ends.then_some(at)
    };
    let above = &closing[..advice];
    let named = above.iter().filter_map(|paragraph| {
        let (way, sign) = asking::way(paragraph)?;
        let at = [
            format!("{way} {sign}"),
            format!("{way}{sign}"),
            format!("{sign}{way}"),
        ]
        .iter()
        .find_map(|name| names(name))?;
        Some((at, unmarked(paragraph)))
    });
    let first = named.min_by_key(|(at, _)| *at).map(|(_, text)| text);
    let text = first.or_else(|| {
        // `I'd start with 1`, `おすすめは1です`, and not `10 minutes` or `1.5`.
        let numbers: Vec<(u32, &str)> = above.iter().filter_map(|one| words::choice(one)).collect();
        let (_, label) = numbers.iter().find(|(number, _)| {
            [" ", "は", "(", "#"].iter().any(|before| {
                let name = format!("{before}{number}");
                lower.split_once(&name).is_some_and(|(_, rest)| {
                    let rest = rest.trim_start_matches(['番', ')']);
                    rest.is_empty()
                        || rest.starts_with([',', ';', 'で', 'を', 'が', 'の', 'に', 'と', '。'])
                        || rest == "."
                        || rest.starts_with(". ")
                        || [" because", " since", " for", " as", " and", " first"]
                            .iter()
                            .any(|word| rest.starts_with(word))
                })
            })
        })?;
        (numbers.len() > 1).then_some(*label)
    })?;
    let first = words::sentences(text).next().unwrap_or(text);
    Some(words::passage(first))
}

/// The kind of a sentence, by its form.
pub(super) fn kind(sentence: &str, paragraph: &str) -> Option<Kind> {
    if words::is_question(sentence) {
        return None;
    }
    let text = Text::of(unmarked(sentence));
    if leaves_work(&text) {
        return Some(Kind::Todo);
    }
    if cautions(&text, sentence) {
        return Some(Kind::Caution);
    }
    if advises(&text) {
        return Some(Kind::Advice);
    }
    if closing::says_passing(sentence) || counts_passing(&text) || closing::is_older(&text) {
        return Some(Kind::Tests);
    }
    if leaves(&text, sentence) {
        return Some(Kind::Undone);
    }
    if explains(&text) && !words::is_item(paragraph) || names_cause(&text) {
        return Some(Kind::Cause);
    }
    delivers(&text).then_some(Kind::Delivery)
}

/// A label in front of a remark: `Note:`, `**Breaking change:**`, `注意:`.
fn label<'a>(sentence: &'a str, text: &'a Text) -> Option<&'a str> {
    let end = text.0.find([':', '：', '—'])?;
    (text.0[..end].chars().count() <= 44 && !sentence.starts_with("http")).then(|| &text.0[..end])
}

fn cautions(text: &Text, sentence: &str) -> bool {
    // `However, ...`: what the sentence before it does not hold for.
    if [
        "however,",
        "but ",
        "the catch",
        "one catch",
        "ただし",
        "ただ、",
    ]
    .iter()
    .any(|start| text.0.trim_start().starts_with(start))
    {
        return true;
    }
    let labelled = label(sentence, text).is_some_and(|label| {
        let label = Text(format!("{label} "));
        label.any(&[
            "note",
            "caution",
            "warning",
            "caveat",
            "caveats",
            "heads-up",
            "heads up",
            "important",
            "breaking change",
            "breaking",
            "be aware",
            "aware of",
            "known issue",
            "known limitation",
            "limitation",
            "risk",
            "watch out",
            "注意",
            "警告",
            "懸念",
            "重要",
            "リスク",
            "制約",
            "既知の問題",
            "気になる点",
        ]) && !label.any(&["i", "we", "it"])
    });
    labelled
        || text.any(&[
            "be aware",
            "breaking change",
            "data loss",
            "may be lost",
            "might be lost",
            "will break",
            "may break",
            "could break",
            "破壊的",
            "失われる",
            "壊れる可能性",
            "注意が必要",
            "ご注意",
            "気をつけてください",
            "注意してください",
        ]) && !text.any(&[
            "no breaking",
            "not a breaking",
            "avoid",
            "avoids",
            "ありません",
        ])
}

impl Kind {
    /// What a heading says about the parts below it.
    fn of_section(heading: &str) -> Option<Self> {
        let text = Text::of(heading);
        let kinds: [(Self, &[&str]); 5] = [
            (
                Self::Undone,
                &[
                    "not included",
                    "not done",
                    "left out",
                    "out of scope",
                    "not covered",
                    "remaining",
                    "still open",
                    "still to do",
                    "todo",
                    "not changed",
                    "not tested",
                    "skipped",
                    "未対応",
                    "未実装",
                    "未確認",
                    "残っている",
                    "残り",
                    "残件",
                    "やっていない",
                    "対象外",
                    "できていないこと",
                    "できていない",
                    "未検証",
                    "変えていない",
                ],
            ),
            (
                Self::Todo,
                &[
                    "what you need to do",
                    "for you to do",
                    "your part",
                    "action needed",
                    "action required",
                    "before you merge",
                    "before merging",
                    "お願いしたいこと",
                    "やっていただきたい",
                    "対応が必要",
                ],
            ),
            (
                Self::Caution,
                &[
                    "note",
                    "notes",
                    "caveat",
                    "caveats",
                    "warning",
                    "warnings",
                    "known issues",
                    "known issue",
                    "limitations",
                    "limitation",
                    "risks",
                    "breaking changes",
                    "breaking change",
                    "watch out",
                    "to know",
                    "worth knowing",
                    "keep in mind",
                    "気をつけること",
                    "found",
                    "findings",
                    "issues",
                    "problems",
                    "気になった点",
                    "気になる点",
                    "気づいた点",
                    "指摘",
                    "be aware of",
                    "to be aware of",
                    "注意",
                    "注意点",
                    "制約",
                    "既知の問題",
                    "リスク",
                    "懸念",
                ],
            ),
            (
                Self::Advice,
                &[
                    "recommendation",
                    "my recommendation",
                    "推奨",
                    "おすすめ",
                    "お勧め",
                ],
            ),
            (
                Self::Own,
                &[
                    "choices i made",
                    "decisions i made",
                    "assumptions",
                    "assumptions i made",
                    "my choices",
                    "design decisions",
                    "judgment calls",
                    "judgement calls",
                    "自分で決めた",
                    "判断した点",
                    "前提",
                ],
            ),
        ];
        let found = kinds.iter().find(|(_, words)| text.any(words));
        found.map(|(kind, _)| *kind)
    }
}

/// What only a person can do: `差し替えをお願いします`, `you'll need to log in`.
fn leaves_work(text: &Text) -> bool {
    text.any(&[
        "you'll need to",
        "you will need to",
        "you need to",
        "you'll have to",
        "you have to",
        "you still need to",
        "make sure to",
        "make sure you",
        "remember to",
        "don't forget to",
        "please check",
        "please run",
        "please set",
        "please add",
        "please review",
        "please restart",
        "をお願いします",
        "してください",
        "しておいてください",
        "してもらう必要",
        "していただく必要",
    ]) && !text.any(&[
        "if you",
        "if it",
        "if the",
        "when you",
        "あれば",
        "場合",
        "なら",
        "ときは",
        "たら",
        "no longer",
        "don't need",
    ])
}

fn advises(text: &Text) -> bool {
    if text.prefers() {
        return true;
    }
    text.any(&[
        "recommend",
        "my recommendation",
        "recommendation is",
        "recommended option",
        "i'd go with",
        "i would go with",
        "i'd pick",
        "i'd choose",
        "i suggest",
        "my suggestion",
        "i lean",
        "my pick",
        "推奨",
        "おすすめ",
        "お勧め",
        "お薦め",
        "ほうがよいです",
        "ほうが良いです",
        "ほうがいいです",
        "方がよいです",
        "方が良いです",
        "方がいいです",
        "がよいと思います",
        "が良いと思います",
        "がいいと思います",
    ]) && !text.any(&[
        "don't recommend",
        "not recommend",
        "as recommended",
        "推奨しません",
    ])
}

impl Text {
    /// `I'd start with the first`, but not `I'd like to`.
    fn prefers(&self) -> bool {
        ["i'd ", "i would "].iter().any(|start| {
            self.0.match_indices(start).any(|(at, _)| {
                let before = self.0[..at].trim_end();
                let whole = before.is_empty() || before.ends_with([',', ';', ':', '.']);
                let rest = &self.0[at + start.len()..];
                let verb = rest.split(' ').next().unwrap_or_default();
                let wishes = [
                    "like",
                    "love",
                    "need",
                    "be",
                    "have",
                    "appreciate",
                    "say",
                    "expect",
                    "not",
                    "rather",
                    "guess",
                    "assume",
                    "call",
                    "add",
                ];
                whole && !wishes.contains(&verb)
            })
        })
    }
}

/// `python3 -m pytest -q で 9 件すべて通過`, `12 passed`.
fn counts_passing(text: &Text) -> bool {
    let text = &Text(text.0.replace("0 failed", "").replace("no failures", ""));
    let number = text.0.contains(|c: char| c.is_ascii_digit());
    number
        && text.any(&["test", "tests", "suite", "pytest", "テスト"])
        && text.any(&[
            "pass", "passes", "passed", "passing", "green", "通過", "成功", "通り",
        ])
        && !text.any(&[
            "fail",
            "fails",
            "failed",
            "should",
            "would",
            "until",
            "失敗",
            "ません",
        ])
}

/// What a person calls work, for a sentence that says that it was not done.
const WORK: [&str; 34] = [
    "run",
    "test",
    "tested",
    "commit",
    "committed",
    "push",
    "pushed",
    "merge",
    "merged",
    "change",
    "changed",
    "touch",
    "touched",
    "implement",
    "implemented",
    "deploy",
    "deployed",
    "publish",
    "published",
    "edit",
    "edited",
    "modify",
    "modified",
    "delete",
    "deleted",
    "remove",
    "removed",
    "verify",
    "verified",
    "check",
    "checked",
    "applied",
    "start",
    "started",
];

/// What was left alone: `I haven't changed anything`, `まだ何も実装していません`.
fn leaves(text: &Text, sentence: &str) -> bool {
    if text.any(&["if", "when", "unless", "used to", "because it"]) {
        return false;
    }
    let mine = text.any(&[
        "i haven't",
        "i have not",
        "i didn't",
        "i did not",
        "i couldn't",
        "i could not",
        "i can't",
        "we haven't",
        "we didn't",
        "nothing has been",
        "nothing was",
        "nothing is",
        "no files were",
        "no code was",
        "no changes were",
        "not been",
        "hasn't been",
        "haven't been",
        "wasn't",
        "weren't",
        "is not yet",
        "isn't yet",
        "are not yet",
        "aren't yet",
        "not yet",
        "left uncommitted",
        "still uncommitted",
        "left unchanged",
        "left untouched",
    ]);
    let left = [
        "uncommitted",
        "untouched",
        "changed nothing",
        "touched nothing",
        "i left",
        "no pr yet",
        "hasn't finished",
        "not finished yet",
        "is still running",
        "are still running",
        "no pull request yet",
        "not pushed",
        "not merged",
    ];
    if mine && text.any(&WORK) || text.any(&left) {
        return true;
    }
    let work = [
        "コミット",
        "プッシュ",
        "push",
        "マージ",
        "実装",
        "変更",
        "変えて",
        "実行",
        "テスト",
        "デプロイ",
        "公開",
        "適用",
        "反映",
        "削除",
        "確認",
        "検証",
        "着手",
        "手を付け",
        "触って",
    ];
    let end = sentence.trim_end_matches(['。', '*', ' ', '）', ')']);
    let not = [
        "ていません",
        "ていない",
        "ませんでした",
        "ておりません",
        "ないままです",
    ];
    not.iter().any(|not| end.ends_with(not)) && work.iter().any(|work| sentence.contains(work))
}

fn explains(text: &Text) -> bool {
    text.any(&["because", "due to", "ため", "原因"])
        && text.any(&[
            "failed",
            "fails",
            "stopped",
            "crashed",
            "died",
            "blocked",
            "止まり",
            "停止し",
            "失敗し",
            "終了して",
            "落ち",
        ])
}

fn names_cause(text: &Text) -> bool {
    text.any(&[
        "root cause",
        "the cause",
        "caused by",
        "the reason",
        "原因:",
        "原因は",
        "原因：",
        "理由:",
        "理由は",
    ])
}

/// Where the work is: on a branch, pushed or not.
fn delivers(text: &Text) -> bool {
    text.any(&["branch", "ブランチ", "pushed to"])
        && text.any(&[
            "main",
            "master",
            "pushed",
            "committed",
            "commit",
            "commits",
            "merged",
            "on `",
            "コミット",
            "プッシュ",
            "push",
            "切って",
            "マージ",
        ])
}

#[cfg(test)]
#[path = "digest_tests.rs"]
mod tests;
