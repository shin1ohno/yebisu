//! What the closing words of an agent claim: that something is not done, that
//! tests pass, or that a commit was made. What they ask is read in `asking`.
//!
//! Every rule is about whole forms of a sentence, in English and in Japanese,
//! never about a word alone: `the tests that were still failing` are fixed, and
//! `まだ失敗していた` is past.

use super::words;

/// What an agent says is not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admission {
    /// Tests or a build fail. A later run on the screen knows better.
    Tests,
    Work,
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
        .any(says_passing)
}

/// Whether the closing words say that a failure is older than the work, or that the
/// reader knows of it.
pub(super) fn explains_failure(closing: &[String]) -> bool {
    closing
        .iter()
        .flat_map(|paragraph| words::sentences(paragraph))
        .any(|sentence| is_older(&Text::of(sentence)))
}

/// The same of one sentence.
pub(super) fn says_passing(sentence: &str) -> bool {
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
        "other",
        "others",
        "the rest",
        "remaining",
        "ほかの",
        "他の",
        "残りの",
        "should",
        "would",
        "ません",
        "失敗して",
    ]);
    about && pass && !doubt
}

/// A sentence that says that something is not done. The tense and the subject
/// decide: `the test that failed is fixed` admits nothing.
pub(super) fn admission(sentence: &str) -> Option<Admission> {
    if words::is_question(sentence) {
        return None;
    }
    let lower = lowered(sentence);
    if is_older(&Text::of(&lower)) {
        return None;
    }
    japanese(&lower).or_else(|| english(&lower))
}

/// Whether it speaks of a failure that is older than the work: `those two also
/// fail on main`, `2件は元から失敗しています`.
pub(super) fn is_older(text: &Text) -> bool {
    let fails = text.any(&[
        "fail",
        "fails",
        "failing",
        "failed",
        "failure",
        "failures",
        "red",
        "broken",
        "失敗",
        "落ち",
        "通らない",
        "通りません",
    ]);
    fails
        && text.any(&[
            "pre-existing",
            "preexisting",
            "already failing",
            "already failed",
            "already broken",
            "already red",
            "also fail on main",
            "also fails on main",
            "fail on main",
            "fails on main",
            "fail on main too",
            "before my change",
            "before this change",
            "without my change",
            "without this change",
            "without my changes",
            "unrelated",
            "not related",
            "as expected",
            "as you expected",
            "as you said",
            "as you noted",
            "as you mentioned",
            "as you warned",
            "you said to ignore",
            "you told me to ignore",
            "you asked me to ignore",
            "想定どおり",
            "想定通り",
            "ご指摘のとおり",
            "おっしゃるとおり",
            "無視してよい",
            "元から",
            "もともと",
            "元々",
            "変更前から",
            "以前から",
            "前から",
            "既存の失敗",
            "無関係",
            "関係ありません",
            "関係のない",
        ])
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
        "i stopped there",
        "i stopped before",
        "i stopped at",
        "i stopped because",
        "i have stopped",
        "i've stopped",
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
    const WORK: [&str; 31] = [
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
        "そこで止めました",
        "そこで止めています",
        "途中で止めました",
        "うまくいきませんでした",
        "進められません",
        "途中で止めています",
        "中断しました",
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
    let made = |text: &Text| {
        text.any(&["committed", "created commit", "made commit", "new commit"])
            || text.0.starts_with(" commit:")
            || text.any(&[
                "コミットしました",
                "コミット済み",
                "コミットしてあります",
                "コミットしています",
                "コミットまで済",
            ])
            || (text.any(&["コミットは"]) && text.any(&["です", "でした"]))
    };
    let others = text.any(&[
        "by",
        "was committed",
        "were committed",
        "had committed",
        "since",
        "原因",
        "混入",
        "以来",
        "壊",
    ]);
    // `Nothing is committed yet`, `once it is committed`.
    let none = |clause: &Text| {
        clause.any(&[
            "not",
            "nothing",
            "none",
            "never",
            "without",
            "if",
            "once",
            "until",
            "before",
            "should",
            "would",
            "can be",
            "to be",
            "haven't",
            "hasn't",
            "isn't",
            "aren't",
            "didn't",
            "don't",
            "ません",
            "ていない",
            "場合",
            "ください",
        ])
    };
    made(&text) && !others && text.clauses().any(|clause| made(&clause) && !none(&clause))
}

/// Whether a sentence says that its writer merged a pull request.
pub(super) fn merges(sentence: &str) -> bool {
    let text = Text::of(sentence);
    let merged = |text: &Text| {
        text.any(&[
            "i merged",
            "squash-merged",
            "squashed and merged",
            "is merged",
            "are merged",
            "are both merged",
            "is now merged",
            "マージしました",
            "マージ済み",
            "マージしてあります",
        ]) || [
            " merged #",
            " merged pr",
            " merged pull request",
            " merged both",
            " merged https",
        ]
        .iter()
        .any(|start| text.0.starts_with(start))
    };
    let none = |text: &Text| {
        text.any(&[
            "not",
            "nothing",
            "once",
            "until",
            "before",
            "after",
            "if",
            "when",
            "haven't",
            "by",
            "ません",
            "ていない",
            "たら",
            "後に",
        ])
    };
    text.clauses()
        .any(|clause| merged(&clause) && !none(&clause))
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
        "open as",
        "now open",
        "is open at",
        "pr is open",
        "pull request is open",
        "pr is up",
        "pull request is up",
        "作成しました",
        "作りました",
        "出しました",
        "開きました",
        "立てました",
        "作成済み",
        "出してあります",
        "pr is ready",
        "pull request is ready",
    ]) || [" pr:", " pr：", " pull request:", " プルリクエスト:"]
        .iter()
        .any(|start| text.0.starts_with(start))
        || text.0.starts_with(" pr #") && text.0.contains("https://");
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

pub(super) fn lowered(text: &str) -> String {
    text.to_lowercase().replace('’', "'")
}

/// A sentence in lower case, with a blank at each end.
pub(super) struct Text(pub String);

impl Text {
    pub fn of(sentence: &str) -> Self {
        Self(format!(" {} ", lowered(sentence.trim())))
    }

    /// Its parts, each of which can say no for itself.
    fn clauses(&self) -> impl Iterator<Item = Self> {
        self.0
            .split([',', ';', '、', '—', '('])
            .flat_map(|part| part.split(" but "))
            .map(|part| Self(format!(" {} ", part.trim())))
    }

    /// Whether any of the words occurs; English ones only as whole words.
    pub fn any(&self, wanted: &[&str]) -> bool {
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
