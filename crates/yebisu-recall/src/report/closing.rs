//! What the closing words of an agent mean for the reader: a question that
//! holds the work up, an offer to do more, the admission that something is not
//! done, or the claim to have made a commit.
//!
//! Every rule is about whole forms of a sentence, in English and in Japanese,
//! never about a word alone: `the tests that were still failing` are fixed, and
//! `まだ失敗していた` is past.

use super::words;

/// Choices listed with a question.
const MAX_CHOICES: usize = 9;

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

/// What an agent says is not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admission {
    /// Tests or a build fail. A later run on the screen knows better.
    Tests,
    Work,
}

/// The question that the closing words leave open. It need not be the last
/// sentence: the choices, or `I will wait`, often follow it.
pub(super) fn question(closing: &[String]) -> Option<Question> {
    let mut found: Option<(Weight, usize, &str)> = None;
    let mut last = None;
    for (at, paragraph) in closing.iter().enumerate() {
        for sentence in words::sentences(paragraph) {
            last = Some(sentence);
            if found.is_some() && answers(sentence) {
                found = None;
            }
            // `I will wait for your answer` is not what it waits for.
            let asks = words::is_question(sentence);
            if let Some(weight) = weigh(sentence)
                && found.is_none_or(|(known, ..)| weight > known || asks && weight == known)
            {
                found = Some((weight, at, sentence));
            }
        }
    }
    if let Some((weight, at, sentence)) = found {
        return Some(Question {
            text: words::quote(sentence),
            choices: choices(closing, at, sentence),
            weight,
        });
    }
    // Any other question counts only as the last word.
    let sentence = last.filter(|sentence| words::is_question(sentence))?;
    Some(Question {
        text: words::quote(sentence),
        choices: Vec::new(),
        weight: Weight::Soft,
    })
}

