//! The closing words of an agent that a reader asks for in the morning.
//!
//! The first sentence tells what was done, and often only that it is done. What
//! matters stands further down: what changes for others, what was left alone, which
//! way is recommended, why it stopped, what was found on the way. Such a sentence is
//! told by its form or by the heading above it, and comes first; then the others, as
//! far as there is room. All stand in the agent's own words and in their order, and
//! how many points were left out is said.

use super::{
    asking::{self, unmarked},
    closing::{self, Text},
    words,
};
use unicode_width::UnicodeWidthStr;

/// Columns that the closing words of one task may take, fewer beside a question, and
/// statements.
const ROOM: usize = 720;
const ROOM_BESIDE: usize = 480;
const MOST: usize = 8;
/// A heading or a remark of fewer letters needs the sentence behind it.
const SHORT: usize = 48;
/// A line of more columns is no heading, and with a colon at its end none of more
/// than these.
const HEADING: usize = 48;
const LONG_HEADING: usize = 110;
/// The same of an item above other items.
const LABEL: usize = 16;

/// What a sentence is good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Kind {
    /// What is left for the reader to do.
    Todo,
    /// What the reader has to know before using the work.
    Caution,
    /// The way that the agent recommends.
    Advice,
    /// What the agent did not do, or left as it was, or what still fails.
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

/// How many sentences of each kind come before all others, the most wanted kind
/// first.
const WANTED: [(Kind, usize); 8] = [
    (Kind::Todo, 1),
    (Kind::Caution, 2),
    (Kind::Advice, 2),
    (Kind::Cause, 1),
    (Kind::Undone, 2),
    (Kind::Tests, 1),
    (Kind::Delivery, 1),
    (Kind::Own, 1),
];

/// The closing words that are told, and how many points were left out.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Digest {
    pub said: Vec<String>,
    pub left: usize,
}

/// One point: a sentence, or the first one of an item with the heading above it.
struct Unit {
    paragraph: usize,
    /// Its bytes in all paragraphs, one behind the other.
    from: usize,
    to: usize,
    kind: Option<Kind>,
    item: bool,
    /// It begins with a heading of its own.
    headed: bool,
    chosen: bool,
}

/// `known` are quoted already; `tests` tells that a run speaks for the tests, and
/// `headless` that the first rows of the message are not there.
pub(super) fn digest(closing: &[String], known: &[&str], tests: bool, headless: bool) -> Digest {
    let whole = closing.join(" ");
    let (mut units, empty) = units(closing);
    let mut first = true;
    units.retain(|unit| {
        let text = words::passage(&whole[unit.from..unit.to]);
        let is_first = std::mem::take(&mut first);
        let told = tests && unit.kind == Some(Kind::Tests) && !is_first;
        !(known.iter().any(|one| overlap(one, &text)) || told)
    });
    let length = |unit: &Unit| whole[unit.from..unit.to].width().min(words::PASSAGE);
    let mut room = if known.is_empty() { ROOM } else { ROOM_BESIDE };
    let mut choose = |unit: &mut Unit, always: bool| -> bool {
        let length = length(unit);
        if !unit.chosen && (always && room > 0 || length <= room) {
            unit.chosen = true;
            room = room.saturating_sub(length);
            return true;
        }
        false
    };
    // A sentence from the middle is no beginning.
    if let Some(first) = units.first_mut().filter(|_| !headless) {
        choose(first, true);
    }
    for (kind, most) in WANTED {
        let of = units.iter_mut().filter(|unit| unit.kind == Some(kind));
        for unit in of.filter(|unit| !unit.chosen).take(most) {
            choose(unit, true);
        }
    }
    if let Some(way) = named_way(closing, &whole, &units) {
        choose(&mut units[way], true);
    }
    // Takes as many of the others as there is room for, and tells whether all fit.
    let mut rest = |units: &mut Vec<Unit>, classified: bool| -> bool {
        let mut all = true;
        let of = units
            .iter_mut()
            .filter(|unit| unit.kind.is_some() == classified);
        for unit in of.filter(|unit| !unit.chosen) {
            all &= choose(unit, false);
        }
        all
    };
    rest(&mut units, true);
    // Beside a question, or without its beginning, a part of a long explanation says
    // little: all of it or nothing.
    let before: Vec<bool> = units.iter().map(|unit| unit.chosen).collect();
    let all = rest(&mut units, false);
    if headless || !all && !known.is_empty() {
        for (unit, before) in units.iter_mut().zip(before) {
            unit.chosen = before;
        }
    }
    let mut said = statements(&whole, &units);
    while said.len() > MOST {
        // The first sentence and those with a meaning of their own stay.
        let plain = units
            .iter()
            .skip(1)
            .rposition(|unit| unit.chosen && unit.kind.is_none());
        let last = || units.iter().rposition(|unit| unit.chosen);
        let Some(at) = plain.map(|at| at + 1).or_else(last) else {
            break;
        };
        units[at].chosen = false;
        said = statements(&whole, &units);
    }
    let left = units.iter().filter(|unit| !unit.chosen).count();
    if said.is_empty() {
        // `Done.` is better than nothing.
        said.extend(empty.filter(|one| !known.contains(&one.as_str())));
    }
    Digest { said, left }
}

