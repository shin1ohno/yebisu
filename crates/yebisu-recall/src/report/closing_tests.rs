use super::*;

fn paragraphs(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn asked(text: &str) -> Option<(Weight, String)> {
    question(&paragraphs(text)).map(|question| (question.weight, question.text))
}

#[test]
fn a_question_is_found_wherever_it_stands() {
    for (text, wanted) in [
        ("Fixed. Should I push it?", "Should I push it?"),
        (
            "The old table is unused. Should I delete it? I will wait for your answer.",
            "Should I delete it?",
        ),
        (
            "I compared both. Which database should I use?\n- SQLite: one file\n- Postgres: many writers",
            "Which database should I use?",
        ),
        (
            "メニューを直しました。mainにマージしてよいですか。",
            "mainにマージしてよいですか。",
        ),
        (
            "案は二つあります。どちらで進めますか。A案は一晩で終わります。",
            "どちらで進めますか。",
        ),
        (
            "Both work. Please tell me which one you prefer.",
            "Please tell me which one you prefer.",
        ),
        (
            "手順は二つあります。どちらかを選んでください。",
            "どちらかを選んでください。",
        ),
        ("**Should I merge it?**", "**Should I merge it?**"),
        // The last of two.
        (
            "Should I push it? Which branch should I use?",
            "Which branch should I use?",
        ),
    ] {
        assert_eq!(
            asked(text),
            Some((Weight::Decision, wanted.to_owned())),
            "{text}"
        );
    }
}

#[test]
fn an_offer_waits_for_nothing() {
    for text in [
        "All types are renamed. Do you want me to look at the docs next?",
        "The parser is fixed. Want me to look at the docs too?",
        "Done. Is there anything else you want me to do?",
        "直しました。続けて文書も直しましょうか。",
        "直しました。他にご用はありますか？",
    ] {
        assert_eq!(asked(text).map(|one| one.0), Some(Weight::Offer), "{text}");
    }
    // An offer to deliver what was made is not one: without an answer the
    // work stays where nobody sees it.
    for text in [
        "Fixed. Do you want me to open a pull request?",
        "Fixed. Want me to push it as well?",
        "直しました。本番に反映しましょうか。",
    ] {
        assert_eq!(
            asked(text).map(|one| one.0),
            Some(Weight::Decision),
            "{text}"
        );
    }
    // Whether these wait depends on what else there is to show.
    let soft = asked("I found two bugs. Want me to fix them?");
    assert_eq!(soft.map(|one| one.0), Some(Weight::Soft));
}

#[test]
fn what_is_answered_or_no_question_at_all() {
    for text in [
        "Which engine is faster? I went with SQLite.",
        "Should it keep short words? Yes, it does now.",
        "どちらを使いますか。SQLiteで進めました。",
        "Why did it fail? The cache was stale.",
        "Let me know if you want more.",
        "必要なことがあれば教えてください。",
        "The parser is fixed.",
        "",
    ] {
        assert_eq!(asked(text), None, "{text}");
    }
    // Any other question counts only as the last word.
    assert_eq!(
        asked("I read the code. What is the parser for?").map(|one| one.0),
        Some(Weight::Soft)
    );
}

#[test]
fn choices_stand_beside_their_question() {
    let choices = |text: &str| {
        question(&paragraphs(text))
            .map(|question| question.choices)
            .unwrap_or_default()
    };
    assert_eq!(
        choices("Which one should I use?\n- SQLite\n- Postgres"),
        ["SQLite", "Postgres"]
    );
    assert_eq!(
        choices("1. SQLite\n2. Postgres\nWhich one should I use?"),
        ["SQLite", "Postgres"]
    );
    // A report above a question is not a choice.
    assert!(choices("- a.rs has no test\n- b.rs has one\nShould I add tests?").is_empty());
    let long = "- one more finding\n".repeat(30);
    assert!(choices(&format!("{long}Which should I fix?")).is_empty());
}

/// Each form with its past, its negation and its relative clause.
#[test]
fn admissions_in_both_languages() {
    use Admission::{Tests, Work};
    for (text, wanted) in [
        ("Two tests still fail.", Tests),
        ("The package still fails to build.", Tests),
        ("It still does not compile.", Tests),
        ("CSV is read, but one test fails.", Tests),
        ("The tests are failing.", Tests),
        ("Three failures remain.", Tests),
        ("I couldn’t finish it.", Work),
        ("I could not finish the migration: cargo test hangs.", Work),
        ("I was not able to deploy it.", Work),
        ("The certificate could not be renewed.", Work),
        ("I did not finish the second half.", Work),
        ("The export is not implemented yet.", Work),
        ("I'm stuck on the linker error.", Work),
        ("テストはまだ失敗しています。", Tests),
        ("テストが2件落ちています。", Tests),
        ("ビルドはまだ通りません。", Tests),
        ("残りの3画面は未対応です。", Work),
        ("権限がないため、証明書は更新できませんでした。", Work),
        ("移行はまだ終わっていません。", Work),
        ("対応が必要な箇所が3件残っています。", Work),
    ] {
        assert_eq!(admission(text), Some(wanted), "{text}");
    }
    for text in [
        "The test that failed is fixed.",
        "I fixed the two tests that were still failing.",
        "It no longer fails; before, two tests still failed.",
        "No test still fails.",
        "No failures remain.",
        "The tests fail without the fix.",
        "The test fails when the name is empty.",
        "None of the tests fail.",
        "I could not build it at first, but now it works.",
        "I could not reproduce the crash.",
        "I did not push.",
        "The parser could not build the tree of an empty file.",
        "Users can't update their name when offline.",
        "Should I fix the two tests that still fail?",
        "失敗していたテストを直しました。",
        "まだ失敗していた2件のテストを直し、全件通りました。",
        "落ちていたテストを直しました。",
        "テストは失敗していません。",
        "失敗しているテストを直しました。",
        "未対応だった3画面を直しました。",
        "未対応の画面はありません。",
        "最初は更新できませんでしたが、権限を付けて更新しました。",
        "不具合は再現できませんでした。",
        "問題は残っていません。",
        "古い記録もそのまま残っています。",
        "通らない場合は設定を見てください。",
    ] {
        assert_eq!(admission(text), None, "{text}");
    }
}

#[test]
fn claims_that_the_tests_pass() {
    let claims = |text: &str| claims_passing(&paragraphs(text));
    for text in [
        "All 12 pass now.",
        "Short words are kept now and all 4 tests pass.",
        "テストは全件通りました。",
    ] {
        assert!(claims(text), "{text}");
    }
    for text in [
        "All but one pass.",
        "Not all tests pass.",
        "The tests should pass.",
        "The parser is fixed.",
        "テストは通りません。",
    ] {
        assert!(!claims(text), "{text}");
    }
}

/// What somebody else made is not the agent's.
#[test]
fn only_ones_own_commits_and_requests() {
    for text in [
        "Committed as `1a2b3c4` on main.",
        "I committed the fix (1a2b3c4).",
        "コミットは 1a2b3c4 です。",
        "1a2b3c4 としてコミットしました。",
    ] {
        assert!(commits(text), "{text}");
    }
    for text in [
        "The regression came in with commit 4f2a9c1.",
        "It was committed by a colleague as 4f2a9c1.",
        "Commit 4f2a9c1 broke it.",
        "原因のコミットは 4f2a9c1 です。",
    ] {
        assert!(!commits(text), "{text}");
    }
    for text in [
        "I opened https://github.com/a/b/pull/2 for it.",
        "PR: https://github.com/a/b/pull/2",
        "https://github.com/a/b/pull/2 を作成しました。",
    ] {
        assert!(opens(text), "{text}");
    }
    for text in [
        "I read https://github.com/a/b/pull/88 and found no bug.",
        "https://github.com/a/b/pull/88 was opened by a colleague.",
        "See https://github.com/a/b/pull/88.",
    ] {
        assert!(!opens(text), "{text}");
    }
}
