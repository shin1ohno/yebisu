use super::*;
use crate::import::{
    PullAct, Question,
    test_support::{Home, Kept, THREAD, codex_header, codex_row, ok, rollout, some},
};
use serde_json::{Value, json};

const VECTORS: &str = include_str!("../../tests/data/session_codex_v1.jsonl");

fn import(rows: &[String]) -> Kept {
    let home = Home::new();
    let header = [codex_header()];
    let rows = [&header, rows].concat().concat();
    home.write(&home.codex(&rollout("sessions/2026/12/21")), rows);
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.damaged, pass.unreadable), (0, 0));
    kept
}

fn message(second: u32, role: &str, text: &str) -> String {
    let kind = if role == "user" {
        "input_text"
    } else {
        "output_text"
    };
    codex_row(
        "response_item",
        second,
        json!({ "type": "message", "role": role, "content": [{ "type": kind, "text": text }] }),
    )
}

fn call(second: u32, id: &str, name: &str, arguments: Value) -> String {
    codex_row(
        "response_item",
        second,
        json!({ "type": "function_call", "name": name, "call_id": id, "arguments": arguments.to_string() }),
    )
}

fn output(second: u32, id: &str, output: impl Into<Value>) -> String {
    let output: Value = output.into();
    codex_row(
        "response_item",
        second,
        json!({ "type": "function_call_output", "call_id": id, "output": output }),
    )
}

fn event(second: u32, payload: Value) -> String {
    codex_row("event_msg", second, payload)
}

fn commands(kept: &Kept) -> Vec<(&str, Outcome)> {
    kept.kinds()
        .into_iter()
        .filter_map(|fact| match fact {
            FactKind::Command { text, outcome, .. } => Some((text.as_str(), *outcome)),
            _ => None,
        })
        .collect()
}

/// The same lines count, for the same speaker, as in the session search. Where
/// that service keeps a JSON value as its source text, this has the strings.
#[test]
fn messages_and_tools_are_read_as_in_the_session_search() {
    let mut checked = 0;
    for vector in VECTORS.lines().skip(1) {
        let vector: Value = ok(serde_json::from_str(vector));
        if vector["op"] != "normalize" || vector["input"]["type"] == "session-search-tombstone" {
            continue;
        }
        let id = some(vector["id"].as_str());
        let mut input = vector["input"].clone();
        let is_header = input["type"] == "session_meta";
        if is_header {
            input["payload"]["id"] = THREAD.into();
        }
        let kept = {
            let home = Home::new();
            let first = if is_header {
                String::new()
            } else {
                codex_header()
            };
            let path = home.codex(&rollout("sessions"));
            home.write(&path, format!("{first}{input}\n"));
            let mut kept = Kept::default();
            home.pass(&mut kept);
            kept
        };
        let expect = &vector["expect"];
        let blocks = &expect["message"]["content"][0];
        let (voice, wanted) = match (expect["type"].as_str(), blocks["type"].as_str()) {
            (Some("user"), Some("text")) => (Voice::Human, &blocks["text"]),
            (Some("assistant"), Some("text")) => (Voice::Assistant, &blocks["text"]),
            (_, Some("tool_use")) => (Voice::ToolInput, &blocks["input"]["command"]),
            (_, Some("tool_result")) => (Voice::ToolOutput, &blocks["content"]),
            _ => {
                assert!(kept.lines.is_empty(), "{id}: {:?}", kept.lines);
                if is_header {
                    let (_, record, _) = &kept.begun[0];
                    let last = kept.records.last().unwrap_or(record);
                    let cwd = expect["cwd"].as_str().unwrap_or_default();
                    assert_eq!(last.cwd, cwd, "{id}");
                    let label = |name: &str| last.labels.get(name).map(String::as_str);
                    assert_eq!(label("entrypoint"), expect["entrypoint"].as_str(), "{id}");
                    assert_eq!(label("version"), expect["version"].as_str(), "{id}");
                    assert_eq!(label("branch"), expect["gitBranch"].as_str(), "{id}");
                }
                checked += 1;
                continue;
            }
        };
        let wanted = some(wanted.as_str());
        let got = kept.texts(voice).join("\n");
        match wanted {
            "null" => assert_eq!(got, "", "{id}"),
            "{\"a\": 1, \"b\": \"日本語\"}" => assert!(got.contains("日本語"), "{id}: {got}"),
            _ => assert_eq!(got, wanted, "{id}"),
        }
        assert_eq!(kept.lines.len(), kept.texts(voice).len(), "{id}");
        checked += 1;
    }
    assert_eq!(checked, 93);
}