/// The chosen points as statements: those that stand next to each other are one.
fn statements(whole: &str, units: &[Unit]) -> Vec<String> {
    let mut said: Vec<String> = Vec::new();
    let mut last: Option<(usize, usize, &Unit)> = None;
    for (at, unit) in units.iter().enumerate().filter(|(_, unit)| unit.chosen) {
        let joined = last.filter(|(before, from, last)| {
            before + 1 == at
                && !unit.headed
                && (last.paragraph == unit.paragraph || last.item && unit.item)
                && whole[*from..unit.to].chars().count() <= words::PASSAGE
        });
        let from = joined.map_or(unit.from, |(_, from, _)| from);
        if joined.is_some() {
            said.pop();
        }
        said.push(words::passage(words::without_dash(&whole[from..unit.to])));
        last = Some((at, from, unit));
    }
    said
}

/// The points of a message, and the first words that only lead to others.
fn units(closing: &[String]) -> (Vec<Unit>, Option<String>) {
    let mut units: Vec<Unit> = Vec::new();
    let mut empty = None;
    // A heading such as `Not included`: where it begins, and what it says of the
    // points below it.
    let mut head: Option<usize> = None;
    let mut section: Option<Kind> = None;
    let mut start = 0;
    for (at, paragraph) in closing.iter().enumerate() {
        let begin = start;
        start += paragraph.len() + 1;
        // `- Pros` above an item of its own.
        let above = closing.get(at + 1).is_some_and(|next| words::is_item(next))
            && heading(words::without_dash(paragraph)).is_some_and(|text| text.width() <= LABEL);
        let text = heading(paragraph).or_else(|| above.then_some(""));
        if let Some(text) = text.filter(|_| at + 1 < closing.len()) {
            section = Kind::of_section(text);
            // `Here is what changed:` says nothing about what follows.
            head = (section.is_some() || above || !is_empty(paragraph)).then_some(begin);
            continue;
        }
        let item = words::is_item(paragraph);
        if !item && head.is_none() {
            section = None;
        }
        // The number of an item is no sentence, and stays with the first one.
        let label = words::choice(paragraph).map_or(paragraph.as_str(), |(_, label)| label);
        let mut sentences = words::sentences(label).peekable();
        let mut first = true;
        let mut from = paragraph.len() - label.len();
        while let Some(sentence) = sentences.next() {
            from += paragraph[from..].find(sentence).unwrap_or_default();
            let mut to = from + sentence.len();
            let own = kind(sentence, paragraph);
            let is_first = std::mem::take(&mut first);
            let kind = own.or(section.filter(|_| is_first));
            let headed = head.take().filter(|_| own.is_none());
            let leads = is_empty(sentence) && headed.is_none() && own.is_none();
            if words::is_question(sentence) || leads && !item {
                empty = empty.or_else(|| leads.then(|| words::passage(sentence)));
                from = to;
                continue;
            }
            // `My recommendation: C.` says too little by itself.
            let remark = matches!(
                own,
                Some(Kind::Todo | Kind::Caution | Kind::Advice | Kind::Cause)
            );
            if remark
                && sentence.chars().count() <= SHORT
                && let Some(next) = sentences.next_if(|next| !words::is_question(next))
            {
                to += paragraph[to..].find(next).unwrap_or_default() + next.len();
            }
            let from_start = if is_first { begin } else { begin + from };
            units.push(Unit {
                paragraph: at,
                headed: headed.is_some(),
                from: headed.unwrap_or(from_start),
                to: begin + to,
                kind,
                item,
                chosen: false,
            });
            from = to;
        }
        head = None;
    }
    (units, empty)
}

