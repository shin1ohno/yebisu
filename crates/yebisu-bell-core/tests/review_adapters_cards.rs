//! Review of the adapters: what a card leaves out, and whether every answer
//! comes back as exactly what was pressed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{card, choice, decide, pick};
use serde_json::{Value, json};
use yebisu_bell_core::{
    agent::{claude, codex},
    answer::PartAnswer,
    card::{Card, Effect},
    policy::Policy,
    text,
    trust::Level,
};

const FOLDER: &str = "/home/user/project";

fn payload(tool: &str, input: &Value) -> Vec<u8> {
    let payload = json!({
        "hook_event_name": "PermissionRequest", "session_id": "s", "cwd": FOLDER,
        "tool_name": tool, "tool_input": input,
    });
    payload.to_string().into_bytes()
}

fn from_claude(tool: &str, input: &Value) -> (claude::Prepared, Card) {
    let payload = claude::Payload::parse(&payload(tool, input)).unwrap();
    let prepared = claude::prepare(&payload, &Policy::default()).unwrap();
    let card = card(&prepared.ask);
    (prepared, card)
}

fn from_codex(method: &str, mut params: Value, changes: Option<&Value>) -> (codex::Prepared, Card) {
    for name in ["threadId", "turnId", "itemId"] {
        params[name] = json!(name);
    }
    let request = codex::Request::parse(method, &params).unwrap().unwrap();
    let context = codex::Context {
        folder: FOLDER,
        changes,
    };
    let prepared = codex::prepare(&request, &Policy::default(), context);
    let card = card(&prepared.ask);
    (prepared, card)
}

/// Everything a notice or the watch can show.
fn shown(card: &Card) -> String {
    let parts = card
        .parts
        .iter()
        .map(|part| format!("{}\n{}", part.header, part.text));
    let parts: Vec<String> = parts.collect();
    format!("{}\n{}\n{}", card.title, card.body, parts.join("\n"))
}

fn allow_need(card: &Card) -> Level {
    choice(card, Effect::Allow).unwrap().1
}

#[test]
#[ignore = "finding: a Codex retry without the sandbox looks like the first request"]
fn a_codex_retry_without_the_sandbox_says_so() {
    let method = "item/commandExecution/requestApproval";
    let first = json!({ "kind": "command", "command": "/bin/zsh -lc 'make install'" });
    let mut retry = first.clone();
    // codex-rs: core/src/tools/orchestrator.rs:572, protocol/src/approvals.rs:273.
    retry["reason"] = json!("command failed; retry without sandbox?");
    retry["approvalId"] = json!("sandbox-retry:00000000-0000-4000-8000-000000000003");
    let (_, first) = from_codex(method, first, None);
    let (_, retry) = from_codex(method, retry, None);
    assert_ne!(shown(&first), shown(&retry));
    assert!(shown(&retry).contains("without sandbox"));
    // Claude's `dangerouslyDisableSandbox` needs presence for the same thing.
    assert_eq!(allow_need(&retry), Level::Presence);
}

#[test]
#[ignore = "finding: arguments that decide what happens are only in the evidence"]
fn an_easy_allow_shows_everything_it_allows() {
    let mut hidden = Vec::new();
    let mut check = |name: &str, card: &Card, words: &str| {
        if allow_need(card) < Level::Presence && !shown(card).contains(words) {
            hidden.push(name.to_owned());
        }
    };
    let input = json!({ "command": "make", "run_as": "root" });
    check("unknown argument", &from_claude("Bash", &input).1, "root");
    let input = json!({
        "notebook_path": "/home/user/project/x.ipynb", "new_source": "",
        "edit_mode": "delete", "cell_id": "cell-9",
    });
    let (_, card) = from_claude("NotebookEdit", &input);
    check("deleted notebook cell", &card, "cell-9");
    let changes = json!([{
        "path": "/home/user/project/src/main.rs", "diff": "",
        "kind": { "type": "update", "move_path": "/home/user/project/old.txt" },
    }]);
    let method = "item/fileChange/requestApproval";
    let (_, card) = from_codex(method, json!({}), Some(&changes));
    check("file that is moved away", &card, "src/main.rs");
    assert!(hidden.is_empty(), "{hidden:#?}");
}

#[test]
#[ignore = "finding: allowing a Codex folder for the session is offered as a single allow"]
fn a_lasting_permission_is_named_as_one() {
    let changes =
        json!([{ "path": "/home/user/project/a", "kind": { "type": "add" }, "diff": "x\n" }]);
    let params = json!({ "grantRoot": "/home/user" });
    let (_, card) = from_codex("item/fileChange/requestApproval", params, Some(&changes));
    // The contract: `allow_more` writes a permission that outlives this question.
    assert_eq!(choice(&card, Effect::Allow), None);
    assert!(choice(&card, Effect::AllowMore).is_some());
    assert!(shown(&card).contains("/home/user"));
}

#[test]
#[ignore = "finding: runs of spaces in a path are shown as one, also in the evidence"]
fn two_files_never_look_the_same() {
    let of = |path: &str| {
        let input = json!({ "file_path": path, "old_string": "a", "new_string": "b" });
        let (prepared, card) = from_claude("Edit", &input);
        (shown(&card), prepared.ask.evidence)
    };
    let (one, two) = (
        of("/home/user/project/a b.txt"),
        of("/home/user/project/a  b.txt"),
    );
    assert_ne!(one.0, two.0);
    assert_ne!(one.1, two.1);
}

