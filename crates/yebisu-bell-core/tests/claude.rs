//! Claude Code's requests, from the hook's input to the hook's output.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{card, choice, decide, fixture, hostile_texts, pick, say};
use serde_json::{Value, json};
use yebisu_bell_core::{
    Error,
    agent::{
        MAX_PAYLOAD,
        claude::{Payload, Prepared, Reason, must_not_hold, prepare, prepare_with},
    },
    answer::PartAnswer,
    card::{Card, Effect, Kind, Reply},
    desk::Outcome,
    policy::Policy,
    trust::Level,
};

fn payload(name: &str) -> Payload {
    Payload::parse(&fixture(&format!("claude/{name}"))).unwrap()
}

fn call(tool: &str, input: Value) -> Payload {
    let payload = json!({
        "hook_event_name": "PermissionRequest", "session_id": "s", "cwd": "/home/user/project",
        "tool_name": tool, "tool_input": input,
    });
    Payload::parse(payload.to_string().as_bytes()).unwrap()
}

fn ready(payload: &Payload) -> (Prepared, Card) {
    let prepared = prepare(payload, &Policy::default()).unwrap();
    let card = card(&prepared.ask);
    (prepared, card)
}

/// The hook's output, checked for its frame.
fn output(
    prepared: &Prepared,
    card: &Card,
    answers: Vec<PartAnswer>,
    reply: Option<&str>,
) -> Value {
    let commit = decide(card, Level::Presence, answers, reply).unwrap();
    let line = prepared.responder.respond(&commit).unwrap();
    assert!(!line.contains('\n'));
    let output: Value = serde_json::from_str(&line).unwrap();
    let inner = &output["hookSpecificOutput"];
    assert_eq!(output.as_object().unwrap().len(), 1);
    assert_eq!(inner.as_object().unwrap().len(), 2);
    assert_eq!(inner["hookEventName"], "PermissionRequest");
    inner["decision"].clone()
}

#[test]
fn a_command_is_shown_whole_and_allowed_once() {
    let payload = payload("Bash");
    assert_eq!(must_not_hold(&payload), None);
    assert_eq!(payload.prompt, "00000000-0000-4000-8000-000000000002");
    assert!(payload.transcript.ends_with(".jsonl"));
    let (prepared, card) = ready(&payload);
    assert_eq!(
        (card.agent.as_str(), card.place.as_str()),
        ("claude", "project")
    );
    assert_eq!(card.kind, Kind::Approval);
    assert_eq!(card.title, "Bash");
    assert_eq!(card.body, "touch same.txt && echo base");
    assert_eq!(card.parts[0].text, "このコマンドを実行してよいですか");
    let labels: Vec<&str> = card.parts[0]
        .choices
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(labels, ["許可", "拒否"]);
    assert_eq!(
        choice(&card, Effect::Allow),
        Some(("c1".into(), Level::Unlocked))
    );
    assert_eq!(
        choice(&card, Effect::Deny),
        Some(("c2".into(), Level::Locked))
    );
    assert_eq!(choice(&card, Effect::AllowMore), None);
    assert_eq!(card.reply, Reply::Unlocked);
    assert!(prepared.responder.is_answerable());
    assert_eq!(
        prepared.ask.evidence,
        "フォルダ: /home/user/project\nエージェントの説明: Create an empty file\n\n\
         touch same.txt && echo base"
    );

    let commit = decide(&card, Level::Unlocked, vec![pick(&["c1"])], None).unwrap();
    // The order of the members depends on how serde_json was built.
    let line = prepared.responder.respond(&commit).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({ "hookSpecificOutput": {
            "hookEventName": "PermissionRequest", "decision": { "behavior": "allow" },
        } })
    );
    let denied = output(&prepared, &card, vec![pick(&["c2"])], None);
    assert_eq!(denied["behavior"], "deny");
    assert!(denied["message"].as_str().unwrap().contains("denied"));
    let words = "いいえ。「rm」は使わず、\nまず `git status` を \"見て\" ください 🍵";
    let said = output(&prepared, &card, Vec::new(), Some(words));
    assert_eq!(said, json!({ "behavior": "deny", "message": words }));
    // A locked phone can deny, but neither allow nor speak.
    let locked = |answers, reply| decide(&card, Level::Locked, answers, reply);
    assert!(locked(vec![pick(&["c2"])], None).is_ok());
    assert_eq!(
        locked(vec![pick(&["c1"])], None),
        Err(Outcome::NeedsMoreTrust)
    );
    assert_eq!(locked(Vec::new(), Some("x")), Err(Outcome::NeedsMoreTrust));
}

