//! Requests of the Codex app server, from its parameters to the result that
//! answers them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{card, choice, decide, fixture, hostile_texts, pick, say};
use serde_json::{Value, json};
use yebisu_bell_core::{
    Error,
    agent::codex::{Context, Prepared, Request, prepare},
    card::{Card, Effect, Kind, Reply},
    desk::Outcome,
    policy::Policy,
    trust::Level,
};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE_CHANGE: &str = "item/fileChange/requestApproval";
const USER_INPUT: &str = "item/tool/requestUserInput";

fn message(name: &str) -> Value {
    serde_json::from_slice(&fixture(&format!("codex/{name}"))).unwrap()
}

fn captured(name: &str) -> Request {
    let message = message(name);
    let method = message["method"].as_str().unwrap();
    let request = Request::parse(method, &message["params"]).unwrap().unwrap();
    assert_eq!(request.method(), method);
    request
}

fn made(method: &str, mut params: Value) -> Request {
    for name in ["threadId", "turnId", "itemId"] {
        params[name] = json!(name);
    }
    Request::parse(method, &params).unwrap().unwrap()
}

fn ready(request: &Request, changes: Option<&Value>) -> (Prepared, Card) {
    let context = Context {
        folder: "/home/user/project",
        changes,
    };
    let prepared = prepare(request, &Policy::default(), context);
    let card = card(&prepared.ask);
    (prepared, card)
}

fn result(prepared: &Prepared, card: &Card, choice: &str) -> Value {
    let commit = decide(card, Level::Presence, vec![pick(&[choice])], None).unwrap();
    prepared.responder.respond(&commit).unwrap()
}

#[test]
fn a_command_is_accepted_or_declined() {
    let request = captured("item.commandExecution.requestApproval");
    assert_eq!(request.item, "call_sample_0_0");
    let (prepared, card) = ready(&request, None);
    assert_eq!(
        (card.agent.as_str(), card.place.as_str()),
        ("codex", "project")
    );
    assert_eq!(card.title, "コマンドの実行");
    // The shell around it is left out of the body, not of the evidence.
    assert_eq!(
        card.body,
        "エージェントの説明: Create a file?\ntouch same.txt && echo base"
    );
    assert_eq!(
        prepared.ask.evidence,
        "エージェントの説明: Create a file?\nフォルダ: /home/user/project\n\n\
         /bin/bash -lc 'touch same.txt && echo base'"
    );
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Unlocked);
    assert_eq!(
        result(&prepared, &card, "c1"),
        json!({ "decision": "accept" })
    );
    assert_eq!(
        result(&prepared, &card, "c2"),
        json!({ "decision": "decline" })
    );
    // The protocol has no place for words here, so none are offered.
    assert_eq!(card.reply, Reply::None);
    let said = decide(&card, Level::Presence, Vec::new(), Some("x"));
    assert_eq!(said, Err(Outcome::NotOffered));
}

#[test]
fn risky_and_unknown_commands_need_presence() {
    let need = |params: Value| {
        let (_, card) = ready(&made(COMMAND, params), None);
        choice(&card, Effect::Allow).unwrap().1
    };
    assert_eq!(
        need(json!({ "command": "/bin/zsh -lc ls" })),
        Level::Unlocked
    );
    assert_eq!(
        need(json!({ "command": "/bin/zsh -lc 'rm -rf x'" })),
        Level::Presence
    );
    let more = json!({ "command": "ls", "additionalPermissions": { "network": {} } });
    assert_eq!(need(more), Level::Presence);
    // Keys for a program that is already running.
    assert_eq!(
        need(json!({ "command": "y", "kind": "writeStdin" })),
        Level::Presence
    );
    assert_eq!(
        need(json!({ "command": "y", "kind": "somethingNew" })),
        Level::Presence
    );

    let blind = [
        json!({}),
        json!({ "command": null }),
        json!({ "command": "  " }),
        json!({ "command": "ls", "availableDecisions": ["decline", "cancel"] }),
    ];
    for params in blind {
        let (prepared, card) = ready(&made(COMMAND, params), None);
        assert_eq!(choice(&card, Effect::Allow), None);
        assert_eq!(
            result(&prepared, &card, "c2"),
            json!({ "decision": "decline" })
        );
        let mut commit = decide(&card, Level::Presence, vec![pick(&["c2"])], None).unwrap();
        commit.answers = vec![pick(&["c1"])];
        assert_eq!(
            prepared.responder.respond(&commit),
            Err(Error::Shape("answer"))
        );
    }
}

