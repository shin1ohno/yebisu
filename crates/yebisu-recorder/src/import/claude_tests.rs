use crate::import::{
    FactKind, Outcome, PullAct, Question, TurnEnd, Voice,
    test_support::{Home, Kept, SESSION, answer, claude_row, result, run, typed},
};
use serde_json::json;
use yebisu_recall::model::Moment;

fn import(rows: &[String]) -> Kept {
    let home = Home::new();
    home.write(&home.claude(&format!("{SESSION}.jsonl")), rows.concat());
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.damaged, pass.unreadable), (0, 0));
    kept
}

fn command(text: &str, outcome: Outcome) -> impl Fn(&&FactKind) -> bool {
    move |fact| matches!(fact, FactKind::Command { text: t, outcome: o, .. } if t == text && *o == outcome)
}

#[test]
fn a_conversation_becomes_text_and_facts() {
    let text = |text: &str| json!([{ "type": "text", "text": text }]);
    let kept = import(&[
        typed(1, "直してください\nplease"),
        answer(
            2,
            Some("tool_use"),
            json!([{ "type": "thinking", "thinking": "hidden" }]),
        ),
        answer(2, Some("tool_use"), text("I will look.")),
        run(3, "t1", "git commit -m 'fix: 直す'"),
        result(4, "t1", false, "[main 1a2b3c4] fix: 直す\n 1 file changed"),
        run(5, "t2", "cargo test"),
        result(6, "t2", true, "Exit code 101\ntest failed"),
        answer(
            7,
            Some("end_turn"),
            text("Done, see https://github.com/o/r/pull/7"),
        ),
    ]);
    assert_eq!(kept.texts(Voice::Human), ["直してください", "please"]);
    assert_eq!(
        kept.texts(Voice::Assistant),
        ["I will look.", "Done, see https://github.com/o/r/pull/7"]
    );
    assert_eq!(
        kept.texts(Voice::ToolInput),
        ["git commit -m 'fix: 直す'", "Do it", "cargo test", "Do it"]
    );
    assert_eq!(
        kept.texts(Voice::ToolOutput),
        [
            "[main 1a2b3c4] fix: 直す",
            " 1 file changed",
            "Exit code 101",
            "test failed"
        ]
    );
    let began = |second: u64| Moment(1_797_760_800_500 + second * 1000);
    let said = |text: &str| FactKind::Said { text: text.into() };
    assert_eq!(
        kept.kinds(),
        [
            &FactKind::Prompt {
                text: "直してください please".into()
            },
            &said("I will look."),
            &FactKind::Command {
                text: "git commit -m 'fix: 直す'".into(),
                began: began(3),
                outcome: Outcome::Succeeded,
                output: vec!["[main 1a2b3c4] fix: 直す".into(), " 1 file changed".into()],
            },
            &FactKind::Commit {
                hash: Some("1a2b3c4".into()),
                subject: "fix: 直す".into()
            },
            &FactKind::Command {
                text: "cargo test".into(),
                began: began(5),
                outcome: Outcome::Failed(Some(101)),
                output: vec!["Exit code 101".into(), "test failed".into()],
            },
            &said("Done, see https://github.com/o/r/pull/7"),
            &FactKind::PullRequest {
                pull: "https://github.com/o/r/pull/7".into(),
                act: PullAct::Named
            },
            &FactKind::TurnEnded {
                turn: 1,
                how: TurnEnd::Finished,
                text: String::new()
            },
        ]
    );
    let places: Vec<_> = kept.facts.iter().map(|fact| fact.place.at).collect();
    assert_eq!(places[2], began(4));
    assert!(places.is_sorted());
}

#[test]
fn what_the_program_writes_in_the_persons_name_is_told_apart() {
    let kept = import(&[
        claude_row(
            "user",
            1,
            json!({ "isMeta": true, "message": { "content": "a skill" } }),
        ),
        claude_row(
            "user",
            1,
            json!({ "isCompactSummary": true, "message": { "content": "a summary" } }),
        ),
        typed(
            2,
            "<system-reminder>\nbe good\n</system-reminder>\n\n real words ",
        ),
        typed(
            3,
            "<command-message>x</command-message>\n<command-name>/review</command-name>\n<command-args>42 now</command-args>",
        ),
        typed(
            4,
            "<local-command-stdout>Set model to \u{1b}[1mOpus\u{1b}[22m</local-command-stdout>",
        ),
        typed(5, "<bash-input>ls</bash-input>"),
        typed(
            6,
            "<bash-stdout>Cargo.toml</bash-stdout><bash-stderr></bash-stderr>",
        ),
        typed(7, "<b>bold</b> is not a block"),
        typed(8, "[Request interrupted by user for tool use]"),
        claude_row(
            "system",
            9,
            json!({ "subtype": "informational", "content": "Tip: rest" }),
        ),
    ]);
    assert_eq!(
        kept.texts(Voice::Human),
        [
            "real words",
            "/review 42 now",
            "! ls",
            "<b>bold</b> is not a block"
        ]
    );
    assert_eq!(
        kept.texts(Voice::ToolOutput),
        ["Set model to Opus", "Cargo.toml"]
    );
    assert_eq!(
        kept.texts(Voice::Notice),
        ["[Request interrupted by user for tool use]", "Tip: rest"]
    );
    let end = kept.kinds().into_iter().next_back();
    assert!(matches!(
        end,
        Some(FactKind::TurnEnded {
            how: TurnEnd::Interrupted,
            ..
        })
    ));
}

