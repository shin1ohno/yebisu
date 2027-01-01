use super::*;

fn paragraphs(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// The main question.
fn question(closing: &[String]) -> Option<Question> {
    questions(closing).into_iter().next()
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
            "The old table is unused. Should I delete it?",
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
        // The first of two, and the other behind it.
        (
            "Should I push it? Which branch should I use?",
            "Should I push it?",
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

/// All questions of a message that hold the work up, the main one first.
fn decisions(text: &str) -> Vec<String> {
    let all = questions(&paragraphs(text)).into_iter();
    all.filter(|one| one.weight == Weight::Decision)
        .map(|one| one.text)
        .collect()
}

#[test]
fn several_questions_are_all_shown() {
    for (text, wanted) in [
        (
            "I compared three ways.\nTwo questions before I change anything:\n1. Should names be unique per host, or over all hosts?\n2. What about records without a date? If they stay, I'd sort them last.",
            &[
                "Should names be unique per host, or over all hosts?",
                "What about records without a date?",
            ][..],
        ),
        (
            "Questions for you:\n- Does the log keep the old entries, or start empty?\n- How long are sessions valid?",
            &[
                "Does the log keep the old entries, or start empty?",
                "How long are sessions valid?",
            ],
        ),
        (
            "実装の前に確認したいことが2つあります:\n- 古い記録も移しますか。\n- 名前は英語でよいですか。",
            &["古い記録も移しますか。", "名前は英語でよいですか。"],
        ),
        (
            "どちらの方式にしますか。また、古い端末も対象に含めますか。まだ何も変えていません。",
            &[
                "どちらの方式にしますか。",
                "また、古い端末も対象に含めますか。",
            ],
        ),
        // It asks how something is to be, not whether the agent may do it.
        (
            "The parser works. Should empty lines count as records?",
            &["Should empty lines count as records?"],
        ),
    ] {
        assert_eq!(decisions(text), wanted, "{text}");
    }
}

#[test]
fn a_request_without_a_question_mark() {
    for (text, wanted) in [
        (
            "ブランチに置いてあります。main に入れるかどうかお知らせください。",
            "main に入れるかどうかお知らせください。",
        ),
        (
            "Both commits are on the branch. Let me know if you'd like me to merge it into main.",
            "Let me know if you'd like me to merge it into main.",
        ),
        (
            "The draft is ready. Whether to publish it today is your call.",
            "The draft is ready. Whether to publish it today is your call.",
        ),
    ] {
        assert_eq!(decisions(text), [wanted], "{text}");
    }
    for text in [
        "終わったらお知らせください。",
        "判断が必要な点はありません。",
        "直したほうがよいところがあれば教えてください。",
        "Let me know if anything looks off.",
        "Let me know if you want more detail.",
        "Would you like me to add a dark theme or a large font?",
        "I answered both questions in the README.",
    ] {
        assert_eq!(decisions(text), [""; 0], "{text}");
    }
}

#[test]
fn numbered_ways_may_stand_further_above() {
    let text =
        "二つあります。\n1. 鍵を足す\n2. 分けて置く\nおすすめは1です。\nどちらで進めますか？";
    let main = question(&paragraphs(text));
    assert_eq!(
        main.map(|one| one.choices).unwrap_or_default(),
        ["鍵を足す", "分けて置く"]
    );
    // What it needs to know can be a list as well.
    let text =
        "Before I continue I need to know what to do with the rows:\n- delete them\n- keep them";
    let main = question(&paragraphs(text));
    assert_eq!(
        main.map(|one| one.choices).unwrap_or_default(),
        ["delete them", "keep them"]
    );
}

/// `How should I proceed?` says nothing without the words before it.
#[test]
fn a_bare_question_brings_its_matter() {
    for (text, wanted) in [
        (
            "The disk is full after 300 of 900 files. How should I proceed?",
            "The disk is full after 300 of 900 files. How should I proceed?",
        ),
        (
            "残りは手で直す必要があります。どうしますか。",
            "残りは手で直す必要があります。どうしますか。",
        ),
        // `that` is what stands before it.
        (
            "Draining it stops the mail for a minute. I'd rather you decide when to do that.",
            "Draining it stops the mail for a minute. I'd rather you decide when to do that.",
        ),
        // The matter has a sentence of its own.
        (
            "判断が必要なこと: 壊れた2件を捨てて続けるかどうかです。続ける前に控えを取れます。どうしますか。",
            "判断が必要なこと: 壊れた2件を捨てて続けるかどうかです。",
        ),
    ] {
        assert_eq!(decisions(text), [wanted], "{text}");
    }
}

#[test]
fn the_ways_that_were_compared_are_the_choices() {
    let main = |text: &str| {
        question(&paragraphs(text))
            .map(|one| (one.text, one.choices))
            .unwrap_or_default()
    };
    let text = "案 1: 表を分ける\n- 長所: 速い\n案 2: 一つの表に足す\n- 長所: 小さい\n次の点も決まっていません。\n- 並び順\n- 上限\nどの案にしますか。どの色を使いますか。";
    assert_eq!(
        main(text),
        (
            "どの案にしますか。".to_owned(),
            vec![
                "案 1: 表を分ける".to_owned(),
                "案 2: 一つの表に足す".to_owned()
            ]
        )
    );
    // The other question is not about them.
    let all = questions(&paragraphs(text));
    assert_eq!((all.len(), all[1].choices.len()), (2, 0));
    for (text, wanted) in [
        (
            "**Option A: keep the file**\nIt is simple.\n**Option B: use a table**\nIt is fast.\nWhich option do you want?",
            &["Option A: keep the file", "Option B: use a table"][..],
        ),
        (
            "### Plan 1 — one process\n### Plan 2 — two processes\nWhich one should I build?",
            &["Plan 1 — one process", "Plan 2 — two processes"],
        ),
        (
            "A案: 今夜流す\nB案: 明日流す\nどちらにしますか。",
            &["A案: 今夜流す", "B案: 明日流す"],
        ),
        // Nothing here is a way to choose.
        (
            "Option A: keep the file\nOption B: use a table\nWhich package should it use?",
            &[],
        ),
    ] {
        let (_, choices) = main(text);
        let choices: Vec<&str> = choices.iter().map(|one| one.trim_matches('*')).collect();
        assert_eq!(choices, wanted, "{text}");
    }
}