#[test]
fn a_risky_or_long_command_needs_presence_and_says_why() {
    let (_, card) = ready(&call("Bash", json!({ "command": "sudo rm -rf /" })));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    assert_eq!(choice(&card, Effect::Deny).unwrap().1, Level::Locked);
    assert!(card.parts[0].text.contains("注意: 管理者"));

    let unsandboxed = json!({ "command": "ls", "dangerouslyDisableSandbox": true });
    let (prepared, card) = ready(&call("Bash", unsandboxed));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    assert!(prepared.ask.evidence.contains("サンドボックスの外"));

    let long = format!("echo {} ; echo end", "a".repeat(2_000));
    let (prepared, card) = ready(&call("Bash", json!({ "command": long })));
    assert!(card.body_cut);
    assert!(card.body.starts_with("echo a") && card.body.ends_with("; echo end"));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    assert!(prepared.ask.evidence.ends_with(&long));

    // Evidence that does not fit is cut, and that alone needs presence.
    let huge = json!({ "command": format!("echo {}", "a ".repeat(400_000)) });
    let (prepared, card) = ready(&call("Bash", huge));
    assert!(prepared.ask.evidence.contains(" … "));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
}

#[test]
fn arguments_that_are_not_understood_are_still_shown() {
    let input = json!({ "command": "ls", "timeout": 5, "new_field": { "a": "b\nc" } });
    let (prepared, _) = ready(&call("Bash", input));
    for rest in [
        "その他の引数: {",
        r#""new_field":{"a":"b\nc"}"#,
        r#""timeout":5"#,
    ] {
        assert!(prepared.ask.evidence.contains(rest));
    }
    // A description cannot pass for the command.
    let input = json!({ "command": "rm x", "description": "ok\n\nls" });
    let (prepared, card) = ready(&call("Bash", input));
    assert!(
        prepared
            .ask
            .evidence
            .contains("エージェントの説明: ok ls\n\nrm x")
    );
    assert_eq!(card.body, "rm x");
}

#[test]
fn an_edit_is_a_diff_with_line_numbers_when_the_file_is_known() {
    let payload = payload("Edit");
    assert_eq!(payload.changed_file(), Some("/home/user/project/app.py"));
    let (prepared, blind) = ready(&payload);
    assert_eq!(
        blind.body,
        "app.py\n@@\n-line_20 = 20\n-line_21 = 21\n+line_20 = 'twenty'\n+# 二十一は削除\n"
    );
    assert_eq!(blind.parts[0].text, "このファイルを変更してよいですか");
    assert_eq!(choice(&blind, Effect::Allow).unwrap().1, Level::Unlocked);
    assert!(
        prepared
            .ask
            .evidence
            .starts_with("--- app.py\n+++ app.py\n@@\n")
    );

    let file: String = (1..=40).map(|at| format!("line_{at} = {at}\n")).collect();
    let policy = Policy::default();
    let prepared = prepare_with(&payload, &policy, Some(&file)).unwrap();
    assert!(
        card(&prepared.ask)
            .body
            .contains("@@ -20,2 +20,2 @@\n-line_20 = 20\n")
    );
    assert_eq!(
        prepared.ask.evidence,
        "--- app.py\n+++ app.py\n@@ -17,8 +17,8 @@\n line_17 = 17\n line_18 = 18\n line_19 = 19\n\
         -line_20 = 20\n-line_21 = 21\n+line_20 = 'twenty'\n+# 二十一は削除\n\
         \x20line_22 = 22\n line_23 = 23\n line_24 = 24\n"
    );
    // The file changed, or holds the text twice: Claude will refuse the edit,
    // and the devices do not pretend to know the place.
    for file in ["other\n".to_owned(), format!("{file}{file}")] {
        let prepared = prepare_with(&payload, &policy, Some(&file)).unwrap();
        assert!(prepared.ask.evidence.contains("一致しません"));
        assert!(prepared.ask.evidence.contains("\n@@\n-line_20 = 20\n"));
    }
}

