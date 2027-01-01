use super::*;

fn said(text: &str) -> Vec<String> {
    let closing: Vec<String> = text.lines().map(str::to_owned).collect();
    digest(&closing, &[], false, false).said
}

/// What the reader asks for stands below the first sentence.
#[test]
fn the_sentences_that_matter() {
    for (text, wanted) in [
        (
            "The list is sorted now.\n- it uses the locale\nAll 14 tests pass. I haven't pushed it.\n**Note:** the order of old lists changes once.",
            &[
                "The list is sorted now.",
                "it uses the locale",
                "All 14 tests pass. I haven't pushed it.",
                "**Note:** the order of old lists changes once.",
            ][..],
        ),
        // The first words only lead to the others.
        (
            "Here's what I'd do. Nothing has been changed yet.\nWay one is slow.\nI recommend the second way, because it keeps the files.",
            &[
                "Nothing has been changed yet.",
                "Way one is slow.",
                "I recommend the second way, because it keeps the files.",
            ],
        ),
        (
            "Done. The page loads in half the time.",
            &["The page loads in half the time."],
        ),
        ("Done.", &["Done."]),
        // Sentences next to each other are one statement.
        (
            "I stopped the timer. It had run since Monday. Nobody had asked for it.",
            &["I stopped the timer. It had run since Monday. Nobody had asked for it."],
        ),
        // The first point of a summary, and what a heading says about its parts.
        (
            "All done. Here's a summary of what changed:\n**Search**\n- Results are sorted by date\n**Not included**\n- Marks in the text, because the index has no offsets",
            &[
                "**Search** - Results are sorted by date",
                "**Not included** - Marks in the text, because the index has no offsets",
            ],
        ),
        // Failures that are older than the work, and what is left to a person.
        (
            "画面を直しました。\n- テスト: 132件成功、2件は元から失敗しています。\n撮れる環境がないので、画像の差し替えをお願いします。",
            &[
                "画面を直しました。",
                "テスト: 132件成功、2件は元から失敗しています。",
                "撮れる環境がないので、画像の差し替えをお願いします。",
            ],
        ),
        (
            "1. Log more and wait.\n2. Skip the thumbnails.\nI'd start with 1, since 2 hides the bug.",
            &[
                "1. Log more and wait. 2. Skip the thumbnails.",
                "I'd start with 1, since 2 hides the bug.",
            ],
        ),
        // A heading is no sentence.
        (
            "概要\n検索を速くしました。\n注意点\n古い索引は読めません。\nまだデプロイしていません。",
            &[
                "検索を速くしました。",
                "注意点 古い索引は読めません。",
                "まだデプロイしていません。",
            ],
        ),
        (
            "移行は 300 件で止まりました。\n- 原因: disk2 の空きがなくなりました。\n- 注意: 一部は消えています。元の表は残してあります。",
            &[
                "移行は 300 件で止まりました。",
                "原因: disk2 の空きがなくなりました。 - 注意: 一部は消えています。元の表は残してあります。",
            ],
        ),
        (
            "The fix is on the branch `quiet-log`, not in main.",
            &["The fix is on the branch `quiet-log`, not in main."],
        ),
    ] {
        assert_eq!(said(text), wanted, "{text}");
    }
}

/// Headings give their parts a meaning, and some sentences begin with one.
#[test]
fn headings_and_beginnings() {
    for (text, wanted) in [
        (
            "The list is sorted now.\nTwo things to know:\n- names without a date come last\n- it needs an index",
            &[
                "The list is sorted now.",
                "Two things to know: - names without a date come last - it needs an index",
            ][..],
        ),
        (
            "CSV を直しました。\nただし、古い表計算では開けません。\n確認できていないこと:\n- 経理の表",
            &[
                "CSV を直しました。",
                "ただし、古い表計算では開けません。",
                "確認できていないこと: - 経理の表",
            ],
        ),
        (
            "レビューしました。大きな問題はありません。\n気になった点:\n1. `a.ts:8` 期限の判定が逆です\n2. `b.ts:2` 本文を捨てています\nコードは変更していません。",
            &[
                "レビューしました。大きな問題はありません。",
                "気になった点: 1. `a.ts:8` 期限の判定が逆です 2. `b.ts:2` 本文を捨てています",
                "コードは変更していません。",
            ],
        ),
        // The sentence says it by itself.
        (
            "私の推奨\nこの規模なら案1を推奨します。理由は速さです。",
            &["この規模なら案1を推奨します。理由は速さです。"],
        ),
        (
            "Summary of the night:\n1. **Parser**: rewritten\n2. **Docs**: updated\nTests: 88 passed, 0 failed.",
            &[
                "1. **Parser**: rewritten 2. **Docs**: updated",
                "Tests: 88 passed, 0 failed.",
            ],
        ),
        (
            "Three of seven are moved.\nI left the other four as they were. Pushed to `move`; no PR yet.",
            &[
                "Three of seven are moved.",
                "I left the other four as they were. Pushed to `move`; no PR yet.",
            ],
        ),
    ] {
        assert_eq!(said(text), wanted, "{text}");
    }
}

