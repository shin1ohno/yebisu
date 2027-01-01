//! What the closing words of an agent ask of the reader: decisions that hold
//! the work up, with their choices, and offers to do more.
//!
//! An agent may ask several things at once, and announce them: `Two questions
//! before I make changes:`. It may also ask without a question mark, or end on
//! a bare `どうしますか。` whose matter stands in the sentence before it.

use super::{
    closing::{Text, lowered},
    words,
};
use unicode_width::UnicodeWidthStr;

/// Choices listed with a question.
const MAX_CHOICES: usize = 9;
/// Questions of one message that are shown.
const MAX_QUESTIONS: usize = 3;
/// Paragraphs between the ways and the question which of them it is to be.
const REMARKS: usize = 2;
/// A question of fewer letters says nothing without the words before it.
const BARE: usize = 24;

/// A question to the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Question {
    pub text: String,
    pub choices: Vec<String>,
    pub weight: Weight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Weight {
    /// More work is offered; nothing waits for the answer.
    Offer,
    /// `Shall I ...?`: an offer after a result, a question without one.
    Soft,
    /// The work cannot go on, or is not delivered, without an answer.
    Decision,
}

/// A sentence that asks, and where it stands.
struct Asked<'a> {
    weight: Weight,
    /// The paragraph, and the bytes of the sentence in it.
    at: usize,
    from: usize,
    to: usize,
    sentence: &'a str,
}

/// The questions that the closing words leave open, the first of the heaviest
/// kind first. They need not be the last sentences: the choices, or `I will
/// wait`, often follow them.
pub(super) fn questions(closing: &[String]) -> Vec<Question> {
    let mut found: Vec<Asked<'_>> = Vec::new();
    let mut last = None;
    let mut announced = false;
    for (at, paragraph) in closing.iter().enumerate() {
        let mut from = 0;
        for sentence in words::sentences(paragraph) {
            from += paragraph[from..].find(sentence).unwrap_or_default();
            let to = from + sentence.len();
            last = Some((at, from, to, sentence));
            if answers(sentence) {
                // `Open question: ...? I kept it for now.` is still one.
                let open = |one: &Asked<'_>| lowered(one.sentence).contains("open question");
                found.pop_if(|one| (one.at == at || one.at + 1 == at) && !open(one));
            }
            let asks = words::is_question(sentence);
            let weight = match weigh(sentence) {
                // `1. Should it ...? 2. What about ...?` under its heading.
                None | Some(Weight::Soft) if announced && asks => Some(Weight::Decision),
                weight => weight,
            };
            if let Some(weight) = weight {
                found.push(Asked {
                    weight,
                    at,
                    from,
                    to,
                    sentence,
                });
            }
            announced |= !asks && announces(sentence);
            from = to;
        }
    }
    let Some(heaviest) = found.iter().map(|one| one.weight).max() else {
        // Any other question counts only as the last word.
        let last = last.filter(|(.., sentence)| words::is_question(sentence));
        return last
            .map(|(at, from, to, _)| Question {
                text: in_context(&closing[at], from, to),
                choices: Vec::new(),
                weight: Weight::Soft,
            })
            .into_iter()
            .collect();
    };
    found.retain(|one| one.weight == heaviest);
    if heaviest != Weight::Decision {
        found.drain(..found.len() - 1);
    }
    // `I will wait for your answer` is not what it waits for.
    if found.iter().any(|one| words::is_question(one.sentence)) {
        found.retain(|one| words::is_question(one.sentence) || says_what(one.sentence));
    }
    // `どうしますか。` adds nothing to a sentence that says what is to be decided.
    if found.iter().any(|one| !is_bare(one.sentence)) {
        let full: Vec<usize> = found
            .iter()
            .filter(|one| !is_bare(one.sentence))
            .map(|one| one.at)
            .collect();
        found.retain(|one| !is_bare(one.sentence) || !full.contains(&one.at));
    }
    found.truncate(MAX_QUESTIONS);
    let mut before = None;
    found
        .iter()
        .map(|one| {
            // A list belongs to the question next to it, not to every later one.
            let first = before.replace(one.at) != Some(one.at);
            Question {
                text: in_context(&closing[one.at], one.from, one.to),
                choices: choices(closing, one.at, one.sentence, first),
                weight: one.weight,
            }
        })
        .collect()
}

/// The sentence, with the one before it when it says nothing alone. What is
/// returned stands on the screen as it is.
fn in_context(paragraph: &str, from: usize, to: usize) -> String {
    let sentence = &paragraph[from..to];
    if (is_bare(sentence) || leans(sentence))
        && let Some(before) = words::sentences(&paragraph[..from]).last()
        // `Fixed.` explains nothing.
        && before.width() >= 12
        && let Some(start) = paragraph[..from].rfind(before)
        && paragraph[start..to].chars().count() <= words::QUOTE
    {
        return words::quote(words::without_dash(&paragraph[start..to]));
    }
    words::quote(words::without_dash(sentence))
}