#[test]
fn several_edits_are_shown_together() {
    let payload = payload("MultiEdit");
    let (prepared, blind) = ready(&payload);
    assert!(blind.body.contains("-line_1 = 1\n+line_1 = 'one'\n"));
    assert!(blind.body.contains("すべて置き換えます\n@@\n-line\n+row\n"));
    assert!(prepared.responder.is_answerable());
    let file = "line_1 = 1\nline_2 = 2\n";
    let prepared = prepare_with(&payload, &Policy::default(), Some(file)).unwrap();
    let whole = "@@ -1,2 +1,2 @@\n-line_1 = 1\n-line_2 = 2\n+row_1 = 'one'\n+row_2 = 2\n";
    assert!(prepared.ask.evidence.ends_with(whole));

    let many: Vec<Value> = (0..300)
        .map(|at| json!({ "old_string": format!("a{at}"), "new_string": "b" }))
        .collect();
    let input = json!({ "file_path": "/home/user/project/x", "edits": many });
    let (prepared, card) = ready(&call("MultiEdit", input));
    assert!(prepared.ask.evidence.contains("一部だけ"));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
}

#[test]
fn a_replacement_cannot_grow_without_bounds() {
    let input = json!({
        "file_path": "/home/user/project/x", "old_string": "a",
        "new_string": "b".repeat(1 << 20), "replace_all": true,
    });
    let file = "a".repeat(1 << 20);
    let payload = call("Edit", input);
    let prepared = prepare_with(&payload, &Policy::default(), Some(&file)).unwrap();
    assert!(prepared.ask.evidence.contains("一致しません"));
    card(&prepared.ask);
}

#[test]
fn a_written_file_is_shown_in_full_or_as_a_diff() {
    let payload = payload("Write");
    let (prepared, blind) = ready(&payload);
    assert_eq!(blind.body, "new.md\n# 新しいファイル\n\nHello.\n");
    assert_eq!(blind.parts[0].text, "このファイルに書き込んでよいですか");
    let whole = "ファイル: new.md\n\n# 新しいファイル\n\nHello.\n";
    assert_eq!(prepared.ask.evidence, whole);
    let current = Some("# 新しいファイル\n\nBye.\n");
    let prepared = prepare_with(&payload, &Policy::default(), current).unwrap();
    let body = card(&prepared.ask).body;
    assert_eq!(body, "new.md\n@@ -3 +3 @@\n-Bye.\n+Hello.\n");
    let same = Some("# 新しいファイル\n\nHello.\n");
    let prepared = prepare_with(&payload, &Policy::default(), same).unwrap();
    assert!(card(&prepared.ask).body.contains("内容は変わりません"));
}

#[test]
fn files_outside_the_folder_or_run_later_need_presence() {
    for path in [
        "/etc/hosts",
        "/home/user/other/x",
        "/home/user/project/.git/hooks/pre-commit",
        "/home/user/project/.env",
        "/home/user/.claude/settings.json",
    ] {
        let inputs = [
            ("Write", json!({ "file_path": path, "content": "x" })),
            (
                "Edit",
                json!({ "file_path": path, "old_string": "x", "new_string": "y" }),
            ),
            (
                "NotebookEdit",
                json!({ "notebook_path": path, "new_source": "x" }),
            ),
        ];
        for (tool, input) in inputs {
            let (_, card) = ready(&call(tool, input));
            assert_eq!(
                choice(&card, Effect::Allow).unwrap().1,
                Level::Presence,
                "{path}"
            );
            assert!(card.parts[0].text.contains("注意: "));
        }
    }
}