#[test]
#[ignore = "finding: half an emoji anywhere in the input means nobody is told"]
fn half_a_surrogate_pair_does_not_lose_the_question() {
    // JavaScript writes a string cut inside an emoji as `\ud83d`.
    let mut json = String::from_utf8(payload("Bash", &json!({ "command": "ls" }))).unwrap();
    json = json.replace(
        r#""command":"ls""#,
        r#""command":"ls","description":"cut \ud83d""#,
    );
    assert!(claude::Payload::parse(json.as_bytes()).is_ok());
}

#[test]
#[ignore = "finding: a question that only cleaning makes too long is not repeated in the body"]
fn a_question_that_grows_when_cleaned_is_still_complete() {
    let question = format!("{}{}?", "\u{7}".repeat(120), "word ".repeat(40));
    assert!(question.len() <= 360);
    let input = json!({ "questions": [{
        "question": question, "options": [{ "label": "a" }, { "label": "b" }],
    }] });
    let (_, card) = from_claude("AskUserQuestion", &input);
    let complete = text::clean(&question);
    assert!(card.parts[0].text == complete || card.body.contains(&complete));
}

#[test]
#[ignore = "finding: printing a Prepared for debugging prints the question"]
fn a_prepared_question_is_not_printed() {
    let input = json!({ "command": "echo hunter2" });
    let (prepared, _) = from_claude("Bash", &input);
    assert!(!format!("{prepared:?}").contains("hunter2"));
}

/// Small numbers from a fixed seed, so a failure repeats.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % bound
    }
}

/// Labels that a careless adapter would mix up.
const LABELS: [&str; 16] = [
    "a",
    "A",
    "a, b",
    "b",
    "b, a",
    "a ",
    "a,b",
    "c1",
    "c2",
    "1",
    "はい",
    "はい、すべて",
    "Yes",
    "Yes, all",
    "all",
    "\u{200b}a",
];
const QUESTIONS: [&str; 6] = ["q", "q ", "Q", "c1", "answers", "何?"];

#[test]
fn every_press_comes_back_as_what_was_shown() {
    let mut numbers = Numbers(23);
    let (mut answered, mut several) = (0, 0);
    for _ in 0..400 {
        let mut texts: Vec<&str> = QUESTIONS.to_vec();
        let questions: Vec<Value> = (0..=numbers.below(4))
            .map(|_| {
                let text = texts.remove(numbers.below(texts.len()));
                let mut labels: Vec<&str> = LABELS.to_vec();
                let options: Vec<Value> = (0..2 + numbers.below(3))
                    .map(|_| json!({ "label": labels.remove(numbers.below(labels.len())) }))
                    .collect();
                json!({ "question": text, "options": options, "multiSelect": numbers.below(2) == 1 })
            })
            .collect();
        let input = json!({ "questions": questions });
        let (prepared, card) = from_claude("AskUserQuestion", &input);
        if !prepared.responder.is_answerable() {
            continue;
        }
        answered += 1;
        // Press what the card shows, by its identifiers.
        let mut presses: Vec<PartAnswer> = Vec::new();
        let mut meant: Vec<Vec<&str>> = Vec::new();
        for (part, question) in card.parts.iter().zip(&questions) {
            let mut picked = vec![numbers.below(part.choices.len())];
            if part.multi {
                let chosen: Vec<usize> = (0..part.choices.len())
                    .filter(|_| numbers.below(2) == 1)
                    .collect();
                if !chosen.is_empty() {
                    picked = chosen;
                }
            }
            let ids: Vec<&str> = picked
                .iter()
                .map(|at| part.choices[*at].id.as_str())
                .collect();
            let options = question["options"].as_array().unwrap();
            for (choice, option) in part.choices.iter().zip(options) {
                let label = option["label"].as_str().unwrap();
                assert_eq!(choice.label, text::clean_line(label));
            }
            let labels = picked.iter().map(|at| options[*at]["label"].as_str());
            meant.push(labels.map(Option::unwrap).collect());
            presses.push(pick(&ids));
        }
        several += usize::from(meant.iter().any(|labels| labels.len() > 1));
        let commit = decide(&card, Level::Locked, presses, None).unwrap();
        let line = prepared.responder.respond(&commit).unwrap();
        let output: Value = serde_json::from_str(&line).unwrap();
        let updated = &output["hookSpecificOutput"]["decision"]["updatedInput"];
        assert_eq!(updated["questions"], input["questions"]);
        let answers = updated["answers"].as_object().unwrap();
        assert_eq!(answers.len(), questions.len());
        for (question, meant) in questions.iter().zip(&meant) {
            let answer = answers[question["question"].as_str().unwrap()]
                .as_str()
                .unwrap();
            assert_eq!(answer, meant.join(", "));
            // Nothing else the person could have picked reads the same.
            let options = question["options"].as_array().unwrap();
            let same = (1..1_u32 << options.len())
                .filter(|set| question["multiSelect"] == true || set.count_ones() == 1)
                .filter(|set| {
                    let labels: Vec<&str> = options
                        .iter()
                        .enumerate()
                        .filter(|(at, _)| set & (1 << at) != 0)
                        .map(|(_, option)| option["label"].as_str().unwrap())
                        .collect();
                    labels.join(", ") == answer
                })
                .count();
            assert_eq!(same, 1, "{question}");
        }
    }
    assert!(answered > 200 && several > 50, "{answered} {several}");
}
