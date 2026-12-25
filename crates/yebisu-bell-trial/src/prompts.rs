//! The JSON that Claude Code writes to its hooks, and what its answer must
//! look like (notes/agent-hooks.md, sections 2.2, 2.3 and 2.6).

use std::path::Path;

use serde_json::{Value, json};

use crate::schedule::{Choose, Prompt};

#[derive(Clone, Debug)]
pub struct Built {
    pub tool_name: String,
    pub tool_input: Value,
    /// Lasting permissions that Claude Code proposes with the question.
    pub suggestions: Value,
    /// File the tool wants to change, with its content before.
    pub file: Option<(String, String)>,
}

impl Built {
    pub fn is_same_call(&self, other: &Self) -> bool {
        (&self.tool_name, &self.tool_input) == (&other.tool_name, &other.tool_input)
    }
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
        // Not a tool. The message is kept where the others keep their text.
        Prompt::Turn { message } => (String::new(), json!({ "message": put(message) }), None),
    };
    Built {
        suggestions: suggestions(&name),
        tool_name: name,
        tool_input: input,
        file,
    }
}

/// As in the samples of Claude Code 2.1.358.
fn suggestions(tool: &str) -> Value {
    match tool {
        "Bash" => json!([{
            "type": "addRules",
            "rules": [{ "toolName": "Bash", "ruleContent": "echo:*" }],
            "behavior": "allow",
            "destination": "localSettings",
        }]),
        "Edit" | "Write" => json!([
            { "type": "setMode", "mode": "acceptEdits", "destination": "session" }
        ]),
        tool if tool.starts_with("mcp__") => json!([{
            "type": "addRules", "rules": [{ "toolName": tool }], "behavior": "allow",
            "destination": "localSettings",
        }]),
        _ => Value::Null,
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

/// What every hook event of one session shares.
#[derive(Clone, Debug)]
pub struct Session<'a> {
    pub id: &'a str,
    /// The person's prompt that this turn works on.
    pub prompt: &'a str,
    pub transcript: &'a Path,
    pub directory: &'a Path,
}

impl Session<'_> {
    fn event(&self, name: &str, more: Value) -> Value {
        let mut event = json!({
            "session_id": self.id,
            "transcript_path": self.transcript,
            "cwd": self.directory,
            "prompt_id": self.prompt,
            "permission_mode": "default",
            "hook_event_name": name,
        });
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        event
    }

    /// Comes just before the question and is the only one of the two that
    /// carries the number of the call.
    pub fn pre_tool_use(&self, built: &Built, call: &str) -> Value {
        let more = json!({
            "tool_name": built.tool_name, "tool_input": built.tool_input, "tool_use_id": call,
        });
        self.event("PreToolUse", more)
    }

    pub fn permission_request(&self, built: &Built) -> Value {
        let mut more = json!({ "tool_name": built.tool_name, "tool_input": built.tool_input });
        if !built.suggestions.is_null() {
            more["permission_suggestions"] = built.suggestions.clone();
        }
        self.event("PermissionRequest", more)
    }

    /// `input` is what the tool really got: it may differ from the question's.
    pub fn post_tool_use(&self, tool: &str, input: &Value, call: &str) -> Value {
        let more = json!({
            "tool_name": tool, "tool_input": input, "tool_use_id": call, "duration_ms": 1,
            "tool_response": { "stdout": "done", "stderr": "", "interrupted": false },
        });
        self.event("PostToolUse", more)
    }

    /// Esc in the dialog.
    pub fn interrupt(&self) -> Value {
        let more = json!({ "source": "user", "reason": "permission_denied", "via": "terminal" });
        self.event("Interrupt", more)
    }

    /// The turn is over, and the agent rests.
    pub fn stop(&self, message: &str) -> Value {
        let more = json!({
            "stop_hook_active": false, "last_assistant_message": message,
            "background_tasks": [], "session_crons": [],
        });
        self.event("Stop", more)
    }

    pub fn session_end(&self) -> Value {
        self.event("SessionEnd", json!({ "reason": "other" }))
    }

    pub fn new_prompt(&self) -> Value {
        self.event("UserPromptSubmit", json!({ "prompt": "something else" }))
    }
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