#[test]
fn a_network_request_names_its_host() {
    let params = json!({
        "networkApprovalContext": { "host": "example.com", "protocol": "https" },
        "availableDecisions": ["accept", "acceptForSession", "cancel"],
    });
    let (prepared, card) = ready(&made(COMMAND, params), None);
    assert_eq!(card.title, "ネットワーク接続");
    assert_eq!(card.body, "example.com https");
    assert_eq!(
        result(&prepared, &card, "c1"),
        json!({ "decision": "accept" })
    );
}

#[test]
fn a_file_change_shows_the_changes_of_its_item() {
    let request = captured("item.fileChange.requestApproval");
    let item = message("item.started.fileChange");
    let changes = &item["params"]["item"]["changes"];
    let (prepared, card) = ready(&request, Some(changes));
    assert_eq!(card.title, "ファイルの変更");
    assert_eq!(
        card.body,
        "追加: new.txt\n+新しい\n変更: notes.md\n@@ -3,2 +3,2 @@\n - alpha\n-- beta\n+- ベータ\n"
    );
    assert!(
        prepared
            .ask
            .evidence
            .starts_with("--- new.txt\n+++ new.txt\n+新しい\n--- notes.md\n")
    );
    assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Unlocked);
    assert_eq!(
        result(&prepared, &card, "c1"),
        json!({ "decision": "accept" })
    );

    let risky = [
        json!([{ "path": "/etc/hosts", "kind": { "type": "add" }, "diff": "x" }]),
        json!([{ "path": "/home/user/project/a", "kind": { "type": "update", "move_path": "/home/user/project/.git/hooks/x" }, "diff": "" }]),
    ];
    for changes in risky {
        let (_, card) = ready(&request, Some(&changes));
        assert_eq!(choice(&card, Effect::Allow).unwrap().1, Level::Presence);
    }
    let root = made(FILE_CHANGE, json!({ "grantRoot": "/home/user" }));
    let (prepared, card) = ready(&root, Some(changes));
    assert_eq!(
        choice(&card, Effect::AllowMore),
        Some(("c1".into(), Level::Presence))
    );
    assert_eq!(
        result(&prepared, &card, "c1"),
        json!({ "decision": "accept" })
    );

    // Without the changes nobody can know what would be allowed.
    let broken = [json!([]), json!("x"), json!([{ "path": 1 }]), Value::Null];
    for changes in broken.iter().map(Some).chain([None]) {
        let (prepared, card) = ready(&request, changes);
        assert_eq!(choice(&card, Effect::Allow), None);
        assert_eq!(
            result(&prepared, &card, "c2"),
            json!({ "decision": "decline" })
        );
    }
}

#[test]
fn questions_are_answered_by_their_identifier() {
    let request = captured("item.tool.requestUserInput");
    assert_eq!(request.resolves_itself_after_ms(), None);
    let (prepared, card) = ready(&request, None);
    assert_eq!(card.kind, Kind::Choice);
    assert_eq!(
        card.body,
        "1. PostgreSQL: Server database\n2. SQLite: One file"
    );
    assert_eq!(
        result(&prepared, &card, "c2"),
        json!({ "answers": { "db": { "answers": ["SQLite"] } } })
    );
    let commit = decide(&card, Level::Unlocked, Vec::new(), Some("小さく\n始める")).unwrap();
    assert_eq!(
        prepared.responder.respond(&commit).unwrap(),
        json!({ "answers": { "db": { "answers": ["user_note: 小さく\n始める"] } } })
    );
}