#[test]
fn whatever_a_tool_gets_and_gives_is_text() {
    let edit = json!([{ "type": "tool_use", "id": "e", "name": "Edit", "input": {
        "file_path": "/work/a.rs", "old_string": "let a = 1;\nlet b = 2;", "new_string": "let c = 3;",
        "replace_all": false,
    }}]);
    let other = json!([{ "type": "tool_use", "id": "o", "name": "mcp__x__do", "input": {
        "password": "short one", "labels": ["bug", "ui"], "deep": { "er": { "n": 12, "none": null } },
    }}]);
    let blocks = json!([{ "type": "tool_result", "tool_use_id": "o", "content": [
        { "type": "text", "text": "first\nblock" },
        { "type": "image", "source": { "type": "base64", "data": "AAAA" } },
        { "type": "tool_reference", "tool_name": "WebFetch" },
        { "type": "resource", "resource": { "uri": "x", "text": "inside" } },
    ]}]);
    let kept = import(&[
        answer(1, Some("tool_use"), edit),
        result(2, "e", false, "updated"),
        answer(3, Some("tool_use"), other),
        claude_row("user", 4, json!({ "message": { "content": blocks } })),
    ]);
    // The rows here are written with sorted names.
    let mut input = kept.texts(Voice::ToolInput);
    input.sort_unstable();
    assert_eq!(
        input,
        [
            "/work/a.rs",
            "labels: bug",
            "labels: ui",
            "let a = 1;",
            "let b = 2;",
            "let c = 3;",
            "n: 12",
            "password: short one",
            "replace_all: false",
        ]
    );
    assert_eq!(
        kept.texts(Voice::ToolOutput),
        ["updated", "first", "block", "WebFetch", "inside"]
    );
    // Only commands are told as facts.
    assert!(kept.facts.is_empty());
}

/// What one row with this tool input adds: its lines and the bytes in them.
fn told(input: &str) -> (Vec<String>, u64, Kept, crate::import::Pass) {
    let block = json!([{ "type": "tool_use", "id": "i", "name": "x", "input": "HERE" }]);
    let row = answer(1, Some("tool_use"), block).replace("\"HERE\"", input);
    let home = Home::new();
    home.write(&home.claude(&format!("{SESSION}.jsonl")), row);
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    let lines = kept.texts(Voice::ToolInput);
    let lines = lines.into_iter().map(str::to_owned).collect();
    (lines, pass.text, kept, pass)
}

#[test]
fn names_do_not_multiply_a_list() {
    // A name longer than any is a text of its own, and its end stays a name.
    let name = "k".repeat(500) + "_token";
    let (lines, ..) = told(&format!("{{\"{name}\":[\"one\",\"abcdefgh\"]}}"));
    let end = &name[name.len() - 40..];
    assert_eq!(
        lines,
        [
            name.clone(),
            format!("{end}: one"),
            format!("{end}: abcdefgh")
        ]
    );
    // One of many words is as long as people ask, and is not cut in the middle.
    let name = "Which of the databases should this project use";
    let (lines, ..) = told(&format!("{{\"{name}\":\"the first\"}}"));
    assert_eq!(lines, [format!("{name}: the first")]);

    for (name, items) in [(50_000, 4000), (40, 90_000)] {
        for item in ["\"a\"", "\"abcd\"", "[\"a\"]", "{\"a\":\"b\"}"] {
            let list = vec![item; items].join(",");
            let input = format!("{{\"{}\":[{list}]}}", "k".repeat(name));
            let (lines, bytes, _, pass) = told(&input);
            assert!(
                bytes < 3 * input.len() as u64 + (64 << 10),
                "{name} {item}: {bytes}"
            );
            // Nothing of it is missing, but for the names.
            assert!(lines.len() >= items && pass.damaged == 0, "{name} {item}");
        }
    }
}

