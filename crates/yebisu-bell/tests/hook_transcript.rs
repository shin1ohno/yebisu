//! What may be concluded from a transcript, line by line.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::agent::Agent;
use serde_json::{Value, json};
use yebisu_bell::source::claude::{
    transcript::{By, Seen, Transcript},
    watch::Wanted,
};

fn open(agent: &Agent, tool: &str, input: Value) -> Transcript {
    Transcript::new(agent.transcript().to_owned(), None, tool.to_owned(), input)
}

fn bash(command: &str) -> Value {
    json!({"command": command, "description": "質問"})
}

#[test]
fn only_this_call_counts() {
    let agent = Agent::new();
    agent.calls("old", "ls");
    agent.ends_by("old", "hook");
    agent.calls("this", "ls");
    agent.calls("other", "rm");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    assert_eq!(transcript.look(), Seen::default());
    agent.starts("other");
    agent.takes("other", "allow");
    agent.ends_by("unheard-of", "hook");
    assert_eq!(transcript.look(), Seen::default());
    agent.starts("this");
    assert!(transcript.look().started);
    agent.ends_by("this", "user_temporary");
    let seen = transcript.look();
    assert_eq!((seen.ended, seen.by), (true, Some(By::Other)));
}

#[test]
fn a_call_is_found_although_its_input_was_completed() {
    let agent = Agent::new();
    // Claude Code adds defaults, and the plan from its file.
    let edit = json!({"file_path": "/a", "old_string": "x", "new_string": "y"});
    agent.calls_tool("edit", "Edit", &edit);
    agent.calls_tool("plan", "ExitPlanMode", &json!({}));
    let mut completed = edit;
    completed["replace_all"] = json!(false);
    let mut edit = open(&agent, "Edit", completed);
    let mut plan = open(&agent, "ExitPlanMode", json!({"plan": "# 計画"}));
    // Rewritten beyond recognition, but the only one of its tool.
    let mut other = open(&agent, "Edit", json!({"file_path": "/b"}));
    agent.takes("edit", "allow");
    agent.takes("plan", "allow");
    for transcript in [&mut edit, &mut plan, &mut other] {
        transcript.look();
    }
    // The first look came after the decision, so it belongs to the past.
    assert_eq!(edit.look(), Seen::default());
    agent.calls_tool("again", "ExitPlanMode", &json!({}));
    agent.takes("again", "deny");
    assert_eq!(plan.look().by, Some(By::Hook));
}

#[test]
fn equal_calls_are_not_guessed() {
    let agent = Agent::new();
    agent.calls("one", "ls");
    agent.calls("two", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look();
    assert!(transcript.is_ambiguous());
    agent.starts("one");
    agent.takes("two", "allow");
    assert_eq!(transcript.look(), Seen::default());
    let decided: Vec<&str> = transcript.decided_by_hook().collect();
    assert_eq!(decided, ["two"]);
}

#[test]
fn broken_lines_and_quotes_of_records_mean_nothing() {
    let agent = Agent::new();
    agent.calls("this", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look();
    let record = json!({"type": "call-started", "toolUseId": "this"}).to_string();
    // The output of a command that prints a record.
    let quoted = json!({"type": "tool_result", "tool_use_id": "x", "content": record});
    agent.write_raw(&format!(
        "{}\n",
        json!({"type": "user", "message": {"content": [quoted]}})
    ));
    agent.write_raw("{\"type\":\"call-started\",\"toolUseId\":7}\n[]\n\"call-started\"\n\n");
    agent.write_raw("{\"type\":\"user\",\"message\":\"\\\"tool_result\\\"\"}\n");
    assert_eq!(transcript.look(), Seen::default());
    // A line counts once its end is written.
    let (start, end) = record.split_at(20);
    agent.write_raw(start);
    assert_eq!(transcript.look(), Seen::default());
    agent.write_raw(end);
    assert_eq!(transcript.look(), Seen::default());
    agent.write_raw("\n");
    assert!(transcript.look().started);
}

#[test]
fn a_file_that_shrinks_or_is_none_proves_nothing() {
    let agent = Agent::new();
    agent.calls("this", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look();
    std::fs::write(agent.transcript(), "").unwrap();
    agent.starts("this");
    assert_eq!(transcript.look(), Seen::default());
    std::fs::remove_file(agent.transcript()).unwrap();
    assert_eq!(transcript.look(), Seen::default());
    let folder = agent.transcript().parent().unwrap().to_owned();
    let mut folder = Transcript::new(folder, None, "Bash".to_owned(), bash("ls"));
    assert_eq!(folder.look(), Seen::default());
}

#[test]
fn a_subagent_has_a_file_of_its_own() {
    let agent = Agent::new();
    let path = agent.transcript();
    let folder = path.with_extension("").join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    agent.calls("this", "ls");
    std::fs::copy(path, folder.join("agent-a1b2.jsonl")).unwrap();
    let mut transcript = Transcript::new(path.into(), Some("a1b2"), "Bash".into(), bash("ls"));
    transcript.look();
    agent.starts("this");
    assert_eq!(transcript.look(), Seen::default());
    std::fs::copy(path, folder.join("agent-a1b2.jsonl")).unwrap();
    assert!(transcript.look().started);
}

#[test]
fn what_an_answer_wanted_decides_what_a_record_proves() {
    let line = |decision: Value| {
        json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
            .to_string()
    };
    let run = Wanted::of(&line(json!({"behavior": "allow"}))).unwrap();
    let with = Wanted::of(&line(json!({"behavior": "allow", "updatedInput": {}}))).unwrap();
    let refuse = Wanted::of(&line(json!({"behavior": "deny", "message": "x"}))).unwrap();
    assert_eq!(
        [run, with, refuse],
        [Wanted::Run, Wanted::RunWith, Wanted::Refuse]
    );
    assert_eq!(Wanted::of(&line(json!({"behavior": "ask"}))), None);

    // Whether a running call shows that the answer was taken.
    assert_eq!(run.ran(), Some(true));
    assert_eq!(refuse.ran(), Some(false));
    assert_eq!(with.ran(), None);
}
