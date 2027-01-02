//! What decides about a call is on its card, not only in the evidence.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{card, choice};
use serde_json::{Value, json};
use yebisu_bell_core::{
    agent::{
        claude::{Payload, Prepared, prepare, prepare_with},
        codex,
    },
    card::{Card, Effect},
    policy::Policy,
    trust::Level,
};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE_CHANGE: &str = "item/fileChange/requestApproval";

/// `input` as the text of the JSON, because some cases are not valid text.
fn parsed(tool: &str, input: &str) -> Payload {
    let json = format!(
        r#"{{"hook_event_name":"PermissionRequest","cwd":"/home/user/project",
            "tool_name":"{tool}","tool_input":{input}}}"#
    );
    Payload::parse(json.as_bytes()).unwrap()
}

fn ready(payload: &Payload) -> (Prepared, Card) {
    let prepared = prepare(payload, &Policy::default()).unwrap();
    let card = card(&prepared.ask);
    (prepared, card)
}

fn from_codex(method: &str, mut params: Value, changes: Option<&Value>) -> (codex::Prepared, Card) {
    for name in ["threadId", "turnId", "itemId"] {
        params[name] = json!(name);
    }
    let request = codex::Request::parse(method, &params).unwrap().unwrap();
    let context = codex::Context {
        folder: "/home/user/project",
        changes,
    };
    let prepared = codex::prepare(&request, &Policy::default(), context);
    let card = card(&prepared.ask);
    (prepared, card)
}

fn need(card: &Card) -> Level {
    choice(card, Effect::Allow).unwrap().1
}

#[test]
fn an_argument_nobody_knows_is_shown_and_needs_presence() {
    let edit = json!({ "old_string": "a", "new_string": "b" });
    let known = [
        (
            "Bash",
            json!({ "command": "ls", "timeout": 5, "run_in_background": true }),
        ),
        (
            "Monitor",
            json!({ "command": "ls", "timeout_ms": 5, "persistent": true }),
        ),
        (
            "Grep",
            json!({ "pattern": "x", "path": "src", "output_mode": "content", "-n": true }),
        ),
        (
            "WebFetch",
            json!({ "url": "https://x.example", "prompt": "p", "offset": 9 }),
        ),
        (
            "WebSearch",
            json!({ "query": "q", "blocked_domains": ["x.example"], "mode": "standard" }),
        ),
        (
            "ExitPlanMode",
            json!({ "plan": "p", "planFilePath": "/p", "allowedPrompts": [] }),
        ),
        (
            "NotebookEdit",
            json!({ "notebook_path": "x.ipynb", "new_source": "s", "cell_type": "code" }),
        ),
        (
            "Edit",
            json!({ "file_path": "x", "old_string": "a", "new_string": "b", "replace_all": true }),
        ),
        ("Write", json!({ "file_path": "x", "content": "b" })),
        ("MultiEdit", json!({ "file_path": "x", "edits": [edit] })),
    ];
    for (tool, mut input) in known {
        let (_, card) = ready(&parsed(tool, &input.to_string()));
        assert_eq!(need(&card), Level::Unlocked, "{tool}");
        assert!(!card.body.contains("その他の引数"), "{tool}");
        input["run_as"] = json!("root");
        let (prepared, card) = ready(&parsed(tool, &input.to_string()));
        assert_eq!(need(&card), Level::Presence, "{tool}");
        let line = r#"その他の引数: {"run_as":"root"}"#;
        assert!(card.body.contains(line), "{tool}: {}", card.body);
        assert!(card.parts[0].text.contains("知らない指定"));
        assert!(prepared.ask.evidence.contains("run_as"), "{tool}");
    }
}

#[test]
fn an_argument_cannot_hide_in_an_edit_or_behind_another_type() {
    let edit = json!({ "old_string": "a", "new_string": "b", "run_as": "root" });
    let hidden = [
        (
            "MultiEdit",
            json!({ "file_path": "x", "edits": [edit] }),
            "root",
        ),
        (
            "Bash",
            json!({ "command": "ls", "dangerouslyDisableSandbox": "yes" }),
            "保護を外して",
        ),
        (
            "NotebookEdit",
            json!({ "notebook_path": "x.ipynb", "new_source": "s", "edit_mode": "erase" }),
            "erase",
        ),
    ];
    for (tool, input, words) in hidden {
        let (_, card) = ready(&parsed(tool, &input.to_string()));
        assert_eq!(need(&card), Level::Presence, "{tool}");
        let shown = format!("{}{}", card.body, card.parts[0].text);
        assert!(shown.contains(words), "{tool}: {shown}");
    }
}