/// Whether one holds the other: the same words are not said twice. A word or two
/// are in many sentences.
fn overlap(one: &str, other: &str) -> bool {
    let long = one.width().min(other.width()) >= 12;
    one == other || long && (one.contains(other) || other.contains(one))
}

/// A short row without an end, such as `What changed`, `**Not included:**` or
/// `現状`.
fn heading(paragraph: &str) -> Option<&str> {
    let text = unmarked(paragraph).trim_end_matches(['*', '_', ' ', '`', ':', '：']);
    let announces = paragraph
        .trim_end_matches(['*', '_', ' ', '`'])
        .ends_with([':', '：']);
    let most = if announces { LONG_HEADING } else { HEADING };
    let heads = !words::is_item(paragraph)
        && text.width() <= most
        && (announces || !text.ends_with(['.', '。', '!', '！', '?', '？', ')', '）']))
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

/// `Option C` or `1` in a recommendation: the point that says what that is.
fn named_way(closing: &[String], whole: &str, units: &[Unit]) -> Option<usize> {
    let advice = units.iter().find(|unit| unit.kind == Some(Kind::Advice))?;
    let sentence = &whole[advice.from..advice.to];
    let lower = closing::lowered(sentence);
    let names = |name: &str| {
        let at = lower.find(name)?;
        let after = lower[at + name.len()..].chars().next();
        let ends = after.is_none_or(|c| !c.is_ascii_alphanumeric());
        ends.then_some(at)
    };
    let above = &closing[..advice.paragraph];
    let named = above.iter().enumerate().filter_map(|(index, paragraph)| {
        let (way, sign) = asking::way(paragraph)?;
        let at = [
            format!("{way} {sign}"),
            format!("{way}{sign}"),
            format!("{sign}{way}"),
        ]
        .iter()
        .find_map(|name| names(name))?;
        Some((at, index))
    });
    let first = named.min_by_key(|(at, _)| *at).map(|(_, index)| index);
    let way = first.or_else(|| {
        // `I'd start with 1`, `おすすめは1です`, and not `10 minutes` or `1.5`.
        let numbers = above.iter().enumerate();
        let numbers = numbers.filter_map(|(at, one)| Some((words::choice(one)?.0, at)));
        let numbers: Vec<(u32, usize)> = numbers.collect();
        let (_, at) = numbers.iter().find(|(number, _)| {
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
        (numbers.len() > 1).then_some(*at)
    })?;
    units.iter().position(|unit| unit.paragraph == way)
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
    if leaves(&text, sentence) || closing::admission(unmarked(sentence)).is_some() {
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
                    "bug",
                    "bugs",
                    "noticed",
                    "slip",
                    "気になった点",
                    "気になる点",
                    "見つけた",
                    "見つかった",
                    "不具合",
                    "バグ",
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