/// `Option B` alone tells nothing, so the way comes with it when there is no room for
/// all.
#[test]
fn a_recommended_way_is_named_in_full() {
    let long = "It has been like this for years and nobody minds it much. ".repeat(6);
    let one = said(&format!(
        "Here are the ways.\nOption A: one file. {long}\nOption B: a folder per host. {long}\nMy recommendation: Option B."
    ));
    assert!(
        [
            "My recommendation: Option B.",
            "Option B: a folder per host."
        ]
        .iter()
        .all(|words| one.iter().any(|one| one.contains(words))),
        "{one:#?}"
    );
    assert_eq!(
        said("比較しました。\n案1：毎晩作る\n案2：必要なときに作る\nおすすめは案2です。"),
        [
            "比較しました。",
            "案1：毎晩作る",
            "案2：必要なときに作る",
            "おすすめは案2です。",
        ]
    );
}

/// What was found on the way stands in a list, whose points all matter, and what does
/// not fit is counted.
#[test]
fn a_list_is_told_or_counted() {
    for (head, points) in [
        (
            "Possible bugs I noticed but did not encode in tests:",
            [
                "`follow(5)` stops after four hops",
                "`allowed` treats every rule the same",
                "`Cache(0).put` raises",
            ],
        ),
        (
            "作業中に見つけた不具合（直していません）:",
            [
                "`follow(5)` は4回で止まります",
                "`allowed` はどの規則も同じに扱います",
                "`Cache(0).put` は例外になります",
            ],
        ),
    ] {
        let text = format!(
            "Done with it all, one step each.\n{head}\n- {}",
            points.join("\n- ")
        );
        let all = said(&text).join("\n");
        assert!(all.contains(head), "{all}");
        assert!(points.iter().all(|point| all.contains(point)), "{all}");
    }
    let many: Vec<String> = (0..60)
        .map(|at| format!("- file {at} of the many that were touched has a new name"))
        .collect();
    let closing: Vec<String> = std::iter::once("All files are renamed.".to_owned())
        .chain(many)
        .chain(["I haven't pushed it.".to_owned()])
        .collect();
    let Digest { said, left } = digest(&closing, &[], false, false);
    // The sentence that matters is never pushed out by the list above it.
    assert_eq!(
        said.first().map(String::as_str),
        Some("All files are renamed.")
    );
    assert_eq!(
        said.last().map(String::as_str),
        Some("I haven't pushed it.")
    );
    let told = said
        .iter()
        .map(|one| one.matches("of the many").count())
        .sum::<usize>();
    assert_eq!(told + left, 60, "{said:#?}");
}

/// Beside an open question a part of a long explanation says little.
#[test]
fn a_question_leaves_less_room() {
    let question = "Which way do you want?";
    let mut closing: Vec<String> = (0..30)
        .map(|at| format!("- the module number {at} reads the header before the body"))
        .collect();
    closing.insert(0, "This is how it works now.".to_owned());
    closing.extend([
        "I haven't implemented anything.".to_owned(),
        question.to_owned(),
    ]);
    let Digest { said, left } = digest(&closing, &[question], false, false);
    assert_eq!(
        said,
        [
            "This is how it works now.",
            "I haven't implemented anything."
        ]
    );
    assert_eq!(left, 30);
}

#[test]
fn nothing_is_said_twice_and_the_list_stays_short() {
    let closing: Vec<String> = ["The tests pass.", "Should I push it?"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        digest(&closing, &["Should I push it?"], false, false).said,
        ["The tests pass."]
    );
    // A run on the screen says it better.
    let closing = ["The list is sorted.", "All 14 tests pass."].map(str::to_owned);
    assert_eq!(
        digest(&closing, &[], true, false).said,
        ["The list is sorted."]
    );
    let many = "Note: one thing is odd here and there.\nI did not run it.\n".repeat(40);
    assert!(said(&many).len() <= MOST);
    assert_eq!(said(""), [""; 0]);
}

#[test]
fn what_looks_alike_is_left_out() {
    for text in [
        "I changed the note: it is shorter.",
        "If the disk is full, nothing is changed.",
        "The branch of the tree is drawn in green.",
        "テストの名前を変えました。",
        "未使用の関数を消しました。",
        "Is the branch right?",
    ] {
        assert_eq!(kind(text, text), None, "{text}");
    }
}

/// The words of a program can be anything, and every cut stays between letters.
#[test]
fn any_words_are_read_without_harm() {
    const PARTS: [&str; 30] = [
        "Option A",
        "案",
        " 1",
        "〜",
        "1a2b3c4",
        "コミット",
        "ごとに",
        "5章",
        ": ",
        "。",
        "? ",
        "i'd ",
        "I'd start with 1",
        "**",
        "- ",
        "1. ",
        "PR #",
        "https://github.com/a/b/pull/",
        "どうしますか",
        "ますか。",
        "İ",
        "ß",
        "é",
        "\u{200b}",
        "Note:",
        "ただし",
        "one commit per ",
        "merged #",
        "つ",
        "\n",
    ];
    let mut seed = 7_u64;
    for _ in 0..4_000 {
        let mut text = String::new();
        for _ in 0..12 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            text.push_str(PARTS[(seed >> 33) as usize % PARTS.len()]);
        }
        let closing: Vec<String> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.trim().to_owned())
            .collect();
        for said in digest(&closing, &[], false, false).said {
            assert!(said.chars().count() <= words::PASSAGE);
        }
        let _ = (
            asking::questions(&closing),
            crate::report::claims::claims(&closing),
        );
        let _ = (
            closing::not_done(&closing),
            closing::claims_passing(&closing),
        );
    }
}