#[test]
fn commands_of_every_shape_are_read() {
    let kept = import(&[
        message(1, "user", "go"),
        call(
            2,
            "1",
            "shell",
            json!({ "command": ["bash", "-lc", "cargo test"], "workdir": "/w" }),
        ),
        output(
            3,
            "1",
            "Exit code: 101\nWall time: 2 seconds\nOutput:\nfailed\n",
        ),
        call(
            4,
            "2",
            "exec_command",
            json!({ "cmd": "git commit -m x", "yield_time_ms": 1000 }),
        ),
        output(
            5,
            "2",
            "Chunk ID: a\nWall time: 0.1 seconds\nProcess exited with code 0\nOutput:\n[main 1a2b3c4] x\n",
        ),
        call(6, "3", "shell", json!({ "command": ["ls", "-la"] })),
        output(
            7,
            "3",
            json!({ "output": "a\nb", "metadata": { "exit_code": 0 } }).to_string(),
        ),
        call(8, "4", "shell_command", json!({ "command": "sleep 9" })),
        output(9, "4", "aborted by user after 3.2s"),
        codex_row(
            "response_item",
            10,
            json!({
                "type": "local_shell_call", "call_id": "5", "status": "completed",
                "action": { "type": "exec", "command": ["zsh", "-c", "pwd"] },
            }),
        ),
        output(
            11,
            "5",
            json!([{ "type": "input_text", "text": "/work" }, { "type": "input_image", "image_url": "data:" }]),
        ),
        codex_row(
            "response_item",
            12,
            json!({
                "type": "custom_tool_call", "call_id": "6", "name": "apply_patch",
                "input": "*** Begin Patch\n+new line\n*** End Patch",
            }),
        ),
    ]);
    assert_eq!(
        commands(&kept),
        [
            ("cargo test", Outcome::Failed(Some(101))),
            ("git commit -m x", Outcome::Succeeded),
            ("ls -la", Outcome::Succeeded),
            ("sleep 9", Outcome::Interrupted),
            ("pwd", Outcome::Unknown),
        ]
    );
    let input = kept.texts(Voice::ToolInput);
    for line in ["cargo test", "workdir: /w", "ls -la", "pwd", "+new line"] {
        assert!(input.contains(&line), "{line} in {input:?}");
    }
    let output = kept.texts(Voice::ToolOutput);
    for line in ["failed", "a", "b", "/work"] {
        assert!(output.contains(&line), "{line} in {output:?}");
    }
    assert!(kept.kinds().iter().any(|fact| matches!(
        fact,
        FactKind::Commit { hash: Some(hash), .. } if hash == "1a2b3c4"
    )));
}

#[test]
fn a_command_that_outlives_its_call_ends_later() {
    let kept = import(&[
        call(1, "1", "exec_command", json!({ "cmd": "just test" })),
        output(
            2,
            "1",
            "Wall time: 10 seconds\nProcess running with session ID 77\nOutput:\nhalf\n",
        ),
        call(
            3,
            "2",
            "write_stdin",
            json!({ "session_id": 77, "chars": "" }),
        ),
        output(
            4,
            "2",
            "Wall time: 1 seconds\nProcess exited with code 2\nOutput:\nrest\n",
        ),
    ]);
    assert_eq!(commands(&kept), [("just test", Outcome::Failed(Some(2)))]);
}

#[test]
fn an_output_that_is_kept_twice_is_told_once() {
    let executed = |second, id: &str, code: Option<i32>| {
        event(
            second,
            json!({ "type": "item_completed", "thread_id": THREAD, "turn_id": "t", "item": {
                "type": "CommandExecution", "id": id, "command": ["bash", "-lc", "make"], "cwd": "/w",
                "status": if code == Some(0) { "completed" } else { "failed" },
                "aggregated_output": "one\ntwo\ntwo\nthree\n", "exit_code": code,
            }}),
        )
    };
    let make = |second, id: &str| {
        call(
            second,
            id,
            "shell",
            json!({ "command": ["bash", "-lc", "make"] }),
        )
    };
    let short = "Exit code: 3\nOutput:\none\n... 2 lines cut ...\nthree\n";
    let kept = import(&[
        make(1, "1"),
        executed(2, "1", Some(3)),
        output(3, "1", short),
        make(4, "2"),
        output(5, "2", short),
        executed(6, "2", Some(3)),
        // Typed by the person: no call stands before it.
        executed(7, "3", Some(0)),
    ]);
    let failed = ("make", Outcome::Failed(Some(3)));
    assert_eq!(
        commands(&kept),
        [failed, failed, ("make", Outcome::Succeeded)]
    );
    let texts = kept.texts(Voice::ToolOutput);
    let count = |line: &str| texts.iter().filter(|text| **text == line).count();
    assert_eq!((count("one"), count("two"), count("three")), (3, 6, 3));
}