#[test]
fn a_question_without_options_takes_words() {
    let params = json!({
        "autoResolutionMs": 60_000,
        "questions": [{ "id": "a", "header": "", "question": "名前は?" }],
    });
    let request = made(USER_INPUT, params);
    assert_eq!(request.resolves_itself_after_ms(), Some(60_000));
    let (prepared, card) = ready(&request, None);
    assert_eq!((card.kind, card.reply), (Kind::Text, Reply::Unlocked));
    let commit = decide(&card, Level::Unlocked, vec![say("恵比寿")], None).unwrap();
    let expected = json!({ "answers": { "a": { "answers": ["user_note: 恵比寿"] } } });
    assert_eq!(prepared.responder.respond(&commit).unwrap(), expected);
}

#[test]
fn secret_or_unclear_questions_stay_at_the_terminal() {
    let question = |id: &str, secret: bool, labels: &[&str]| {
        let options: Vec<Value> = labels
            .iter()
            .map(|label| json!({ "label": label }))
            .collect();
        json!({ "id": id, "question": "q?", "isSecret": secret, "options": options })
    };
    let cases = [
        json!([question("a", true, &["1", "2"])]),
        json!([question("a", false, &["1"]), question("b", true, &[])]),
        json!([question("a", false, &["1"]), question("a", false, &["2"])]),
        json!([question("a", false, &["1", "1"])]),
        json!([]),
    ];
    for questions in cases {
        let request = made(USER_INPUT, json!({ "questions": questions }));
        let (prepared, card) = ready(&request, None);
        assert!(!prepared.responder.is_answerable());
        assert_eq!(card.reply, Reply::None);
        assert!(card.body.contains("端末で"));
        assert!(
            card.parts
                .iter()
                .all(|part| part.choices.is_empty() && !part.custom)
        );
    }
    // Options without an "other": only the options.
    let request = made(
        USER_INPUT,
        json!({ "questions": [question("a", false, &["1", "2"])] }),
    );
    let (_, card) = ready(&request, None);
    assert!(!card.parts[0].custom && card.reply == Reply::None);
}

#[test]
fn unknown_requests_are_left_alone() {
    for method in [
        "",
        "item/permissions/requestApproval",
        "mcpServer/elicitation/request",
    ] {
        assert!(Request::parse(method, &json!({})).unwrap().is_none());
    }
    for (method, params) in [
        (COMMAND, json!({})),
        (COMMAND, json!(null)),
        (
            COMMAND,
            json!({ "threadId": 1, "turnId": "", "itemId": "" }),
        ),
        (
            USER_INPUT,
            json!({ "threadId": "", "turnId": "", "itemId": "" }),
        ),
        (
            USER_INPUT,
            json!({ "threadId": "", "turnId": "", "itemId": "", "questions": [{}] }),
        ),
    ] {
        assert_eq!(Request::parse(method, &params).unwrap_err(), Error::Json);
    }
}

#[test]
fn hostile_content_is_shown_safely() {
    for text in hostile_texts() {
        let changes = json!([
            { "path": text, "kind": { "type": "add" }, "diff": text },
            { "path": text, "kind": { "type": "update", "move_path": text }, "diff": text },
            { "path": text, "kind": text, "diff": text },
        ]);
        let option = json!({ "label": text, "description": text });
        let params = json!({
            "reason": text, "command": text, "cwd": text, "grantRoot": text, "kind": text,
            "questions": [{ "id": text, "header": text, "question": text, "isOther": true,
                            "options": [option, { "label": "b" }] }],
        });
        for method in [COMMAND, FILE_CHANGE, USER_INPUT] {
            let request = made(method, params.clone());
            let (prepared, _) = ready(&request, Some(&changes));
            assert!(!format!("{request:?}{:?}", prepared.responder).contains("reason"));
        }
        let network = json!({ "networkApprovalContext": { "host": text, "protocol": text } });
        ready(&made(COMMAND, network), None);
    }
}