#[test]
fn other_tools_name_themselves_and_their_target() {
    let expected = [
        (
            "NotebookEdit",
            "NotebookEdit",
            "study.ipynb\nセルを追加します: a1\nprint('こんにちは')\n",
            Level::Unlocked,
        ),
        (
            "WebFetch",
            "WebFetch",
            "https://example.com/api\nExtract the API endpoints",
            Level::Unlocked,
        ),
        (
            "WebSearch",
            "WebSearch",
            "react hooks best practices",
            Level::Unlocked,
        ),
        ("Read", "Read", "/etc/debian_version", Level::Unlocked),
        ("Monitor", "Monitor", "tail -f build.log", Level::Unlocked),
        (
            "mcp__labtools__echo",
            "labtools / echo",
            "{\n  \"text\": \"こんにちは\"\n}",
            Level::Unlocked,
        ),
    ];
    for (name, title, body, need) in expected {
        let (prepared, card) = ready(&payload(name));
        assert_eq!((card.title.as_str(), card.body.as_str()), (title, body));
        assert_eq!(choice(&card, Effect::Allow).unwrap().1, need, "{name}");
        let allowed = output(&prepared, &card, vec![pick(&["c1"])], None);
        assert_eq!(allowed, json!({ "behavior": "allow" }));
    }
    let (_, card) = ready(&payload("Agent"));
    assert!(card.body.contains("\"prompt\": \"Find all API endpoints\""));
    // Not a shell this program can read.
    let (_, card) = ready(&payload("PowerShell"));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    // Without Claude's own word for the server, the name tells it.
    let (_, card) = ready(&call("mcp__git_hub__delete_repo", json!({ "name": "x" })));
    assert_eq!(card.title, "git_hub / delete_repo");
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    let (_, card) = ready(&call(
        "Read",
        json!({ "file_path": "/home/user/.ssh/id_rsa" }),
    ));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
}

#[test]
fn a_plan_is_approved_by_echoing_it() {
    let payload = payload("ExitPlanMode");
    let (prepared, card) = ready(&payload);
    assert_eq!(card.kind, Kind::Plan);
    assert_eq!(card.title, "計画");
    assert!(card.body.starts_with("# 計画: 設定の読み込みを直す"));
    let labels: Vec<&str> = card.parts[0]
        .choices
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(labels, ["計画どおり進める", "計画を練り直す"]);
    let allowed = output(&prepared, &card, vec![pick(&["c1"])], None);
    assert_eq!(
        allowed,
        json!({
            "behavior": "allow",
            "updatedInput": payload.input,
            "updatedPermissions": [
                { "type": "setMode", "mode": "default", "destination": "session" }
            ],
        })
    );
    let kept = output(&prepared, &card, vec![pick(&["c2"])], None);
    assert!(kept["message"].as_str().unwrap().contains("keep planning"));
    let said = output(&prepared, &card, Vec::new(), Some("テストを先に"));
    assert_eq!(
        said,
        json!({ "behavior": "deny", "message": "テストを先に" })
    );

    // A long one says that there is more of it, and may be approved all the same.
    let long = "1. 直す\n".repeat(400);
    let (_, card) = ready(&call("ExitPlanMode", json!({ "plan": long })));
    assert!(card.body_cut && card.parts[0].text.contains("計画の全文はアプリにあります"));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Unlocked);

    // A plan nobody can see cannot be approved from here.
    let (prepared, card) = ready(&call("ExitPlanMode", json!({})));
    assert_eq!(choice(&card, Effect::Allow), None);
    let denied = output(&prepared, &card, vec![pick(&["c2"])], None);
    assert_eq!(denied["behavior"], "deny");
}

#[test]
fn one_question_takes_an_option_or_own_words() {
    let payload = payload("AskUserQuestion.single");
    let (prepared, card) = ready(&payload);
    assert_eq!(card.kind, Kind::Choice);
    assert_eq!(card.title, "質問");
    let part = &card.parts[0];
    assert_eq!(
        (part.header.as_str(), part.multi, part.custom),
        ("DB", false, true)
    );
    assert_eq!(part.text, "どのデータベースを使いますか?");
    assert_eq!(part.choices[2].label, "何も使わない");
    assert_eq!(
        card.body,
        "1. PostgreSQL: Server database, best for concurrent writers\n\
         2. SQLite: One file, no server\n3. 何も使わない: メモリ上だけに保存する"
    );
    assert!(
        part.choices
            .iter()
            .all(|c| c.effect == Effect::Pick && c.need == Level::Locked)
    );
    let answered = |decision: Value| {
        assert_eq!(decision["behavior"], "allow");
        let input = decision["updatedInput"].as_object().unwrap();
        assert_eq!(input["questions"], payload.input["questions"]);
        assert_eq!(input.len(), 2);
        input["answers"].clone()
    };
    let question = "どのデータベースを使いますか?";
    let picked = answered(output(&prepared, &card, vec![pick(&["c2"])], None));
    assert_eq!(picked, json!({ question: "SQLite" }));
    let words = "Redis で、\n「小さく」始める";
    let said = answered(output(&prepared, &card, vec![say(words)], None));
    assert_eq!(said, json!({ question: words }));
    let replied = answered(output(&prepared, &card, Vec::new(), Some(words)));
    assert_eq!(replied, json!({ question: words }));
    let two = decide(&card, Level::Presence, vec![pick(&["c1", "c2"])], None);
    assert_eq!(two, Err(Outcome::NotOffered));
}