#[test]
fn turns_end_as_codex_marks_them() {
    let limit = json!({ "message": "You've hit your usage limit.", "codex_error_info": "usage_limit_exceeded" });
    let broken = json!({ "message": "stream closed", "codex_error_info": { "response_stream_disconnected": {} } });
    let kept = import(&[
        message(1, "user", "go"),
        event(1, json!({ "type": "user_message", "message": "go" })),
        message(2, "assistant", "done: https://github.com/o/r/pull/3"),
        event(
            3,
            json!({ "type": "task_complete", "turn_id": "1", "last_agent_message": "done" }),
        ),
        message(4, "user", "go on"),
        event(
            5,
            json!({ "type": "task_complete", "turn_id": "2", "error": limit }),
        ),
        event(6, json!({ "type": "task_started", "turn_id": "3" })),
        event(
            7,
            json!({ "type": "turn_complete", "turn_id": "3", "error": broken }),
        ),
        message(8, "user", "again"),
        event(
            9,
            json!({ "type": "turn_aborted", "turn_id": "4", "reason": "interrupted" }),
        ),
        call(
            10,
            "q",
            "request_user_input",
            json!({ "questions": [{ "question": "Which?" }] }),
        ),
        output(11, "q", "{\"answers\":{}}"),
    ]);
    let ends: Vec<_> = kept
        .kinds()
        .into_iter()
        .filter_map(|fact| match fact {
            FactKind::TurnEnded { turn, how, .. } => Some((*turn, *how)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ends,
        [
            (1, TurnEnd::Finished),
            (2, TurnEnd::Limit),
            (3, TurnEnd::Failed),
            (4, TurnEnd::Interrupted),
        ]
    );
    let kinds = kept.kinds();
    assert!(kinds.contains(&&FactKind::Asked {
        questions: vec![Question {
            text: "Which?".into(),
            choices: Vec::new(),
        }]
    }));
    assert!(matches!(kinds.last(), Some(FactKind::Answered { .. })));
    assert!(kinds.contains(&&FactKind::PullRequest {
        pull: "https://github.com/o/r/pull/3".into(),
        act: PullAct::Named
    }));
    // The event repeats the message; it is not read twice.
    assert_eq!(kept.texts(Voice::Human), ["go", "go on", "again"]);
}

#[test]
fn a_copied_history_belongs_to_the_parent() {
    let home = Home::new();
    let header = json!({
        "id": THREAD, "cwd": "/work", "forked_from_id": "0199a213-0000-0000-0000-000000000000",
        "parent_thread_id": "0199a213-0000-0000-0000-000000000000", "agent_nickname": "scout",
        "source": { "subagent": { "thread_spawn": { "depth": 1 } } },
    });
    let applied = json!({ "type": "thread_settings_applied", "thread_id": THREAD });
    let rows = [
        codex_row("session_meta", 0, header),
        message(1, "user", "of the parent"),
        event(2, applied),
        message(3, "user", "of the child"),
    ];
    home.write(&home.codex(&rollout("sessions")), rows.concat());
    let names = [
        json!({ "id": "other", "thread_name": "x" }),
        json!({ "id": THREAD, "thread_name": "old name" }),
        json!({ "id": THREAD, "thread_name": "new name" }),
    ];
    let names: String = names.iter().map(|name| format!("{name}\n")).collect();
    home.write(&home.codex("session_index.jsonl"), names);
    let mut kept = Kept::default();
    home.pass(&mut kept);
    assert_eq!(kept.texts(Voice::Human), ["of the child"]);
    let record = some(kept.records.last());
    assert_eq!(record.name.as_deref(), Some("new name"));
    assert_eq!(
        record.parent.as_deref(),
        Some("0199a213-0000-0000-0000-000000000000")
    );
    assert_eq!(record.labels["entrypoint"], "codex-subagent");
}

#[test]
fn a_file_under_another_threads_name_is_told_as_unread() {
    let home = Home::new();
    let rows = [
        codex_header().replace(THREAD, "0199a213-ffff-ffff-ffff-ffffffffffff"),
        message(1, "user", "hello"),
    ];
    home.write(&home.codex(&rollout("sessions")), rows.concat());
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let size = rows.concat().len() as u64;
    assert_eq!(
        (kept.lines.len(), kept.unread()),
        (0, vec![(0, Some(size))])
    );
}