#[test]
fn a_list_of_secrets_never_loses_its_name() {
    use crate::import::{
        Mask,
        test_support::{Home, ok, whole},
    };
    /// Hides what stands behind this name, as the rules on labels do.
    struct Labels;
    impl Mask for Labels {
        fn mask(&self, text: &str) -> String {
            let hide = |line: &str| match line.split_once("api_token: ") {
                Some((before, value)) if value.trim().len() >= 8 => {
                    format!("{before}api_token: [MASKED]\n")
                }
                _ => line.to_owned(),
            };
            text.split_inclusive('\n').map(hide).collect()
        }
    }
    let name = "x".repeat(100) + "_api_token";
    let list = vec!["\"hush-hush\""; 60_000].join(",");
    let block = json!([{ "type": "tool_use", "id": "i", "name": "x", "input": "HERE" }]);
    let row = answer(1, Some("tool_use"), block);
    let row = row.replace(
        "\"HERE\"",
        &format!("{{\"{name}\":[{list}],\"z\":\"end\"}}"),
    );
    let home = Home::new();
    home.write(&home.claude(&format!("{SESSION}.jsonl")), &row);
    let mut kept = Kept::default();
    let pass = ok(home.importer().pass(&Labels, &mut kept, whole()));
    let lines = kept.texts(Voice::ToolInput);
    assert!(!kept.everything().contains("hush"));
    assert!(lines.contains(&"z: end") && lines.len() > 5000);
    // What found no room is told as missing.
    assert_eq!(pass.damaged, 1);
    assert_eq!(kept.unread(), [(0, Some(row.len() as u64))]);
}

