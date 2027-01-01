use super::*;

fn paragraphs(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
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
        ("I stopped before the last step.", Work),
        ("The copy failed, so I stopped there.", Work),
        ("容量が足りないので、そこで止めました。", Work),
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
        // Older than the work.
        "Two tests in `net` fail on main as well.",
        "The two failures are pre-existing and unrelated to this change.",
        "2件は元から失敗しています。",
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
