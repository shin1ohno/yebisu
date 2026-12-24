//! The page's engine through its only door: JSON in, JSON out.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use yebisu_bell_web::stage::Stage;

struct Page {
    stage: Stage,
    calls: u32,
}

impl Page {
    fn new() -> Self {
        let mut page = Self {
            stage: Stage::default(),
            calls: 0,
        };
        page.call(json!({"do": "start", "host": "pro-dev"}));
        page
    }

    fn call(&mut self, mut request: Value) -> Value {
        self.calls += 1;
        request["random"] = json!(format!("{:064x}", self.calls));
        request["now_ms"] = json!(1_798_104_297_000_u64 + u64::from(self.calls) * 1_000);
        serde_json::from_str(&self.stage.call(request.to_string().as_bytes())).unwrap()
    }

    fn ask(&mut self, command: &str) -> Value {
        let payload = json!({"tool_name": "Bash", "cwd": "/home/sh1/yebisu", "tool_input": {"command": command}});
        self.call(json!({"do": "ask", "payload": payload}))["card"].clone()
    }

    fn press(&mut self, card: &Value, choice: &str, level: &str) -> Value {
        self.call(
            json!({"do": "press", "device": "phone", "surface": "notice", "level": level,
            "question": card["question"], "choices": [choice]}),
        )
    }
}

fn choice(card: &Value, effect: &str) -> String {
    let choices = card["parts"][0]["choices"].as_array().unwrap();
    let found = choices.iter().find(|choice| choice["effect"] == effect);
    found.unwrap()["id"].as_str().unwrap().to_owned()
}

#[test]
fn an_allowed_command_reaches_the_agent_once() {
    let mut page = Page::new();
    let card = page.ask("cargo test");
    let reply = page.press(&card, &choice(&card, "allow"), "unlocked");
    assert_eq!(reply["outcome"]["result"], "applied");
    let hook: Value = serde_json::from_str(reply["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(hook["hookSpecificOutput"]["decision"]["behavior"], "allow");
    let again = page.call(json!({"do": "replay"}));
    assert_eq!(again["outcome"]["result"], "applied");
    assert_eq!(again["stdout"], Value::Null);
}

#[test]
fn an_answer_to_a_replaced_question_is_refused() {
    let mut page = Page::new();
    let old = page.ask("cargo test");
    let new = page.ask("cargo test");
    assert_ne!(old["question"], new["question"]);
    let late = page.press(&old, &choice(&old, "allow"), "unlocked");
    assert_eq!(late["outcome"]["result"], "closed");
    assert_eq!(late["stdout"], Value::Null);
    let swapped = page.call(
        json!({"do": "swap", "question": new["question"], "choices": [choice(&new, "allow")]}),
    );
    assert_eq!(swapped["outcome"]["result"], "closed");
}

#[test]
fn a_dangerous_command_needs_presence_and_strangers_are_refused() {
    let mut page = Page::new();
    let card = page.ask("rm -rf ~/work");
    let allow = choice(&card, "allow");
    assert_eq!(
        page.press(&card, &allow, "unlocked")["outcome"]["result"],
        "needs_more_trust"
    );
    for action in ["stranger", "forge_level"] {
        let reply =
            page.call(json!({"do": action, "question": card["question"], "choices": [allow]}));
        assert_eq!(reply["outcome"]["result"], "unauthorized", "{action}");
    }
    assert_eq!(
        page.press(&card, &allow, "presence")["outcome"]["result"],
        "applied"
    );
}

#[test]
fn random_orders_never_reach_a_wrong_question() {
    let mut page = Page::new();
    let reply = page.call(json!({"do": "storm", "steps": 1_500}));
    assert_eq!(reply["wrong"], 0);
    assert_eq!(reply["steps"], 1_500);
    // The schedule must really contain what it claims to try.
    for outcome in [
        "受理",
        "回答済みで拒否",
        "端末で回答済み",
        "署名不正",
        "内容が違う",
    ] {
        assert!(
            reply["outcomes"][outcome].as_u64().unwrap_or(0) > 0,
            "{outcome}"
        );
    }
}

#[test]
fn nonsense_is_an_error_not_a_crash() {
    let mut stage = Stage::default();
    for bytes in [
        &b""[..],
        b"{}",
        b"\xff",
        br#"{"do":"replay","random":"0","now_ms":0}"#,
    ] {
        let reply: Value = serde_json::from_str(&stage.call(bytes)).unwrap();
        assert!(reply["error"].is_string());
    }
}