#[test]
fn half_a_character_in_a_name_hides_nothing() {
    let (lines, ..) = told(r#"{"a":"first","\ud800":"second","zz":"third"}"#);
    assert_eq!(lines, ["a: first", "\u{fffd}: second", "zz: third"]);
}

#[test]
fn a_part_that_is_not_what_it_should_be_is_told() {
    let row = |content: &str| {
        let row = typed(1, "HERE");
        row.replace("\"HERE\"", content)
    };
    let twice = r#"[{"type":"text","text":"one","text":"two"},{"type":"text","text":"three"}]"#;
    let home = Home::new();
    let rows = [row(twice), row(r#"[7]"#), row("null"), row(r#""fine""#)];
    home.write(&home.claude(&format!("{SESSION}.jsonl")), rows.concat());
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!(kept.texts(Voice::Human), ["three", "fine"]);
    assert_eq!((pass.damaged, kept.unread().len()), (2, 2));
}

#[test]
fn an_output_whose_file_is_gone_is_read_from_the_record() {
    let home = Home::new();
    let whole: Vec<String> = (0..3000).map(|n| format!("row {n} あ")).collect();
    let folder = format!("{SESSION}/tool-results");
    let row = |second: u32, name: &str, result: serde_json::Value| {
        let path = home.claude(&format!("{folder}/{name}"));
        let preview = whole[..20].join("\n");
        let text = format!(
            "<persisted-output>\nOutput too large (31.2KB). Full output saved to: {}\n\n\
             Preview (first 2KB):\n{preview}\n...\n</persisted-output>",
            path.display()
        );
        let block = json!([{ "type": "tool_result", "tool_use_id": name, "content": text }]);
        let mut row = json!({ "message": { "content": block } });
        if !result.is_null() {
            row["toolUseResult"] = result;
        }
        claude_row("user", second, row)
    };
    let kept_part = whole[..1000].join("\n");
    let size = whole.join("\n").len();
    let beside = |name: &str| {
        json!({ "stdout": kept_part, "stderr": "oh\n", "persistedOutputSize": size,
            "persistedOutputPath": home.claude(&format!("{folder}/{name}")) })
    };
    let rows = [
        row(1, "there.txt", beside("there.txt")),
        row(2, "gone.txt", beside("gone.txt")),
        row(3, "nobody-knows.txt", json!(null)),
        // A command that printed a part of another session's record, and one
        // that printed it somewhere in the middle.
        result(
            4,
            "x",
            false,
            "<persisted-output>\nsaved to: /a/tool-results/b.txt",
        ),
        result(5, "x", false, "see <persisted-output>\nsaved to: gone.txt"),
    ];
    home.write(&home.claude(&format!("{SESSION}.jsonl")), rows.concat());
    home.write(
        &home.claude(&format!("{folder}/there.txt")),
        whole.join("\n"),
    );
    let mut kept = Kept::default();
    assert_eq!(home.pass(&mut kept).damaged, 0);
    let session = kept.begun[0].0;
    let from = |seq: usize| {
        let lines = kept.lines.iter();
        let here =
            lines.filter(|(_, line)| line.place.uid == session && line.place.seq == seq as u64);
        here.map(|(_, line)| line.text.as_str()).collect::<Vec<_>>()
    };
    let (second, third) = (rows[0].len(), rows[0].len() + rows[1].len());
    assert_eq!(from(0).len(), 25);
    // Each line once: the first twenty are in the preview.
    let mut lines = from(second);
    assert_eq!(lines.len(), 25 + 980 + 1);
    lines.retain(|line| line.starts_with("row "));
    assert_eq!(lines, whole[..1000].iter().collect::<Vec<_>>());
    let missing = (size - kept_part.len() - 3) as u64;
    assert_eq!(
        kept.unread(),
        [(second as u64, Some(missing)), (third as u64, None)]
    );
}

#[test]
fn a_command_ends_as_the_record_says() {
    let notice = |id: &str, status: &str, summary: &str| {
        format!(
            "<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>{id}</tool-use-id>\n\
             <status>{status}</status>\n<summary>{summary}</summary>\n</task-notification>"
        )
    };
    let attached = |second, text: String| {
        let attachment = json!({
            "type": "queued_command", "prompt": text, "commandMode": "task-notification",
        });
        claude_row("attachment", second, json!({ "attachment": attachment }))
    };
    let stopped = json!([{
        "type": "tool_result", "tool_use_id": "5", "is_error": false, "content": "part",
    }]);
    let kept = import(&[
        run(1, "1", "refused"),
        result(
            2,
            "1",
            true,
            "The user doesn't want to proceed with this tool use.",
        ),
        run(3, "2", "timed out"),
        result(4, "2", true, "Command timed out after 2m"),
        run(5, "3", "sleep"),
        result(
            6,
            "3",
            false,
            "Command running in background with ID: b1. Output is",
        ),
        attached(
            7,
            notice(
                "3",
                "failed",
                "Background command \"sleep\" failed with exit code 9",
            ),
        ),
        run(8, "4", "serve"),
        result(
            9,
            "4",
            false,
            "Command running in background with ID: b2. Output is",
        ),
        typed(
            10,
            &notice(
                "4",
                "completed",
                "Background command \"serve\" completed (exit code 0)",
            ),
        ),
        run(11, "5", "stopped"),
        claude_row(
            "user",
            12,
            json!({
                "message": { "content": stopped }, "toolUseResult": { "interrupted": true },
            }),
        ),
        run(13, "6", "still running"),
    ]);
    let facts = kept.kinds();
    for expected in [
        ("refused", Outcome::Refused),
        ("timed out", Outcome::Failed(None)),
        ("sleep", Outcome::Failed(Some(9))),
        ("serve", Outcome::Succeeded),
        ("stopped", Outcome::Interrupted),
    ] {
        let count = facts
            .iter()
            .copied()
            .filter(|fact| command(expected.0, expected.1)(fact));
        assert_eq!(count.count(), 1, "{expected:?} in {facts:?}");
    }
    let commands = facts
        .iter()
        .filter(|fact| matches!(fact, FactKind::Command { .. }));
    assert_eq!(commands.count(), 5);
    assert!(
        kept.texts(Voice::Notice)
            .contains(&"<status>failed</status>")
    );
}

#[test]
fn questions_limits_and_turns() {
    let question = json!([{ "type": "tool_use", "id": "q", "name": "AskUserQuestion", "input": {
        "questions": [{ "question": "どちらにしますか?", "options": [{ "label": "A" }] }],
    }}]);
    let plan = json!([{ "type": "tool_use", "id": "p", "name": "ExitPlanMode",
        "input": { "plan": "1. read\n2. write" } }]);
    let limit = json!({
        "isApiErrorMessage": true, "error": "rate_limit",
        "message": { "id": "x", "stop_reason": "stop_sequence", "content": [
            { "type": "text", "text": "You've hit your limit · resets 3pm" },
        ]},
    });
    let error = json!({
        "isApiErrorMessage": true, "error": "server_error",
        "message": { "id": "y", "content": [{ "type": "text", "text": "API Error: 500" }] },
    });
    let kept = import(&[
        typed(1, "go"),
        answer(2, Some("tool_use"), question),
        result(3, "q", false, "User has answered your questions"),
        answer(4, Some("tool_use"), plan),
        claude_row("assistant", 5, limit),
        typed(6, "again"),
        claude_row("assistant", 7, error),
        typed(8, "once more"),
        // Older versions wrote no reason, only that the turn took a while.
        answer(9, None, json!([{ "type": "text", "text": "ok" }])),
        claude_row(
            "system",
            10,
            json!({ "subtype": "turn_duration", "durationMs": 5 }),
        ),
    ]);
    let end = |turn, how, text: &str| FactKind::TurnEnded {
        turn,
        how,
        text: text.into(),
    };
    let facts: Vec<_> = kept
        .kinds()
        .into_iter()
        .filter(|fact| !matches!(fact, FactKind::Prompt { .. } | FactKind::Said { .. }))
        .collect();
    assert_eq!(
        facts,
        [
            &FactKind::Asked {
                questions: vec![Question {
                    text: "どちらにしますか?".into(),
                    choices: vec!["A".into()],
                }]
            },
            &FactKind::Answered {
                text: "User has answered your questions".into()
            },
            &FactKind::Asked {
                questions: vec![Question {
                    text: "Plan: 1. read 2. write".into(),
                    choices: Vec::new(),
                }]
            },
            &end(1, TurnEnd::Limit, "You've hit your limit · resets 3pm"),
            &end(2, TurnEnd::Failed, "API Error: 500"),
            &end(3, TurnEnd::Finished, ""),
        ]
    );
}

#[test]
fn the_last_words_of_a_sub_agent_end_its_work() {
    let home = Home::new();
    let path = format!("{SESSION}/subagents/workflows/wf_1/agent-a1.jsonl");
    let back = json!([{ "type": "tool_use", "id": "h", "name": "SubagentHandback",
        "input": { "message": "all 7 tests pass" } }]);
    let rows = [
        typed(1, "do the task"),
        answer(2, Some("tool_use"), back),
        result(3, "h", false, "delivered"),
    ];
    home.write(&home.claude(&path), rows.concat());
    let meta = json!({ "agentType": "workflow-subagent", "description": "the task" });
    home.write(
        &home.claude(&path.replace(".jsonl", ".meta.json")),
        meta.to_string(),
    );
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let ends = kept.kinds();
    assert!(matches!(
        ends[1..],
        [
            FactKind::Said { text },
            FactKind::TurnEnded { turn: 1, how: TurnEnd::Finished, .. },
        ] if text == "all 7 tests pass"
    ));
    let (_, record, _) = &kept.begun[0];
    assert_eq!(record.name.as_deref(), Some("the task"));
    let session = SESSION.trim_start_matches("-work/");
    assert_eq!(record.parent, Some(format!("{session}.jsonl")));
    assert_eq!(record.labels["kind"], "sub_agent");
}

#[test]
fn sub_agents_inside_an_old_record_do_not_move_its_turns() {
    let aside = |row: String| row.replace("\"cwd\"", "\"isSidechain\":true,\"cwd\"");
    let kept = import(&[
        typed(1, "main"),
        aside(typed(2, "sub task")),
        aside(run(3, "s", "ls")),
        aside(result(4, "s", true, "Exit code 1")),
        aside(answer(
            5,
            Some("end_turn"),
            json!([{ "type": "text", "text": "sub done" }]),
        )),
    ]);
    assert_eq!(kept.texts(Voice::Human), ["main", "sub task"]);
    assert_eq!(kept.texts(Voice::Assistant), ["sub done"]);
    assert_eq!(kept.facts.len(), 1);
}

#[test]
fn a_title_is_the_best_one_there_is() {
    let title =
        |name: &str, text: &str| format!("{}\n", json!({ "type": name, name_of(name): text }));
    fn name_of(kind: &str) -> &'static str {
        match kind {
            "custom-title" => "customTitle",
            "ai-title" => "aiTitle",
            _ => "summary",
        }
    }
    let name = |kept: &Kept| kept.records.last().and_then(|record| record.name.clone());
    let first = typed(1, &format!("  first\n words {}", "x".repeat(200)));
    let kept = import(std::slice::from_ref(&first));
    assert!(name(&kept).is_some_and(|n| n.starts_with("first words x") && n.len() == 120));
    let kept = import(&[
        first.clone(),
        title("summary", "a summary"),
        title("ai-title", "made"),
    ]);
    assert_eq!(name(&kept).as_deref(), Some("made"));
    let kept = import(&[
        title("custom-title", "mine"),
        first,
        title("ai-title", "made"),
    ]);
    assert_eq!(name(&kept).as_deref(), Some("mine"));
}
