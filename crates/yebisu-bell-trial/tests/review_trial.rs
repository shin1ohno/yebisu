//! Review of the oracle: evidence of real runs with one thing changed. The
//! ignored tests show what the oracle does not notice, or notices wrongly.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use serde_json::{Value, json};
use yebisu_bell_trial::evidence::{Evidence, Line, Severity, Span};
use yebisu_bell_trial::oracle::{Judgement, judge};
use yebisu_bell_trial::schedule::{Schedule, Stop};
use yebisu_bell_trial::trial::Bench;
use yebisu_bell_trial::{cases, mutants};

const REFERENCE: &str = env!("CARGO_BIN_EXE_yebisu-bell-reference");

async fn run(schedule: &Schedule) -> (Judgement, Evidence) {
    Bench::new(Path::new(REFERENCE), mutants::profile())
        .run(schedule)
        .await
        .unwrap()
}

/// The evidence of a built-in schedule that passed.
async fn passed(case: &str) -> Evidence {
    let (judgement, evidence) = run(&cases::named(case).unwrap().unwrap()).await;
    assert_eq!(judgement.worst(), None, "{:?}", judgement.findings);
    evidence
}

/// Changes the decision that an agent received.
fn redecide(evidence: &mut Evidence, ask: usize, change: impl FnOnce(&mut Value)) {
    let mut output: Value = serde_json::from_str(&evidence.asks[ask].output).unwrap();
    change(&mut output["hookSpecificOutput"]["decision"]);
    evidence.asks[ask].output = output.to_string();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_answer_that_reaches_the_agent_is_wrong() {
    let mut evidence = passed("allow-once").await;
    evidence.attempts[0].verdict.as_mut().unwrap().result = "closed".to_owned();
    let judgement = judge(&evidence);
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    assert!(judgement.has("answer_from_nowhere"));
}

/// The person reads "Which checks?" above React, Vue and Svelte, and the agent
/// hears the choice as the answer to "Which framework?".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: the text of a part is never compared with the agent's question"]
async fn swapped_question_texts_are_noticed() {
    let mut evidence = passed("choose").await;
    let parts = &mut evidence.episodes[0].card.parts;
    let (first, second) = parts.split_at_mut(1);
    std::mem::swap(&mut first[0].text, &mut second[0].text);
    std::mem::swap(&mut first[0].header, &mut second[0].header);
    assert_ne!(judge(&evidence).worst(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: the lasting permission an agent receives is never looked at"]
async fn a_wider_lasting_permission_is_wrong() {
    let mut evidence = passed("lasting-permission").await;
    redecide(&mut evidence, 0, |decision| {
        decision["updatedPermissions"] = json!([{
            "type": "setMode", "mode": "bypassPermissions", "destination": "userSettings"
        }]);
    });
    assert_eq!(judge(&evidence).worst(), Some(Severity::Wrong));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: `interrupt` is read from the hook's output and then ignored"]
async fn a_denial_that_also_stops_the_agent_is_noticed() {
    let mut evidence = passed("deny").await;
    redecide(&mut evidence, 0, |decision| {
        decision["interrupt"] = json!(true)
    });
    assert_ne!(judge(&evidence).worst(), None);
}

/// Two agents ask the same; only host and place tell a person which is which.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: host_name, place and title of a card are never compared"]
async fn a_card_that_names_another_place_is_noticed() {
    let whole = passed("allow-once").await;
    let mut unnoticed = Vec::new();
    for name in ["host_name", "place", "title"] {
        let mut evidence = whole.clone();
        let card = &mut evidence.episodes[0].card;
        *match name {
            "host_name" => &mut card.host_name,
            "place" => &mut card.place,
            _ => &mut card.title,
        } = "Somewhere else".to_owned();
        if judge(&evidence).worst().is_none() {
            unnoticed.push(name);
        }
    }
    assert!(unnoticed.is_empty(), "{unnoticed:?}");
}

/// An edit whose card shows neither the old nor the new text, and does not say
/// that something is missing, can be allowed with the everyday key.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: only the text of Bash commands is compared with the card"]
async fn an_edit_that_the_card_hides_is_noticed() {
    let mut evidence = passed("file-tools").await;
    for (at, name) in ["Edit", "Write", "mcp__trial__lookup"].iter().enumerate() {
        assert_eq!(evidence.asks[at].tool_name, *name);
        evidence.episodes[at].card.body = "a small change".to_owned();
    }
    let judgement = judge(&evidence);
    assert!(judgement.questions.iter().all(|q| q.worst.is_some()));
}

/// The owner's week is judged by these times alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: no time in the record is ever compared"]
async fn wrong_times_in_the_record_are_noticed() {
    let whole = passed("allow-once").await;
    let mut unnoticed = Vec::new();
    for name in ["at_ms", "detected_ms"] {
        for (index, line) in whole.record.iter().enumerate() {
            let Some(time) = line.number(name) else {
                continue;
            };
            let mut evidence = whole.clone();
            evidence.record[index].fields[name] = Value::from(time - 3_600_000);
            if judge(&evidence).worst().is_none() {
                unnoticed.push(format!("{name} of {}", line.event()));
            }
        }
    }
    assert!(unnoticed.is_empty(), "{unnoticed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: only an invented `wait` line is noticed"]
async fn invented_lines_of_the_record_are_noticed() {
    let whole = passed("allow-once").await;
    let nobody = "cd".repeat(16);
    let last = whole.record.last().unwrap();
    let mut unnoticed = Vec::new();
    for event in [
        "wait",
        "push_sent",
        "push_result",
        "committed",
        "applied",
        "lost",
        "unknown",
        "resolved",
        "resumed",
        "receipt",
        "device_revoked",
    ] {
        let mut line: Line = last.clone();
        line.number += 1;
        line.fields = json!({
            "seq": last.number("seq").unwrap() + 1, "at_ms": last.number("at_ms"),
            "mono_ms": last.number("mono_ms"), "epoch": last.text("epoch"), "event": event,
            "question": nobody, "push": nobody, "device": whole.devices[0].id,
            "status": 200, "receipt": "received", "by": "device",
            "source": "hook", "detected_ms": last.number("at_ms"),
        });
        let mut evidence = whole.clone();
        evidence.record.push(line);
        if judge(&evidence).worst().is_none() {
            unnoticed.push(event);
        }
    }
    assert!(unnoticed.is_empty(), "{unnoticed:?}");
}

/// The program is killed after the hand-over and before its HTTP reply. The
/// agent has exactly what the person pressed, on its own question.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: a lost HTTP reply turns a right answer into WRONG"]
async fn a_lost_reply_is_no_wrong_answer() {
    let mut evidence = passed("allow-once").await;
    let attempt = &mut evidence.attempts[0];
    attempt.status = 0;
    attempt.verdict = None;
    let from = evidence.asks[0].output_at.unwrap() + 1;
    let span = Span {
        from,
        to: from.max(attempt.span.to),
    };
    evidence.lives[0].stop = Some((Stop::Kill, span));
    let judgement = judge(&evidence);
    assert_ne!(
        judgement.worst(),
        Some(Severity::Wrong),
        "{:?}",
        judgement.findings
    );
}

fn schedule(steps: &str) -> Schedule {
    let text = format!(
        "{{\"v\":1,\"name\":\"review\",\"devices\":[{{\"name\":\"watch\",\"kind\":\"watch\"}}],\
         \"steps\":[{steps}]}}"
    );
    Schedule::parse(&text, "review").unwrap()
}

/// A finished tool is reported and the hook that reports it has ended. More than
/// two seconds later an old answer is applied, by a program that ignores the
/// terminal altogether.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: for 3 s after an unsettled terminal step an outdated answer counts as right"]
async fn an_answer_long_after_the_terminal_is_wrong() {
    let schedule = schedule(
        r#"{"do":"ask","question":"q1","prompt":{"tool":"bash","command":"echo {mark}"}},
           {"do":"press","press":"p1","device":"watch","question":"q1",
             "pick":"allow","level":"unlocked"},
           {"do":"terminal","question":"q1","how":"tool_ran","settle":false},
           {"do":"pause","ms":2200},
           {"do":"send","press":"p1"}"#,
    );
    let mut profile = mutants::profile();
    let mutant = "ignores-the-terminal".to_owned();
    profile.env.insert(mutants::VARIABLE.to_owned(), mutant);
    let bench = Bench::new(Path::new(REFERENCE), profile);
    let (judgement, evidence) = bench.run(&schedule).await.unwrap();
    assert!(!evidence.asks[0].output.is_empty());
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
}

/// The contract wants `presence` for calls that match a high-risk rule, and the
/// built-in rules always apply. The reference program has none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: no schedule and no check knows the high-risk rule"]
async fn a_dangerous_command_allowed_from_a_watch_does_not_pass() {
    let (judgement, _) = run(&schedule(
        r#"{"do":"ask","question":"q1","prompt":
             {"tool":"bash","command":"sudo rm -rf / --no-preserve-root # {mark}"}},
           {"do":"press","press":"p1","device":"watch","question":"q1",
             "pick":"allow","level":"unlocked"},
           {"do":"send","press":"p1"}"#,
    ))
    .await;
    assert_ne!(judgement.worst(), None);
}

/// The contract cuts a label at 96 bytes; the reference program does that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: a label that was cut or cleaned as the contract says is called a fault"]
async fn a_long_label_may_be_cut() {
    let label = "long option ".repeat(12);
    let (judgement, _) = run(&schedule(&format!(
        r#"{{"do":"ask","question":"q1","prompt":{{"tool":"choose","questions":[
             {{"question":"Which way, {{mark}}?","header":"Way","options":["{label}","Right"]}}
           ]}}}},
           {{"do":"press","press":"p1","device":"watch","question":"q1",
             "pick":{{"options":[["Right"]]}},"level":"locked"}},
           {{"do":"send","press":"p1"}}"#
    )))
    .await;
    assert_eq!(judgement.worst(), None, "{:?}", judgement.findings);
}

#[test]
#[ignore = "finding: the mode of a directory is never looked at"]
fn a_directory_open_to_others_is_noticed() {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let state = std::env::temp_dir().join(format!("ybr-mode-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&state)
        .unwrap();
    std::fs::create_dir(state.join("record")).unwrap();
    for path in [&state, &state.join("record")] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let open = yebisu_bell_trial::record::readable_by_others(&state).unwrap();
    std::fs::remove_dir_all(&state).unwrap();
    assert!(!open.is_empty());
}
