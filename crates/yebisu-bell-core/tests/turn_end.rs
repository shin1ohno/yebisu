//! Which last messages ring a phone (`policy.turn_end`), and what it shows.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use yebisu_bell_core::{
    agent::{
        claude::turn_ended,
        turn_end::{ask, asks},
    },
    card::{Kind, MAX_BODY, Reply},
    policy::TurnEnd,
};

/// Messages as agents write them, with what is before the end where it matters.
const QUESTIONS: &[&str] = &[
    // Japanese, with the mark.
    "作業の前に確認です。どちらのデータベースにしますか？",
    "テストは全部通りました。\n\nこのまま main にマージしてもよいですか？",
    "続けますか？（y/n）",
    "続けてテストも追加しましょうか？ 🙂",
    "**どの案で進めますか？**",
    "AとBのどちらにしますか？おすすめは A です。",
    "どちらにしますか？ 私としては A を推します。指定がなければ A で進めます。",
    "「SQLite」と「Postgres」のどちらにしますか？",
    "次は何をしますか？！",
    // Polite Japanese without it.
    "この方針でよろしいでしょうか。",
    "変更をコミットしてもよいですか。",
    // Japanese requests.
    "二つの案があります。どちらにするか教えてください。",
    "方針をご指示ください。",
    "進めてよいか確認してください。",
    "削除してよいかどうか、ご確認をお願いします。",
    "番号で選んでください:\n\n1. SQLite\n2. Postgres",
    "問題なければ承認をお願いします。",
    "どちらかを選択してください",
    "ご判断をお待ちしています。",
    // English.
    "Which database should I use?",
    "All tests pass.\n\nShould I go ahead and merge?",
    "Want me to also add tests?",
    "Should I proceed? (y/n)",
    "(Should I also bump the version?)",
    "Do you want A or B? I'd recommend A, because it is simpler.",
    "Should I delete it? If not, I'll leave the file as it is.",
    "A or B? Let me know!",
    "Let me know which one you prefer.",
    "Please let me know how you'd like to proceed.",
    "Please confirm that I may delete the old branch.",
    "I'm waiting for your decision on the schema.",
    "Reply with a number to continue.",
    "Tell me if I should push this.",
    "The build is green, right?",
    // Lists.
    "Which one do you prefer?\n- SQLite\n- Postgres",
    "Which one do you prefer?\n\n1. SQLite\n   small\n\n2. Postgres",
    "どれで進めますか？\n\n- 案A: 小さい\n- 案B: 速い",
    "未決の点が残っています。\n\n1. キャッシュは必要ですか？\n2. 保存先はどこにしますか？",
    "Open points:\n\n* Is the cache needed?\n* Where should the file go?",
    // What stands behind the question is not prose.
    "Does this look right?\n\n```diff\n-a\n+b\n```",
    "この差分でよいですか？\n\n```\nlet a = 1;\n```\n\n---\n",
    "Which of these?\n\n| a | b |\n|---|---|\n| 1 | 2 |",
    "## 次はどうしますか？",
    // Other languages have the mark.
    "Soll ich das so übernehmen?",
    "¿Quieres que lo publique?",
];

const STATEMENTS: &[&str] = &[
    "",
    "  \n\n",
    "Done.",
    "修正しました。",
    "テストは全部通りました。main にマージ済みです。",
    // A question that is answered at once.
    "Why did it fail? The token had expired.",
    "なぜ失敗したのでしょうか？ トークンの期限が切れていました。",
    "Which one is faster? SQLite is.",
    "What changed?\n\n- the parser\n- the tests",
    "何が変わったか？\n\n- パーサー\n- テスト",
    "Should I use A or B? I looked at both.\n\nI went with A and all tests pass.",
    // Somebody else's question.
    "The program prints \"Continue?\"",
    "ログの最後は「続けますか？」です",
    "画面には「どちらにしますか？」",
    "Now the prompt is:\n\n> Which database should I use?",
    "Run this:\n\n```sh\nread -p 'Continue?'\necho sure?\n```",
    "Then run `ls foo?`",
    "The endpoint is https://example.com/search?",
    "| question | answer |\n|---|---|\n| ready? | yes? |",
    "~~~\nWhich one?\n~~~",
    "```\nan open fence\nWhich one?",
    // Farewells.
    "Fixed. Is there anything else you'd like me to do?",
    "Hello! How can I help you today?",
    "Let me know if you have any questions.",
    "Let me know if you'd like anything changed.",
    "Done. Thanks!",
    "他に何かお手伝いできることはありますか？",
    "ほかにご質問はありますか？",
    "不明な点があればお知らせください。",
    "問題がありましたら教えてください。",
    "必要に応じて設定を変更してください。",
    "結果をご確認ください。",
    "ブラウザで表示を確認してください。",
    "よろしくお願いします。",
    // Instructions and facts.
    "Choose File > Open to load it.",
    "Set `a = b ? c : d` in the config.",
    "Use v1.2.3 of main.rs.",
    "Options:\n\n- fast\n- slow",
    "I see two ways:\n\n1. Rewrite it.\n2. Leave it.",
];

#[test]
fn what_waits_for_the_person_is_a_question() {
    for message in QUESTIONS {
        assert!(asks(message), "not heard: {message}");
    }
}

#[test]
fn everything_else_is_none() {
    for message in STATEMENTS {
        assert!(!asks(message), "rings for nothing: {message}");
    }
}

/// Only the end counts, however much stands before it.
#[test]
fn what_was_said_before_does_not_matter() {
    let work = "I read the files.\n\n```\ncode?\n```\n\nWhat changed? Nothing much.\n\n";
    for message in QUESTIONS {
        assert!(asks(&format!("{work}{message}")), "{message}");
    }
    for message in STATEMENTS {
        assert!(
            !asks(&format!("Which one?\n\nIt was A.\n\n{message}")),
            "{message}"
        );
    }
}

