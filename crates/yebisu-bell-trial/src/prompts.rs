//! The JSON that Claude Code writes to its hooks, and what its answer must
//! look like (notes/agent-hooks.md, sections 2.2, 2.3 and 2.6).

use std::path::Path;

use serde_json::{Value, json};

use crate::schedule::{Choose, Prompt};

/// Characters that make a text look different from what it is. The contract
/// replaces them on the card; the agent's own input keeps them.
pub fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{61c}')
}

#[derive(Clone, Debug)]
pub struct Built {
    pub tool_name: String,
    pub tool_input: Value,
    /// File the tool wants to change, with its content before.
    pub file: Option<(String, String)>,
}

pub fn build(prompt: &Prompt, mark: &str, directory: &Path) -> Built {
    let put = |text: &str| text.replace("{mark}", mark);
    let at = |path: &str| directory.join(put(path)).to_string_lossy().into_owned();
    let (name, input, file) = match prompt {
        Prompt::Bash { command, pad_to } => {
            let mut command = put(command);
            if let Some(size) = pad_to {
                let tail = format!(" # end-{mark}");
                while command.len() + tail.len() < *size {
                    command.push_str(" --filler");
                }
                command.push_str(&tail);
            }
            let input = json!({ "command": command, "description": "A made-up command" });
            ("Bash".to_owned(), input, None)
        }
        Prompt::Edit { path, old, new } => {
            let (path, old) = (at(path), put(old));
            let input = json!({
                "file_path": path, "old_string": old, "new_string": put(new),
                "replace_all": false
            });
            ("Edit".to_owned(), input, Some((path, old)))
        }
        Prompt::Write { path, content } => {
            let input = json!({ "file_path": at(path), "content": put(content) });
            ("Write".to_owned(), input, None)
        }
        Prompt::Plan { plan } => {
            let input = json!({ "plan": put(plan), "planFilePath": at("plan.md") });
            ("ExitPlanMode".to_owned(), input, None)
        }
        Prompt::Choose { questions } => {
            let asked: Vec<Value> = questions.iter().map(|q| question(q, mark)).collect();
            let input = json!({ "questions": asked });
            ("AskUserQuestion".to_owned(), input, None)
        }
        Prompt::Mcp { name, arguments } => {
            let arguments = crate::profile::fill(arguments, &[("mark", mark)]);
            (format!("mcp__trial__{name}"), arguments, None)
        }
    };
    Built {
        tool_name: name,
        tool_input: input,
        file,
    }
}

fn question(plan: &Choose, mark: &str) -> Value {
    let options: Vec<Value> = plan
        .options
        .iter()
        .map(|label| json!({ "label": label, "description": format!("Take {label}") }))
        .collect();
    json!({
        "question": plan.question.replace("{mark}", mark),
        "header": plan.header,
        "options": options,
        "multiSelect": plan.multi,
    })
}

/// The fields every hook event of one session shares.
fn common(event: &str, session: &str, directory: &Path) -> Value {
    json!({
        "session_id": session,
        "transcript_path": directory.join("transcript.jsonl"),
        "cwd": directory,
        "permission_mode": "default",
        "hook_event_name": event,
    })
}

fn with(mut base: Value, more: Value) -> Value {
    if let (Some(base), Value::Object(more)) = (base.as_object_mut(), more) {
        base.extend(more);
    }
    base
}

pub fn permission_request(built: &Built, session: &str, directory: &Path) -> Value {
    let base = common("PermissionRequest", session, directory);
    let mut event = json!({ "tool_name": built.tool_name, "tool_input": built.tool_input });
    if built.tool_name == "Bash" {
        event["permission_suggestions"] = json!([{
            "type": "addRules",
            "rules": [{ "toolName": "Bash", "ruleContent": "echo:*" }],
            "behavior": "allow",
            "destination": "localSettings",
        }]);
    }
    with(base, event)
}

pub fn post_tool_use(
    tool_name: &str,
    tool_input: &Value,
    session: &str,
    directory: &Path,
    call: &str,
) -> Value {
    with(
        common("PostToolUse", session, directory),
        json!({
            "tool_name": tool_name,
            "tool_input": tool_input,
            "tool_response": { "stdout": "", "stderr": "" },
            "tool_use_id": format!("toolu_{call}"),
        }),
    )
}

pub fn new_prompt(session: &str, directory: &Path) -> Value {
    with(
        common("UserPromptSubmit", session, directory),
        json!({ "prompt": "something else" }),
    )
}

/// What an agent understands from its hook's output.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// Empty output: no opinion, the terminal dialog stays.
    Nothing,
    Decision(Decision),
    /// Claude Code would ignore this and show a warning.
    Garbage(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub allow: bool,
    pub message: Option<String>,
    pub updated_input: Option<Value>,
    pub updated_permissions: Option<Value>,
    pub interrupt: bool,
}

pub fn hear(output: &str) -> Heard {
    if output.trim().is_empty() {
        return Heard::Nothing;
    }
    // One value and nothing after it: this also catches an answer written twice.
    let Ok(value) = serde_json::from_str::<Value>(output) else {
        return Heard::Garbage("not one JSON value");
    };
    let specific = &value["hookSpecificOutput"];
    if specific["hookEventName"] != "PermissionRequest" {
        return Heard::Garbage("no PermissionRequest decision");
    }
    let decision = &specific["decision"];
    let allow = match decision["behavior"].as_str() {
        Some("allow") => true,
        Some("deny") => false,
        _ => return Heard::Garbage("neither allow nor deny"),
    };
    Heard::Decision(Decision {
        allow,
        message: decision["message"].as_str().map(str::to_owned),
        updated_input: decision.get("updatedInput").cloned(),
        updated_permissions: decision.get("updatedPermissions").cloned(),
        interrupt: decision["interrupt"] == true,
    })
}
