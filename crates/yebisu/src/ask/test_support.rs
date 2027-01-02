//! Documents as the helper writes them (docs/answer-deck.md), for the deck's
//! tests.
use super::{
    book::{Book, Snapshot},
    digest,
    ledger::{Boot, Wrote},
    model::{Body, Card},
    parse,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};

/// A question's id: 32 hex digits ending in `number`.
pub(crate) fn id(number: u64) -> String {
    format!("{number:032x}")
}

/// The slot document of an open question with this card.
pub(crate) fn open(number: u64, card: &Value) -> Value {
    json!({"v": 2, "id": id(number), "state": "open", "card": card.to_string()})
}

fn read_card(slot: &Value) -> Value {
    serde_json::from_str(slot["card"].as_str().unwrap_or_default())
        .unwrap_or_else(|e| panic!("card: {e}"))
}

/// The same question with its card changed.
pub(crate) fn with_card(slot: &Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut card = read_card(slot);
    change(&mut card);
    let mut slot = slot.clone();
    slot["card"] = card.to_string().into();
    slot
}

pub(crate) fn with_question(slot: &Value, change: impl FnOnce(&mut Value)) -> Value {
    with_card(slot, |card| change(&mut card["question"]))
}

/// The digest of an open slot's card, as the helper computes it.
pub(crate) fn digest_of(slot: &Value) -> String {
    digest::hex(slot["card"].as_str().unwrap_or_default().as_bytes())
}

fn choice(key: &str, n: Value, label: &str, then: &str, style: &str, text: &str) -> Value {
    json!({"key": key, "n": n, "label": label, "then": then, "style": style, "grants": [],
        "text": text})
}

/// A permission question for `command`.
pub(crate) fn permission(number: u64, command: &str) -> Value {
    let mut always = choice(
        "always",
        json!(2),
        "Yes, and don't ask again for: npm test",
        "runs",
        "danger",
        "none",
    );
    always["grants"] = json!(["Bash(npm test:*) in .claude/settings.local.json"]);
    let card = json!({
        "created_ms": 1_000_000 + number * 1000, "hold_until_ms": null, "host": "pro-dev",
        "agent": "claude", "agent_version": "2.1.358", "agent_session": format!("s{number}"),
        "session_name": "", "session": "default", "terminal": format!("t{number}"),
        "dialog_hidden": false, "attach": "", "project": "app", "session_cwd": "/w/app",
        "cwd": "/w/app",
        "question": {
            "kind": "permission", "tool": "Bash", "title": "Run a command", "agent_note": "",
            "command": command, "body": "", "files": [], "asks": [], "grants": [], "extra": [],
            "warnings": [], "context": "", "terminal_text": "", "truncated": false},
        "choices": [
            choice("allow", json!(1), "Yes", "runs", "primary", "none"),
            always,
            choice("stop", json!(3), "No", "stops", "default", "none"),
            choice("tell", Value::Null, "No, and say what to do", "goes_on", "default",
                "required"),
            choice("release", Value::Null, "Answer in the terminal", "goes_on", "default",
                "none"),
        ],
        "terminal_only": [],
    });
    open(number, &card)
}

/// A question about one change of `path`; its lines start at line 10.
pub(crate) fn edit(number: u64, path: &str, lines: &[(&str, &str)]) -> Value {
    with_question(&permission(number, ""), |question| {
        question["tool"] = "Edit".into();
        question["title"] = "Edit a file".into();
        question["files"] = json!([{"path": path, "change": "edit", "note": "",
            "hunks": [{"old_start": 10, "new_start": 10, "lines": lines}]}]);
    })
}

/// A form with one ask of two options, or two asks, the second with several
/// answers.
pub(crate) fn form(number: u64, asks: usize) -> Value {
    let option = |label: &str, description: &str| json!({"label": label, "description": description, "preview": ""});
    let all = [
        json!({"question": "どちらの方式にしますか？", "header": "方式", "multi": false,
            "own_words": true,
            "options": [option("SQLite", "1ファイル"), option("Postgres", "サーバー")]}),
        json!({"question": "どの試験を回しますか？", "header": "試験", "multi": true,
            "own_words": true, "options": [option("unit", "u"), option("e2e", "e")]}),
    ];
    with_card(&permission(number, ""), |card| {
        card["question"]["kind"] = "question".into();
        card["question"]["tool"] = "AskUserQuestion".into();
        card["question"]["title"] = "Claude asks".into();
        card["question"]["asks"] = all[..asks].to_vec().into();
        card["choices"] = json!([
            choice("answer", Value::Null, "Send", "goes_on", "primary", "none"),
            choice("stop", Value::Null, "Cancel", "stops", "default", "none"),
            choice(
                "release",
                Value::Null,
                "Answer in the terminal",
                "goes_on",
                "default",
                "none"
            ),
        ]);
    })
}

/// What stands in a slot after an answer, or after the terminal decided.
pub(crate) fn settled(number: u64, state: &str, answer_id: Option<&str>) -> Value {
    let mut value = json!({"v": 2, "id": id(number), "state": state, "at_ms": 5});
    if let Some(answer_id) = answer_id {
        value["answer_id"] = answer_id.into();
        value["choice"] = "allow".into();
        value["from"] = "yebisu".into();
    }
    value
}

/// A recommendation for the open slot `value`.
pub(crate) fn recommend(value: &Value, choice: &str, risk: &str) -> Value {
    json!({"v": 2, "id": value["id"], "digest": digest_of(value), "choice": choice,
        "answers": [], "text": "", "headline": "Only reads", "reason": "The command only reads.",
        "checked": ["read package.json"], "look": [], "risk": risk})
}

/// The card of the open slot `value`.
pub(crate) fn card(value: &Value) -> Arc<Card> {
    match parse::slot(value, 1).body {
        Body::Open(card) => card,
        other => panic!("not open: {other:?}"),
    }
}

/// One host's reading, built as its worker would.
pub(crate) struct Reading {
    pub(crate) book: Book,
    pub(crate) boot: Boot,
}

impl Reading {
    pub(crate) fn new(link: u64) -> Self {
        Self::again(Book::default(), link)
    }

    /// Another connection to the same host.
    pub(crate) fn again(book: Book, link: u64) -> Self {
        let boot = Boot {
            core: "c0ffee".into(),
            link,
        };
        book.open(boot.clone());
        book.loaded(&boot);
        Self { book, boot }
    }

    pub(crate) fn slot(&self, slot: u8, value: &Value, version: u64) {
        self.book.slot(
            &self.boot,
            slot,
            parse::slot(value, version),
            Instant::now(),
        );
    }

    pub(crate) fn recommend(&self, slot: u8, value: &Value) {
        let read = parse::recommendation(value).unwrap_or_else(|e| panic!("{e}"));
        self.book.recommendation(&self.boot, slot, read);
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        self.book.since(&mut 0).unwrap_or_default()
    }

    /// The worker takes `ticket` and the core's answer to it is `wrote`.
    pub(crate) fn write(&self, ticket: u64, wrote: Wrote) {
        assert!(self.book.begin(ticket, &self.boot).is_some());
        self.book.wrote(ticket, wrote);
    }

    /// The mark of the answer `ticket`.
    pub(crate) fn answer_id(&self, ticket: u64) -> String {
        self.snapshot()
            .answers
            .iter()
            .find(|entry| entry.ticket == ticket)
            .map(|entry| entry.answer_id.clone())
            .unwrap_or_else(|| panic!("no answer {ticket}"))
    }
}