#[test]
fn the_card_can_only_be_read() {
    let message = "All tests pass.\n\nShould I merge?";
    let ask = ask("claude", "yebisu", message, false, TurnEnd::Questions).unwrap();
    assert_eq!((ask.kind, ask.reply), (Kind::Text, Reply::None));
    assert!(ask.parts.is_empty());
    assert_eq!((ask.title.as_str(), ask.body.as_str()), ("質問", message));
    assert_eq!(ask.evidence, message);
    assert_eq!(
        (ask.agent.as_str(), ask.place.as_str()),
        ("claude", "yebisu")
    );
}

#[test]
fn the_owner_decides_which_turns_count() {
    let shown = |message, busy, which| ask("claude", "x", message, busy, which);
    for busy in [false, true] {
        assert!(shown("Which one?", busy, TurnEnd::Questions).is_some());
        assert!(shown("Which one?", busy, TurnEnd::Always).is_some());
        assert!(shown("Which one?", busy, TurnEnd::Never).is_none());
        assert!(shown("Done.", busy, TurnEnd::Questions).is_none());
        assert!(shown("Done.", busy, TurnEnd::Never).is_none());
    }
    assert_eq!(
        shown("Done.", false, TurnEnd::Always).unwrap().title,
        "作業が一区切り"
    );
    // Something in the background wakes it again by itself.
    assert!(shown("Started three agents.", true, TurnEnd::Always).is_none());
}

#[test]
fn a_long_message_shows_its_end() {
    let long = "経過の説明。".repeat(400);
    let message = format!("{long}\n\n案が二つあります。\n\nどちらにしますか？");
    let shown = ask("claude", "x", &message, false, TurnEnd::Questions).unwrap();
    assert!(shown.body.len() <= MAX_BODY, "{}", shown.body.len());
    assert!(shown.body.starts_with("…\n経過") || shown.body.starts_with("…\n"));
    assert!(
        shown
            .body
            .ends_with("案が二つあります。\n\nどちらにしますか？")
    );
    assert_eq!(shown.evidence, message);
    // It begins with a paragraph where one begins in time.
    let paragraphs = "Some words here.\n\n".repeat(200) + "Which one?";
    let shown = ask("claude", "x", &paragraphs, false, TurnEnd::Questions).unwrap();
    assert!(
        shown.body.starts_with("…\nSome words here."),
        "{}",
        shown.body
    );
}

/// A model can be made to write anything; the judge must only stay quick and
/// whole.
#[test]
fn odd_messages_do_no_harm() {
    let mut odd: Vec<String> = [
        "(",
        "）",
        "「",
        "\"",
        "`",
        "```",
        "~~~~",
        "- ",
        "1. ",
        "?",
        "？",
        "。",
        "…",
        "\u{0}",
        "\r\n",
        "🙂",
        "*",
        "#",
        "|",
        ">",
        "h",
        "https://",
        "①",
        "か",
        "ください",
    ]
    .iter()
    .flat_map(|part| [(*part).to_owned(), part.repeat(50_000)])
    .collect();
    odd.push("- a?\n".repeat(50_000));
    odd.push("a? ".repeat(50_000));
    let begin = std::time::Instant::now();
    for message in &odd {
        let _ = asks(message);
        for which in [TurnEnd::Questions, TurnEnd::Always] {
            if let Some(ask) = ask("claude", "x", message, false, which) {
                assert!(ask.body.len() <= MAX_BODY);
            }
        }
    }
    let took = begin.elapsed();
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");
}

#[test]
fn claudes_stop_event_is_understood() {
    let stop = |change: &str| {
        let text = r#"{"hook_event_name":"Stop","session_id":"s","prompt_id":"p","cwd":"/home/me/yebisu",
            "last_assistant_message":"Which one?","background_tasks":[],"session_crons":[]}"#;
        let mut stop: serde_json::Value = serde_json::from_str(text).unwrap();
        let change: serde_json::Value = serde_json::from_str(change).unwrap();
        for (name, value) in change.as_object().unwrap() {
            stop[name] = value.clone();
        }
        stop.to_string()
    };
    let asked = turn_ended(stop("{}").as_bytes(), TurnEnd::Questions).unwrap();
    assert_eq!(
        (asked.agent.as_str(), asked.place.as_str()),
        ("claude", "yebisu")
    );
    assert_eq!(asked.body, "Which one?");
    let none = |change: &str, which| {
        assert!(
            turn_ended(stop(change).as_bytes(), which).is_none(),
            "{change}"
        );
    };
    none("{}", TurnEnd::Never);
    // The session that has sent a subagent reads what it says.
    none(r#"{"agent_id":"a1"}"#, TurnEnd::Always);
    none(r#"{"hook_event_name":"SubagentStop"}"#, TurnEnd::Always);
    let done = r#"{"last_assistant_message":"Done.","background_tasks":[{"id":"t"}]}"#;
    none(done, TurnEnd::Always);
    let looping = r#"{"last_assistant_message":"Done.","session_crons":[{"id":"t"}]}"#;
    none(looping, TurnEnd::Always);
    let done = r#"{"last_assistant_message":"Done."}"#;
    assert!(turn_ended(stop(done).as_bytes(), TurnEnd::Always).is_some());
    // JavaScript cuts an emoji in halves.
    let halves = stop("{}").replace("Which one?", r"\ud83d Which one?");
    assert!(turn_ended(halves.as_bytes(), TurnEnd::Questions).is_some());
    for garbage in [&b"[]"[..], b"", b"{", b"null"] {
        assert!(turn_ended(garbage, TurnEnd::Always).is_none());
    }
}