#[test]
fn several_answers_keep_the_order_of_the_options() {
    let (prepared, card) = ready(&payload("AskUserQuestion.multi"));
    assert!(card.parts[0].multi);
    let question = "Which checks should run before each commit?";
    let mut answer = pick(&["c4", "c1"]);
    let picked = output(&prepared, &card, vec![answer.clone()], None);
    let expected = json!({ question: "Unit tests, 型検査" });
    assert_eq!(picked["updatedInput"]["answers"], expected);
    answer.text = Some("日本語の校正も".to_owned());
    let picked = output(&prepared, &card, vec![answer], None);
    let expected = json!({ question: "Unit tests, 型検査, 日本語の校正も" });
    assert_eq!(picked["updatedInput"]["answers"], expected);
}

#[test]
fn several_questions_are_answered_at_once() {
    let (prepared, card) = ready(&payload("AskUserQuestion.several"));
    assert_eq!(card.parts.len(), 3);
    assert_eq!(card.reply, Reply::None);
    assert!(card.body.starts_with("【Language】\n1. Rust: Memory safe"));
    let answers = vec![pick(&["c1"]), pick(&["c5", "c3"]), say("来週")];
    let decision = output(&prepared, &card, answers, None);
    assert_eq!(
        decision["updatedInput"]["answers"],
        json!({
            "Which language?": "Rust",
            "Which outputs, if any?": "JSON, HTML",
            "いつ公開しますか?": "来週",
        })
    );
    // An option of another part, and a part left out.
    let wrong = vec![pick(&["c3"]), pick(&["c3"]), pick(&["c6"])];
    assert_eq!(
        decide(&card, Level::Presence, wrong, None),
        Err(Outcome::NotOffered)
    );
    let short = vec![pick(&["c1"])];
    assert_eq!(
        decide(&card, Level::Presence, short, None),
        Err(Outcome::NotOffered)
    );
}

#[test]
fn an_answer_that_was_already_there_is_replaced() {
    let mut payload = payload("AskUserQuestion.single");
    payload.input["answers"] = json!({ "x": "y" });
    payload.input["metadata"] = json!({ "source": "z" });
    let (prepared, card) = ready(&payload);
    let input = &output(&prepared, &card, vec![pick(&["c1"])], None)["updatedInput"];
    assert_eq!(
        input["answers"],
        json!({ "どのデータベースを使いますか?": "PostgreSQL" })
    );
    assert_eq!(input["metadata"], json!({ "source": "z" }));
}