/// The list right below a question, or right above one that asks which. A long
/// list is a report, not a choice.
fn choices(closing: &[String], at: usize, question: &str) -> Vec<String> {
    let items = |from: &mut dyn Iterator<Item = &String>| -> Option<Vec<String>> {
        let all: Vec<String> = from
            .take_while(|paragraph| words::is_item(paragraph))
            .take(MAX_CHOICES + 1)
            .map(|paragraph| {
                let label = match words::choice(paragraph) {
                    Some((_, label)) => label,
                    None => paragraph.trim_start_matches(['-', '*', ' ']),
                };
                words::name(label)
            })
            .collect();
        (2..=MAX_CHOICES).contains(&all.len()).then_some(all)
    };
    if let Some(below) = items(&mut closing[at + 1..].iter()) {
        return below;
    }
    let which = Text::of(question).any(&["which", "どちら", "どれ", "どの"]);
    let above = items(&mut closing[..at].iter().rev()).filter(|_| which);
    above.map_or_else(Vec::new, |mut above| {
        above.reverse();
        above
    })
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
    if text.any(&["which", "whether", "どちら", "どれ", "どの"]) {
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

/// Requests for a decision without a question mark.
fn requests(text: &Text) -> bool {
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
    ]) {
        return false;
    }
    text.any(&[
        "let me know which",
        "let me know whether",
        "let me know how you",
        "tell me which",
        "tell me whether",
        "please confirm",
        "please decide",
        "please choose",
        "please pick",
        "please approve",
        "need your decision",
        "need your approval",
        "need your input",
        "need your answer",
        "need your confirmation",
        "need a decision from you",
        "waiting for your",
        "wait for your",
        "awaiting your",
        "選んでください",
        "お選びください",
        "決めてください",
        "教えてください",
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

/// The first closing words that admit that something is not done.
pub(super) fn not_done(closing: &[String]) -> Option<(Admission, &str)> {
    closing
        .iter()
        .flat_map(|paragraph| words::sentences(paragraph))
        .find_map(|sentence| Some((admission(sentence)?, sentence)))
}

/// Whether the closing words say that the tests pass.
pub(super) fn claims_passing(closing: &[String]) -> bool {
    closing
        .iter()
        .flat_map(|paragraph| words::sentences(paragraph))
        .any(|sentence| {
            let text = Text::of(sentence);
            let about = text.any(&[
                "all",
                "every",
                "everything",
                "both",
                "test",
                "tests",
                "suite",
                "テスト",
                "全",
                "すべて",
            ]);
            let pass = text.any(&[
                "pass",
                "passes",
                "passing",
                "green",
                "succeed",
                "通りました",
                "通ります",
                "通っています",
                "成功しました",
            ]);
            let doubt = text.any(&[
                "not",
                "don't",
                "doesn't",
                "fail",
                "fails",
                "failing",
                "except",
                "but one",
                "should",
                "would",
                "ません",
                "失敗して",
            ]);
            about && pass && !doubt
        })
}

/// A sentence that says that something is not done. The tense and the subject
/// decide: `the test that failed is fixed` admits nothing.
pub(super) fn admission(sentence: &str) -> Option<Admission> {
    if words::is_question(sentence) {
        return None;
    }
    let lower = lowered(sentence);
    japanese(&lower).or_else(|| english(&lower))
}

fn english(lower: &str) -> Option<Admission> {
    let whole = Text::of(lower);
    // Said of a time that is over, or of the rule and not of the state.
    if whole.any(&[
        "no longer",
        "at first",
        "initially",
        "but now",
        "now works",
        "now work",
        "now pass",
        "now passes",
        "used to",
        "until i",
        "before i",
        "before the fix",
        "without the fix",
        "earlier",
    ]) {
        return None;
    }
    if whole.any(&[
        "i am stuck",
        "i'm stuck",
        "got stuck",
        "i gave up",
        "giving up",
        "is unfinished",
        "is incomplete",
        "remains unfinished",
        "remains incomplete",
        "not finished",
        "not completed",
        "not yet done",
        "not done yet",
        "not implemented",
        "not yet implemented",
        "still missing",
        "still to do",
        "still to be done",
    ]) && !whole.any(&["if", "when"])
    {
        return Some(Admission::Work);
    }
    lower
        .split([',', ';', ':', '—', '(', ')'])
        .flat_map(|part| part.split(" but "))
        .flat_map(|part| part.split(" and "))
        .find_map(clause)
}

/// Verbs whose failure means that the task is not done. `Reproduce` or `find`
/// are none: nobody misses a bug that is not there.
const FINISHING: [&str; 27] = [
    "finish",
    "complete",
    "fix",
    "solve",
    "resolve",
    "build",
    "compile",
    "deploy",
    "publish",
    "push",
    "merge",
    "install",
    "update",
    "renew",
    "implement",
    "migrate",
    "upload",
    "release",
    "get",
    "make",
    "start",
    "commit",
    "write",
    "apply",
    "restore",
    "convert",
    "download",
];

fn clause(clause: &str) -> Option<Admission> {
    let words: Vec<&str> = clause
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .collect();
    let has = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    let position = |wanted: &[&str]| words.iter().position(|word| wanted.contains(word));
    if has(&[
        "if",
        "when",
        "whenever",
        "would",
        "should",
        "must",
        "unless",
        "until",
        "once",
        "never",
        "without",
        "before",
        "previously",
    ]) {
        return None;
    }
    let none = has(&["no", "none", "nothing", "neither"]);
    if let Some(at) = position(&["still"]) {
        let next = words.get(at + 1).copied().unwrap_or_default();
        let fails = matches!(
            next,
            "fail"
                | "fails"
                | "failing"
                | "failed"
                | "red"
                | "broken"
                | "crash"
                | "crashes"
                | "breaks"
        );
        let refuses = matches!(
            next,
            "does" | "do" | "doesn't" | "don't" | "won't" | "can't" | "cannot"
        ) && has(&["pass", "build", "compile", "work", "run", "start"]);
        let before = &words[at.saturating_sub(2)..at];
        let past = before
            .iter()
            .any(|word| matches!(*word, "was" | "were" | "had" | "been"))
            || (next == "failed" && before.iter().any(|word| matches!(*word, "that" | "which")));
        if (fails || refuses) && !past && !none {
            return Some(Admission::Tests);
        }
    }
    let negated = has(&["not", "don't", "doesn't", "aren't", "isn't"]);
    if let Some(at) = position(&["test", "tests", "suite", "build", "check", "checks", "ci"])
        && !none
        && !negated
    {
        let rest = &words[at + 1..];
        let fails = |at: usize| match rest.get(at) {
            Some(&("fail" | "fails")) => true,
            Some(&("is" | "are")) => {
                matches!(rest.get(at + 1), Some(&("failing" | "red" | "broken")))
            }
            _ => false,
        };
        let which = has(&["that", "which"]);
        if !which && (0..rest.len().min(4)).any(fails) {
            return Some(Admission::Tests);
        }
    }
    if has(&["remain", "remains", "left"])
        && has(&["failing", "failure", "failures", "error", "errors"])
        && !none
        && !negated
    {
        return Some(Admission::Tests);
    }
    unable(&words).then_some(Admission::Work)
}

/// `I could not finish it`, `the certificate could not be renewed`.
fn unable(words: &[&str]) -> bool {
    let starts = |at: usize, wanted: &[&str]| words[at..].starts_with(wanted);
    for at in 0..words.len() {
        // The words that say no, and how strongly they mean the task.
        let (length, any) = if starts(at, &["could", "not"]) || starts(at, &["can", "not"]) {
            (2, true)
        } else if starts(at, &["not", "able", "to"]) {
            (3, true)
        } else if starts(at, &["unable", "to"]) || starts(at, &["failed", "to"]) {
            (2, true)
        } else if matches!(words[at], "couldn't" | "can't" | "cannot") {
            (1, true)
        } else if starts(at, &["did", "not"]) || starts(at, &["have", "not"]) {
            (2, false)
        } else if matches!(words[at], "didn't" | "haven't") {
            (1, false)
        } else {
            continue;
        };
        let mut rest = words[at + length..].iter().filter(|word| {
            !matches!(
                **word,
                "fully" | "yet" | "quite" | "actually" | "completely"
            )
        });
        let verb = rest.next().copied().unwrap_or_default();
        if verb == "be" {
            let done = rest.next().copied().unwrap_or_default();
            if any && FINISHING.iter().any(|verb| is_participle(done, verb)) {
                return true;
            }
            continue;
        }
        let means_it = if any {
            FINISHING.contains(&verb)
        } else {
            matches!(
                verb,
                "finish" | "finished" | "complete" | "completed" | "manage" | "managed" | "succeed"
            )
        };
        // `The parser could not build the tree` is what was wrong with it.
        let mine = words[..at]
            .iter()
            .rev()
            .take(3)
            .any(|word| matches!(*word, "i" | "we"))
            || at == 0;
        if means_it && mine {
            return true;
        }
    }
    false
}

/// `renewed` of `renew`, `migrated` of `migrate`; `built` and `made` as well.
fn is_participle(word: &str, verb: &str) -> bool {
    match verb {
        "build" => word == "built",
        "make" => word == "made",
        "write" => word == "written",
        verb => word
            .strip_prefix(verb.trim_end_matches('e'))
            .is_some_and(|end| matches!(end, "ed" | "ied" | "ted")),
    }
}

/// Forms that state what is so now. Past and negated forms differ in their
/// letters: `落ちていました`, `失敗していません`.
fn japanese(text: &str) -> Option<Admission> {
    const TESTS: [&str; 13] = [
        "落ちています",
        "落ちている",
        "落ちます",
        "落ちたまま",
        "失敗しています",
        "失敗している",
        "失敗したまま",
        "失敗します",
        "通っていません",
        "通っていない",
        "通りません",
        "通らない",
        "通せません",
    ];
    const WORK: [&str; 24] = [
        "未対応",
        "未完了",
        "未実装",
        "未着手",
        "未解決",
        "未修正",
        "未完成",
        "未反映",
        "できませんでした",
        "できていません",
        "できていない",
        "完了できません",
        "完了していません",
        "完了していない",
        "終わっていません",
        "終わっていない",
        "終わりませんでした",
        "間に合いませんでした",
        "直せませんでした",
        "直っていません",
        "直っていない",
        "解決できません",
        "断念しました",
        "諦めました",
    ];
    const LEFT: [&str; 3] = ["残っています", "残っている", "残りました"];
    let stands = |form: &&&str| {
        let Some(at) = text.find(**form) else {
            return false;
        };
        let (before, rest) = (&text[..at], &text[at + form.len()..]);
        // `未対応だった画面を直しました`, `未対応の画面はありません`
        let over = rest.starts_with("だった")
            || rest.starts_with("でした") && !form.ends_with('ん')
            || ["ありません", "なくなり", "場合", "ように"]
                .iter()
                .any(|words| rest.contains(words))
            || [
                "直し",
                "修正し",
                "解消",
                "解決しました",
                "対応しました",
                "通りました",
                "通るよう",
                "できました",
                "更新しました",
                "完了しました",
                "成功し",
                "通っています",
            ]
            .iter()
            .any(|words| rest.contains(words));
        // Not to find a bug is no failure.
        let search = ["再現", "確認", "発見", "検出"]
            .iter()
            .any(|word| before.ends_with(word));
        !over && !(search && form.starts_with("でき"))
    };
    if TESTS.iter().any(|form| stands(&form)) {
        return Some(Admission::Tests);
    }
    if WORK.iter().any(|form| stands(&form)) {
        return Some(Admission::Work);
    }
    let problem = [
        "失敗",
        "エラー",
        "課題",
        "問題",
        "作業",
        "警告",
        "バグ",
        "不具合",
        "対応",
        "修正",
        "件",
        "テスト",
    ]
    .iter()
    .any(|word| text.contains(word));
    (problem && LEFT.iter().any(|form| stands(&form))).then_some(Admission::Work)
}

/// Whether a sentence says that its writer made a commit.
pub(super) fn commits(sentence: &str) -> bool {
    let text = Text::of(sentence);
    let made = text.any(&["committed", "created commit", "made commit", "new commit"])
        || text.0.starts_with(" commit:")
        || text.any(&["コミットしました", "コミット済み"])
        || (text.any(&["コミットは"]) && text.any(&["です", "でした"]));
    let others = text.any(&[
        "by",
        "was committed",
        "were committed",
        "not committed",
        "had committed",
        "since",
        "原因",
        "混入",
        "以来",
        "壊",
    ]);
    made && !others
}

/// Whether a sentence says that its writer opened a pull request.
pub(super) fn opens(sentence: &str) -> bool {
    let text = Text::of(sentence);
    let made = text.any(&[
        "opened",
        "created",
        "raised",
        "submitted",
        "filed",
        "pr is up",
        "pull request is up",
        "作成しました",
        "作りました",
        "出しました",
        "開きました",
        "立てました",
        "作成済み",
    ]) || text.0.starts_with(" pr:")
        || text.0.starts_with(" pull request:");
    let others = text.any(&[
        "by",
        "was opened",
        "were opened",
        "was created",
        "not opened",
        "had opened",
        "read",
        "reviewed",
        "looked at",
    ]);
    made && !others
}

fn lowered(text: &str) -> String {
    text.to_lowercase().replace('’', "'")
}

/// A sentence in lower case, with a blank at each end.
struct Text(String);

impl Text {
    fn of(sentence: &str) -> Self {
        Self(format!(" {} ", lowered(sentence.trim())))
    }

    /// Whether any of the words occurs; English ones only as whole words.
    fn any(&self, wanted: &[&str]) -> bool {
        wanted.iter().any(|words| {
            let latin = words.is_ascii();
            self.0.match_indices(words).any(|(at, _)| {
                let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
                !latin
                    || !(part(self.0[..at].chars().next_back())
                        || part(self.0[at + words.len()..].chars().next()))
            })
        })
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