/// `How should I proceed?`: a question whose matter is somewhere else.
fn is_bare(sentence: &str) -> bool {
    let text = Text::of(sentence);
    sentence.chars().count() <= BARE
        && !text.any(&["which", "どちら", "どれ", "どの"])
        && text.any(&[
            "how should i proceed",
            "should i proceed",
            "shall i proceed",
            "ok to proceed",
            "should i go ahead",
            "shall i go ahead",
            "should i continue",
            "shall i continue",
            "what should i do",
            "what do you think",
            "what do you prefer",
            "how do you want it",
            "is that ok",
            "is that okay",
            "どうしますか",
            "どうしましょうか",
            "どうされますか",
            "いかがしますか",
            "いかがしましょうか",
            "いかがでしょうか",
            "いかがですか",
            "進めてよいですか",
            "進めていいですか",
            "進めますか",
            "よろしいですか",
            "よろしいでしょうか",
        ])
}

/// `I'd rather you decide when to do that.`: a short question about what the
/// sentence before it says.
fn leans(sentence: &str) -> bool {
    sentence.chars().count() <= 2 * BARE
        && Text::of(sentence).any(&[
            "that",
            "this",
            "it",
            "them",
            "those",
            "these",
            "それ",
            "これ",
            "この件",
            "その",
        ])
}

/// Whether a request names its matter: `判断が必要なこと: 残りを流し直すか`.
fn says_what(sentence: &str) -> bool {
    let split = sentence.split_once([':', '：']);
    split.is_some_and(|(_, what)| what.trim().chars().count() >= 8)
        || lowered(sentence).contains("かは")
        || Text::of(sentence).any(&["whether", "which"])
}

/// A heading that says that questions follow.
fn announces(sentence: &str) -> bool {
    let text = Text::of(sentence);
    let end = sentence.trim_end_matches(['*', '_', ' ', '#']);
    let heads = end.ends_with([':', '：']) || !end.ends_with(['.', '。', '!', '！']);
    let english = text.any(&["question", "questions", "decisions", "to decide"])
        && !text.any(&["no", "answered", "answers"]);
    let japanese = text.any(&[
        "質問",
        "確認したいこと",
        "確認したい点",
        "決めてほしい",
        "判断が必要",
    ]);
    heads && (english || japanese)
}

/// The list right below a question, the options that the message compared, or
/// the list right above a question that asks which. A long list is a report,
/// not a choice.
fn choices(closing: &[String], at: usize, question: &str, first: bool) -> Vec<String> {
    let items = |from: &mut dyn Iterator<Item = &String>| -> Option<Vec<String>> {
        let all: Vec<&String> = from
            .take_while(|paragraph| words::is_item(paragraph))
            .take(MAX_CHOICES + 1)
            .collect();
        // More questions are no answers to this one.
        let asks = |one: &&String| words::sentences(one).any(words::is_question);
        let some = (2..=MAX_CHOICES).contains(&all.len()) && !all.iter().any(asks);
        some.then(|| all.into_iter().map(|one| label(one)).collect())
    };
    if words::is_item(&closing[at]) {
        return Vec::new();
    }
    if let Some(below) = items(&mut closing[at + 1..].iter()) {
        return below;
    }
    let which = Text::of(question).any(&["which", "どちら", "どれ", "どの"]);
    if !which || !first {
        return Vec::new();
    }
    let named = options(closing, question);
    if !named.is_empty() {
        return named;
    }
    // `1. ... 2. ...` are ways also where a remark stands between them and the
    // question.
    let numbered = |from: &usize| {
        let last = closing[..*from].last();
        last.is_some_and(|last| words::choice(last).is_some())
    };
    let near = (at.saturating_sub(REMARKS)..=at).rev();
    let from = near.into_iter().find(numbered).unwrap_or(at);
    let above = items(&mut closing[..from].iter().rev());
    above.map_or_else(Vec::new, |mut above| {
        above.reverse();
        above
    })
}

fn label(paragraph: &str) -> String {
    let label = match words::choice(paragraph) {
        Some((_, label)) => label,
        None => paragraph.trim_start_matches(['-', '*', ' ']),
    };
    words::name(label)
}

/// What agents call the ways that they compare.
const WAYS: [&str; 15] = [
    "option",
    "plan",
    "design",
    "approach",
    "alternative",
    "variant",
    "案",
    "方法",
    "方式",
    "方針",
    "設計",
    "プラン",
    "パターン",
    "選択肢",
    "オプション",
];