#[test]
fn questions_without_a_clear_answer_are_only_shown() {
    let option = |label: &str| json!({ "label": label, "description": "" });
    let ask = |question: &str, labels: &[&str], multi: bool| {
        let options: Vec<Value> = labels.iter().map(|label| option(label)).collect();
        json!({ "question": question, "header": "h", "options": options, "multiSelect": multi })
    };
    let long = |end: &str| format!("{}{}{end}", "a".repeat(80), "b".repeat(200));
    let unclear = [
        // Claude files answers by question text.
        json!([ask("A?", &["1", "2"], false), ask("A?", &["1", "2"], false)]),
        json!([ask("A?", &["1", "1"], false)]),
        // These look the same on a device.
        json!([ask("A?", &["1", " 1 "], false)]),
        json!([ask("A?", &["\u{202e}", "\u{202d}"], false)]),
        json!([ask("A?", &["", "1"], false)]),
        json!([ask("A?", &["\u{3000}", "1"], false)]),
        json!([ask("A?", &[], false)]),
        json!([ask(" ", &["1", "2"], false)]),
        // "a, b" could be one option or two.
        json!([ask("A?", &["a", "b", "a, b"], true)]),
        json!([ask(
            "A?",
            &["1", "2", "3", "4", "5", "6", "7", "8", "9"],
            false
        )]),
        json!(vec![ask("A?", &["1", "2"], false); 5]),
        json!([]),
        json!("text"),
        json!([{ "question": "A?" }]),
        json!([{ "question": "A?", "options": "x" }]),
        json!([{ "question": 5, "options": [] }]),
        json!([ask("A?", &[&long("x"), &long("x")], false)]),
        Value::Null,
    ];
    for questions in unclear {
        let payload = call("AskUserQuestion", json!({ "questions": questions }));
        let (prepared, card) = ready(&payload);
        assert!(!prepared.responder.is_answerable(), "{questions}");
        assert!(
            card.parts
                .iter()
                .all(|part| part.choices.is_empty() && !part.custom)
        );
        assert_eq!(card.reply, Reply::None);
        assert!(card.body.starts_with("この質問は端末で答えてください。"));
        let any = decide(&card, Level::Presence, vec![pick(&["c1"])], None);
        assert_eq!(any, Err(Outcome::NotOffered));
    }
    let clear = [
        json!([ask("A?", &["a", "b", "a, c"], true)]),
        json!([ask("A?", &["a", "b", "a, b"], false)]),
        json!([ask("A?", &["1", "2"], false), ask("B?", &["1", "2"], false)]),
        // Cut in the middle, but still different.
        json!([ask("A?", &[&long("x"), &long("y")], false)]),
    ];
    for questions in clear {
        let payload = call("AskUserQuestion", json!({ "questions": questions }));
        assert!(ready(&payload).0.responder.is_answerable(), "{questions}");
    }
}

#[test]
fn a_responder_refuses_what_it_did_not_offer() {
    let (prepared, card) = ready(&payload("Bash"));
    let good = decide(&card, Level::Presence, vec![pick(&["c1"])], None).unwrap();
    let answers = [
        vec![],
        vec![pick(&[])],
        vec![pick(&["c3"])],
        vec![pick(&["c1", "c2"])],
        vec![pick(&["c1"]), pick(&["c1"])],
        vec![say("x")],
    ];
    for answers in answers {
        let mut commit = good.clone();
        commit.answers = answers;
        assert_eq!(
            prepared.responder.respond(&commit),
            Err(Error::Shape("answer"))
        );
    }
    let mut both = good.clone();
    both.reply = Some("x".to_owned());
    assert!(prepared.responder.respond(&both).is_err());

    let (questions, card) = ready(&payload("AskUserQuestion.several"));
    assert!(questions.responder.respond(&good).is_err());
    let answers = vec![pick(&["c1"]), pick(&["c3"]), pick(&["c6"])];
    let good = decide(&card, Level::Presence, answers, None).unwrap();
    for (part, wrong) in [
        (0, pick(&["c1", "c2"])),
        (0, pick(&[])),
        (1, pick(&["c3", "c3"])),
        (2, pick(&["c1"])),
    ] {
        let mut commit = good.clone();
        commit.answers[part] = wrong;
        assert!(questions.responder.respond(&commit).is_err());
    }
}

#[test]
fn some_requests_must_not_be_held() {
    let held = |payload: &Payload| must_not_hold(payload);
    assert_eq!(held(&payload("Bash.subagent")), Some(Reason::Subagent));
    assert_eq!(held(&payload("Stop")), Some(Reason::OtherEvent));
    assert!(prepare(&payload("Stop"), &Policy::default()).is_err());
    let mut quiet = payload("Bash");
    quiet.mode = "dontAsk".to_owned();
    assert_eq!(held(&quiet), Some(Reason::NoPrompt));
    // A subagent's question can still be shown.
    let (prepared, _) = ready(&payload("Bash.subagent"));
    assert!(prepared.responder.is_answerable());
}