#[test]
fn half_a_character_is_replaced_and_never_repeated() {
    let whole = parsed("Bash", r#"{"command":"echo \\ud83d \ud83c\udf75"}"#);
    assert!(!whole.mended);
    assert_eq!(whole.input["command"], "echo \\ud83d 🍵");
    for (input, expected) in [
        (r#"{"command":"echo \ud83d"}"#, "echo \u{fffd}"),
        (r#"{"command":"\udf75\ud83c x"}"#, "\u{fffd}\u{fffd} x"),
        (
            r#"{"command":"\ud83d\ud83c\udf75 \\\ud83d\\n"}"#,
            "\u{fffd}🍵 \\\u{fffd}\\n",
        ),
    ] {
        let payload = parsed("Bash", input);
        assert!(payload.mended);
        assert_eq!(payload.input["command"], expected);
        // What would run is not exactly what is shown.
        assert_eq!(need(&ready(&payload).1), Level::Presence);
    }
    // These answers repeat the input, and this is not it.
    let (_, card) = ready(&parsed("ExitPlanMode", r#"{"plan":"a \ud83d"}"#));
    assert_eq!(choice(&card, Effect::Allow), None);
    assert!(choice(&card, Effect::Deny).is_some());
    let question = r#"{"questions":[{"question":"a \ud83d","options":[{"label":"b"}]}]}"#;
    let (prepared, card) = ready(&parsed("AskUserQuestion", question));
    assert!(!prepared.responder.is_answerable());
    assert!(card.body.contains("端末で"));
}

#[test]
fn edits_that_take_too_long_are_shown_without_the_file() {
    let edits: Vec<Value> = (0..200)
        .map(|at| json!({ "old_string": format!("line {at}\n"), "new_string": "x\n" }))
        .collect();
    let input = json!({ "file_path": "/home/user/project/x", "edits": edits });
    let payload = parsed("MultiEdit", &input.to_string());
    let file: String = (0..200).map(|at| format!("line {at}\n")).collect();
    let evidence = |file: &str| {
        let prepared = prepare_with(&payload, &Policy::default(), Some(file)).unwrap();
        prepared.ask.evidence
    };
    assert!(evidence(&file).contains("@@ -1,200 +1,200 @@"));
    let large = evidence(&(file + &"y".repeat(1 << 20)));
    assert!(large.contains("今のファイルとは比べていません"));
    assert!(!large.contains("一致しません"));
    assert!(large.contains("-line 199\n+x\n"));
}

#[test]
fn what_differs_from_an_ordinary_codex_request_is_on_the_card() {
    let shown = |params: Value| {
        let (_, card) = from_codex(COMMAND, params, None);
        (card.body.clone(), need(&card))
    };
    let (body, level) = shown(json!({ "command": "make", "environmentId": "build-box" }));
    assert_eq!(body, "実行先: build-box\nmake");
    assert_eq!(level, Level::Unlocked);
    let (body, _) = shown(json!({ "command": "make", "environmentId": "local", "reason": " " }));
    assert_eq!(body, "make");
    // The retry is known by its identifier even when nothing is said.
    let retry = json!({ "command": "make", "approvalId": "sandbox-retry:1" });
    assert_eq!(shown(retry).1, Level::Presence);
    let other = json!({ "command": "make", "approvalId": "00000000-0000-4000-8000-000000000003" });
    assert_eq!(shown(other).1, Level::Unlocked);
    // A long story does not push the command out.
    let (body, level) = shown(json!({ "command": "make", "reason": "because ".repeat(200) }));
    assert!(body.starts_with("エージェントの説明: because") && body.ends_with("\nmake"));
    assert_eq!(level, Level::Unlocked);

    let network = json!({
        "networkApprovalContext": { "host": "example.com", "protocol": "https" },
        "reason": "to load it",
    });
    let expected = "エージェントの説明: to load it\nexample.com https";
    assert_eq!(shown(network).0, expected);
}

#[test]
fn a_file_change_without_the_sandbox_is_known_by_its_words() {
    let changes = json!([{ "path": "a", "kind": { "type": "add" }, "diff": "x" }]);
    let (_, card) = from_codex(FILE_CHANGE, json!({ "reason": "tidy up" }), Some(&changes));
    assert_eq!(need(&card), Level::Unlocked);
    let retry = json!({ "reason": "command failed; retry without sandbox?" });
    let (prepared, card) = from_codex(FILE_CHANGE, retry, Some(&changes));
    assert_eq!(need(&card), Level::Presence);
    assert!(card.body.contains("retry without sandbox?\n追加: a\n"));
    assert!(prepared.ask.evidence.contains("サンドボックスの外"));
}