/// The headings `Option A: ...`, `案 2: ...` of the ways that were compared: of
/// the kind that the question names, when it names one.
fn options(closing: &[String], question: &str) -> Vec<String> {
    let asked = lowered(question);
    let known: Vec<(&str, String, String)> = closing
        .iter()
        .filter_map(|paragraph| {
            let (way, sign) = way(paragraph)?;
            Some((way, sign, words::name(unmarked(paragraph))))
        })
        .collect();
    let of = |wanted: &str| -> Vec<String> {
        let mut signs: Vec<&str> = Vec::new();
        let mut all = Vec::new();
        for (way, sign, text) in &known {
            if *way == wanted && !signs.contains(&sign.as_str()) {
                signs.push(sign);
                all.push(text.clone());
            }
        }
        all
    };
    let all = WAYS
        .iter()
        .filter(|way| asked.contains(**way))
        .chain(&WAYS)
        .map(|way| of(way))
        .find(|all| (2..=MAX_CHOICES).contains(&all.len()));
    // `Which package ...?` is not about the designs above it.
    let other = ["どの", "which "].iter().any(|which| {
        asked.split(which).nth(1).is_some_and(|rest| {
            let next = rest.trim_start();
            let one = [
                "one", "way", "do", "would", "should", "is", "of", "を", "が", "で",
            ];
            !WAYS.iter().chain(&one).any(|word| next.starts_with(word))
        })
    });
    all.filter(|_| !other).unwrap_or_default()
}

/// The heading of a way that is compared, by its kind and its sign: `案 1: ...`,
/// `Option B — ...`.
pub(super) fn way(paragraph: &str) -> Option<(&'static str, String)> {
    let text = lowered(unmarked(paragraph));
    WAYS.iter().find_map(|way| {
        let (sign, rest) = match text.strip_prefix(way) {
            Some(rest) => sign(rest.trim_start())?,
            // `A案: ...`
            None => {
                let (sign, rest) = sign(&text)?;
                (sign, rest.strip_prefix(way)?)
            }
        };
        let rest = rest.trim_start_matches([' ', '*', '_']);
        rest.starts_with([':', '：', '—', '–', '-', '(', '（', '.', '、'])
            .then_some((*way, sign))
    })
}

/// `1`, `b`, `②` at the start, and what follows.
fn sign(text: &str) -> Option<(String, &str)> {
    let mut chars = text.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    let ends = !rest.starts_with(|c: char| c.is_ascii_alphanumeric());
    (ends && (first.is_ascii_alphanumeric() || ('①'..='⑳').contains(&first)))
        .then(|| (first.to_string(), rest))
}

/// A paragraph without the marks of a heading or of an item in front of it.
pub(super) fn unmarked(paragraph: &str) -> &str {
    let text = match words::choice(paragraph) {
        Some((_, label)) => label,
        None => paragraph,
    };
    text.trim_start_matches(['#', '-', '*', '_', '>', ' '])
}

/// Whether a sentence asks the reader to decide something.
pub(super) fn asks_for_a_decision(sentence: &str) -> bool {
    weigh(sentence) == Some(Weight::Decision)
}

/// Words that deliver work, or cannot be taken back.
const DELIVERY: [&str; 30] = [
    "push",
    "merge",
    "deploy",
    "publish",
    "release",
    "pull request",
    "pr",
    "delete",
    "remove",
    "drop",
    "commit",
    "ship",
    "overwrite",
    "rebase",
    "force",
    "roll back",
    "revert",
    "マージ",
    "プッシュ",
    "公開",
    "デプロイ",
    "リリース",
    "削除",
    "消し",
    "コミット",
    "反映",
    "適用",
    "本番",
    "上書き",
    "進め",
];