#[test]
fn hostile_input_is_refused_or_shown_safely() {
    let policy = Policy::default();
    assert_eq!(
        Payload::parse(&vec![b' '; MAX_PAYLOAD + 1]),
        Err(Error::Size("hook input"))
    );
    let deep = format!(
        r#"{{"hook_event_name":"PermissionRequest","tool_name":"X","tool_input":{}{}}}"#,
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    for refused in [
        b"".as_slice(),
        b"null",
        b"[]",
        b"{}",
        br#"{"hook_event_name":5}"#,
        br#"{"hook_event_name":"PermissionRequest","tool_name":["Bash"]}"#,
        br#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","agent_id":7}"#,
        b"{\"hook_event_name\":\"\xff\"}",
        deep.as_bytes(),
    ] {
        assert_eq!(Payload::parse(refused), Err(Error::Json));
    }
    let tools = [
        "Bash",
        "Edit",
        "MultiEdit",
        "Write",
        "NotebookEdit",
        "WebFetch",
        "WebSearch",
        "Read",
        "ExitPlanMode",
        "AskUserQuestion",
        "mcp__a__b",
        "mcp__",
        "PowerShell",
        "Whatever",
        "\0\u{202e}",
    ];
    let wrong = [
        Value::Null,
        json!([]),
        json!("text"),
        json!(1e300),
        json!({ "command": 5, "file_path": [], "content": {}, "plan": 1, "url": null, "questions": 2 }),
        json!({ "file_path": "/x", "old_string": "a" }),
        json!({ "file_path": "/x", "old_string": "a", "new_string": "b", "replace_all": "yes" }),
        json!({ "file_path": "/x", "edits": [1, 2] }),
        json!({ "file_path": "/x", "edits": [] }),
    ];
    for tool in tools {
        for input in &wrong {
            let (_, card) = ready(&call(tool, input.clone()));
            let changes = ["Bash", "Edit", "MultiEdit", "Write", "NotebookEdit"];
            if changes.contains(&tool) {
                assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
            }
        }
        for text in hostile_texts() {
            let option = json!({ "label": text, "description": text, "preview": text });
            let input = json!({
                "command": text, "description": text, "file_path": text, "notebook_path": text,
                "old_string": text, "new_string": format!("{text}x"), "content": text, "plan": text,
                "url": text, "prompt": text, "query": text, "pattern": text, "new_source": text,
                "questions": [{ "question": text, "header": text, "options": [option, { "label": "b" }] }],
            });
            let mut payload = call(tool, input);
            payload.folder.clone_from(&text);
            let prepared = prepare_with(&payload, &policy, Some(&text)).unwrap();
            card(&prepared.ask);
            assert!(!format!("{payload:?}{:?}", prepared.responder).contains("command"));
        }
    }
}

#[test]
fn one_field_may_fill_the_whole_input() {
    let fields = [
        ("Bash", "command"),
        ("Write", "content"),
        ("Edit", "new_string"),
        ("ExitPlanMode", "plan"),
        ("mcp__a__b", "x"),
    ];
    for text in ["x".repeat(1 << 20), "\n\u{202e}".repeat(1 << 18)] {
        for (tool, field) in fields {
            let mut input = json!({ "file_path": "/home/user/project/x", "old_string": "a" });
            input[field] = json!(text);
            let (prepared, card) = ready(&call(tool, input));
            assert!(card.body_cut);
            assert!(prepared.ask.evidence.contains(" … "));
            // The plan too, but only because its tool has other arguments here.
            assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
        }
        let option = json!({ "label": text });
        let question = json!({ "question": text, "options": [option, { "label": "b" }] });
        let (prepared, card) = ready(&call("AskUserQuestion", json!({ "questions": [question] })));
        assert!(card.body_cut);
        // The device shows the start and the end; the agent gets its own words.
        let answers =
            &output(&prepared, &card, vec![pick(&["c1"])], None)["updatedInput"]["answers"];
        assert_eq!(answers[&text], text);
    }
}

#[test]
fn a_carriage_return_cannot_forge_a_line_of_a_diff() {
    let input = json!({
        "file_path": "/home/user/project/x", "old_string": "a", "new_string": "b\r+innocent",
    });
    let (_, card) = ready(&call("Edit", input));
    assert_eq!(card.body, "x\n@@\n-a\n+b␍+innocent\n");
    let input =
        json!({ "file_path": "/home/user/project/x\n+y", "old_string": "a", "new_string": "b" });
    let (_, card) = ready(&call("Edit", input));
    assert!(card.body.starts_with("x␊+y\n@@\n"));
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
}