fn weigh(sentence: &str) -> Option<Weight> {
    let text = Text::of(sentence);
    if !words::is_question(sentence) {
        return requests(&text).then_some(Weight::Decision);
    }
    if text.any(&[
        "anything else",
        "something else",
        "what next",
        "should i do next",
        "like me to do next",
        "work on next",
        "他に",
        "ほかに",
    ]) {
        return Some(Weight::Offer);
    }
    let asks_me = text.any(&[
        "should i",
        "should we",
        "shall i",
        "shall we",
        "may i",
        "can i",
        "could i",
        "do you",
        "would you",
        "are you ok",
        "want me",
        "like me",
        "is it ok",
        "is that ok",
        "ok to",
        "okay to",
        "do we",
        "or should",
        "am i",
        "よろしい",
        "よい",
        "良い",
        "いい",
        "ますか",
        "ですか",
        "でしょうか",
        "ましょうか",
        "ませんか",
        "どちら",
        "どれ",
        "どの",
        "どう",
    ]);
    if text.any(&["which", "whether", "どちら", "どれ", "どの"]) || text.leaves_a_choice() {
        return Some(Weight::Decision);
    }
    if !asks_me {
        return None;
    }
    if text.any(&DELIVERY) {
        return Some(Weight::Decision);
    }
    let more = text.any(&[
        "also",
        "next",
        "too",
        "as well",
        "another",
        "follow-up",
        "in addition",
        "while i'm at it",
        "次に",
        "続けて",
        "ついでに",
        "さらに",
        "あわせて",
        "併せて",
    ]);
    if more {
        return Some(Weight::Offer);
    }
    let soft = text.any(&[
        "do you want me to",
        "would you like me to",
        "want me to",
        "like me to",
        "shall i",
        "ましょうか",
    ]);
    Some(if soft { Weight::Soft } else { Weight::Decision })
}

impl Text {
    /// `Should tags be lowercased?`, `Does it keep the log, or start a new one?`:
    /// it asks how something is to be, whoever does it.
    fn leaves_a_choice(&self) -> bool {
        // `Open question: should ...?`
        let words = self.0.rsplit(": ").next().unwrap_or_default();
        let words = words.trim_start_matches([' ', '*', '_', '"', '`']);
        let first = words.split(' ').next().unwrap_or_default();
        let asks = matches!(
            first,
            "do" | "does" | "is" | "are" | "would" | "can" | "could" | "will" | "must" | "shall"
        );
        // `Would you like me to do this or that?` is an offer.
        first == "should" || asks && self.any(&["or"]) && !self.any(&["me to"])
    }
}

/// Requests for a decision without a question mark.
fn requests(text: &Text) -> bool {
    // `Let me know if you want me to merge it`: it is not delivered until then.
    if text.any(&["let me know if", "tell me if"])
        && text.any(&["me to", "it merged", "it pushed"])
        && text.any(&DELIVERY)
    {
        return true;
    }
    // `Let me know if you want more` waits for nothing.
    if text.any(&[
        "let me know if",
        "tell me if",
        "if you want",
        "if you'd like",
        "あれば",
        "ありましたら",
        "必要なら",
        "場合は",
        "でしたら",
        "たらお知らせ",
        "たら教えて",
        "判断が必要なことはありません",
        "判断が必要な点はありません",
        "no decision",
    ]) {
        return false;
    }
    text.any(&[
        "let me know which",
        "let me know whether",
        "let me know how you",
        "let me know what you",
        "let me know when to",
        "tell me which",
        "tell me whether",
        "please confirm",
        "please decide",
        "please choose",
        "please pick",
        "please approve",
        "need your decision",
        "i need to know",
        "i need you to decide",
        "rather you decide",
        "for you to decide",
        "waiting on you",
        "waiting on your",
        "need your approval",
        "need your input",
        "need your answer",
        "need your confirmation",
        "need a decision from you",
        "needs your decision",
        "needs your approval",
        "decision needed",
        "your call",
        "up to you",
        "you need to decide",
        "you have to decide",
        "waiting for your",
        "wait for your",
        "awaiting your",
        "選んでください",
        "お選びください",
        "決めてください",
        "教えてください",
        "教えてもらえれば",
        "教えていただければ",
        "once you tell me",
        "once you confirm",
        "once you decide",
        "as soon as you tell me",
        "as soon as you confirm",
        "お知らせください",
        "お聞かせください",
        "判断が必要",
        "決めていただ",
        "判断していただ",
        "ご判断をお願い",
        "指示してください",
        "ご指示ください",
        "ご判断ください",
        "判断をお願い",
        "承認をお願い",
        "指示をお願い",
        "回答をお願い",
        "返事をお待ち",
        "指示をお待ち",
        "判断をお待ち",
        "承認をお待ち",
    ])
}

/// Whether a sentence answers the question before it itself.
fn answers(sentence: &str) -> bool {
    let lower = lowered(sentence);
    [
        "yes,",
        "yes:",
        "yes.",
        "no,",
        "no:",
        "no.",
        "i went with",
        "i left",
        "i used",
        "i chose",
        "i picked",
        "i decided",
        "i kept",
        "はい、",
        "いいえ、",
    ]
    .iter()
    .any(|start| lower.starts_with(start))
        || ["ことにしました", "を選びました", "で進めました"]
            .iter()
            .any(|words| lower.contains(words))
}

#[cfg(test)]
#[path = "asking_tests.rs"]
mod tests;
