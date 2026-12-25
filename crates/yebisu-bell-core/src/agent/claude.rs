//! Claude Code: the JSON its `PermissionRequest` hook gets on standard input,
//! and the one line the waiting hook prints when a device has answered.
//!
//! The answer goes to the output of the process that asked, so it cannot reach
//! another question. A hook that prints nothing leaves the terminal's own
//! dialog as it is; every error here must end that way.

mod call;
mod ended;
mod mend;

use super::{
    MAX_PAYLOAD, Verdict,
    questions::{self, Answer, Question},
    verdict,
};
use crate::{Error, Result, card::MAX_CHOICES, desk::Commit, policy::Policy};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fmt};

pub use ended::turn_ended;

const EVENT: &str = "PermissionRequest";
const ASK_TOOL: &str = "AskUserQuestion";
const PLAN_TOOL: &str = "ExitPlanMode";
const AGENT: &str = "claude";

/// The agent reads these when the person gave no reason.
const DENIED: &str = "The user denied this request from a paired device. Do not retry it or work \
                      around it; ask what they want instead.";
const KEEP_PLANNING: &str =
    "The user wants you to keep planning. Ask what should change in the plan.";

/// What a hook request says, as far as it is needed here.
#[derive(Clone, PartialEq)]
pub struct Payload {
    pub event: String,
    pub session: String,
    /// The person's prompt this call belongs to. With the tool and its input it
    /// finds the `PreToolUse` event of the same call.
    pub prompt: String,
    /// The file where Claude later writes who decided this call.
    pub transcript: String,
    /// The folder Claude works in.
    pub folder: String,
    pub mode: String,
    /// The subagent that asks, when it is not the session itself.
    pub subagent: Option<String>,
    pub tool: String,
    /// The tool's arguments exactly as received; an answer may have to repeat them.
    pub input: Value,
    /// The MCP server of the tool, by Claude's own account.
    pub server: Option<String>,
    /// Halves of characters were replaced to read this at all, so `input` may
    /// not be exactly what Claude sent and cannot be repeated to it.
    pub mended: bool,
}

/// Names no argument, so a log line can never carry a question.
impl fmt::Debug for Payload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Payload")
            .field("event", &self.event)
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Wire {
    hook_event_name: String,
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    prompt_id: Option<String>,
    #[serde(default)]
    transcript_path: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
    #[serde(default)]
    mcp_server: Value,
}

impl Payload {
    pub fn parse(json: &[u8]) -> Result<Self> {
        if json.len() > MAX_PAYLOAD {
            return Err(Error::Size("hook input"));
        }
        let (wire, mended) = match serde_json::from_slice::<Wire>(json) {
            Ok(wire) => (wire, false),
            Err(_) => {
                let mended = mend::halves(json).ok_or(Error::Json)?;
                let wire = serde_json::from_slice(&mended).map_err(|_| Error::Json)?;
                (wire, true)
            }
        };
        let server = wire.mcp_server.get("name").and_then(Value::as_str);
        Ok(Self {
            event: wire.hook_event_name,
            session: wire.session_id,
            prompt: wire.prompt_id.unwrap_or_default(),
            transcript: wire.transcript_path,
            folder: wire.cwd,
            mode: wire.permission_mode.unwrap_or_default(),
            subagent: wire.agent_id,
            tool: wire.tool_name,
            server: server.map(str::to_owned),
            input: wire.tool_input,
            mended,
        })
    }

    /// The file this call would change. [`prepare_with`] shows a better diff
    /// when it gets that file's current text.
    pub fn changed_file(&self) -> Option<&str> {
        let key = match self.tool.as_str() {
            "Edit" | "MultiEdit" | "Write" => "file_path",
            _ => return None,
        };
        self.input.get(key).and_then(Value::as_str)
    }
}

/// Why a hook has to return at once, without an opinion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Another hook event.
    OtherEvent,
    /// A subagent asks. Claude waits for its hooks before it draws the dialog,
    /// so holding one hides the question from the terminal. The caller may
    /// still hold it while nobody is there ([`Policy::subagents`]).
    Subagent,
    /// Claude will refuse the call by itself; nobody is being asked.
    NoPrompt,
}

/// Whether the hook must not wait for a device. A run without a terminal
/// (`claude -p`) cannot be told from the payload; the hook program checks that.
pub fn must_not_hold(payload: &Payload) -> Option<Reason> {
    if payload.event != EVENT || payload.tool.is_empty() {
        Some(Reason::OtherEvent)
    } else if payload.subagent.is_some() {
        Some(Reason::Subagent)
    } else if payload.mode == "dontAsk" {
        Some(Reason::NoPrompt)
    } else {
        None
    }
}

pub type Prepared = super::Prepared<Responder>;

/// [`prepare_with`], without a look at the changed file.
pub fn prepare(payload: &Payload, policy: &Policy) -> Result<Prepared> {
    prepare_with(payload, policy, None)
}

/// Makes the question for the devices. `current` is the text of
/// [`Payload::changed_file`] now, or `None` when it does not exist or was not
/// read.
pub fn prepare_with(payload: &Payload, policy: &Policy, current: Option<&str>) -> Result<Prepared> {
    if payload.event != EVENT || payload.tool.is_empty() {
        return Err(Error::Shape("hook event"));
    }
    if payload.tool == ASK_TOOL {
        return Ok(prepare_questions(payload, policy));
    }
    let permission = call::describe(payload, policy, current);
    let form = if payload.tool == PLAN_TOOL {
        Form::Plan {
            can_allow: permission.can_allow,
            input: payload.input.clone(),
        }
    } else {
        Form::Call {
            can_allow: permission.can_allow,
        }
    };
    Ok(Prepared {
        ask: permission.ask(policy),
        responder: Responder(form),
    })
}

#[derive(Deserialize)]
struct WireQuestion {
    question: String,
    #[serde(default)]
    header: String,
    options: Vec<WireOption>,
    #[serde(default, rename = "multiSelect")]
    multi: bool,
}

#[derive(Deserialize)]
struct WireOption {
    label: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    preview: Option<String>,
}

fn prepare_questions(payload: &Payload, policy: &Policy) -> Prepared {
    let asked: Vec<Question> = payload
        .input
        .get("questions")
        .and_then(|list| Vec::<WireQuestion>::deserialize(list).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|asked| Question {
            header: asked.header,
            text: asked.question,
            options: asked
                .options
                .into_iter()
                .map(|option| Answer {
                    label: option.label,
                    description: option.description,
                    preview: option.preview.unwrap_or_default(),
                })
                .collect(),
            multi: asked.multi,
            own: true,
        })
        .collect();
    let answerable = !payload.mended
        && questions::is_clear(&asked)
        && asked.iter().all(|question| !question.options.is_empty())
        && can_be_told_apart(&asked);
    let form = match payload.input.as_object() {
        Some(input) if answerable => Form::Questions {
            input: input.clone(),
            asked: asked.clone(),
        },
        _ => Form::Nothing,
    };
    let ask = questions::ask(
        AGENT,
        super::place(&payload.folder),
        &asked,
        !matches!(form, Form::Nothing),
        "この質問は端末で答えてください。",
        policy,
    );
    Prepared {
        ask,
        responder: Responder(form),
    }
}

/// Labels with commas are compared in every combination, up to this size.
const MAX_JOINED: usize = 16 * 1024;

/// Claude files answers under the text of their question and joins several
/// labels into one text. Both must stay unambiguous.
fn can_be_told_apart(asked: &[Question]) -> bool {
    let mut texts = HashSet::new();
    asked.iter().all(|question| {
        texts.insert(question.text.as_str()) && (!question.multi || joins_are_unique(question))
    })
}

fn joins_are_unique(question: &Question) -> bool {
    let labels: Vec<&str> = question
        .options
        .iter()
        .map(|option| option.label.as_str())
        .collect();
    if !labels.iter().any(|label| label.contains(", ")) {
        return true;
    }
    if labels.iter().map(|label| label.len()).sum::<usize>() > MAX_JOINED {
        return false;
    }
    // At most 256: a card has no more than eight choices.
    let mut joined = HashSet::new();
    (0..1_u32 << labels.len().min(MAX_CHOICES)).all(|selection| {
        let picked: Vec<&str> = labels
            .iter()
            .enumerate()
            .filter(|(at, _)| selection & (1 << at) != 0)
            .map(|(_, label)| *label)
            .collect();
        joined.insert(picked.join(", "))
    })
}

/// Writes the accepted answer of one question.
#[derive(Clone)]
pub struct Responder(Form);

#[derive(Clone)]
enum Form {
    Call {
        can_allow: bool,
    },
    Plan {
        can_allow: bool,
        input: Value,
    },
    Questions {
        input: Map<String, Value>,
        asked: Vec<Question>,
    },
    /// Shown, but only the terminal can answer it.
    Nothing,
}

impl fmt::Debug for Responder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.0 {
            Form::Call { .. } => "Responder(call)",
            Form::Plan { .. } => "Responder(plan)",
            Form::Questions { .. } => "Responder(questions)",
            Form::Nothing => "Responder(nothing)",
        })
    }
}

impl Responder {
    /// Whether a device can answer at all.
    pub fn is_answerable(&self) -> bool {
        !matches!(self.0, Form::Nothing)
    }

    /// The hook's whole output for `commit`: one line of JSON.
    pub fn respond(&self, commit: &Commit) -> Result<String> {
        let decision = match &self.0 {
            Form::Nothing => return Err(Error::Shape("answer")),
            Form::Call { can_allow } => match verdict(commit, *can_allow)? {
                Verdict::Allow => json!({ "behavior": "allow" }),
                Verdict::Deny => deny(DENIED),
                Verdict::Said(words) => deny(words),
            },
            // Claude ignores an allowed plan or question without its input. The
            // mode is named so that a plan never starts with edits allowed.
            Form::Plan { can_allow, input } => match verdict(commit, *can_allow)? {
                Verdict::Allow => json!({
                    "behavior": "allow",
                    "updatedInput": input,
                    "updatedPermissions": [
                        { "type": "setMode", "mode": "default", "destination": "session" }
                    ],
                }),
                Verdict::Deny => deny(KEEP_PLANNING),
                Verdict::Said(words) => deny(words),
            },
            Form::Questions { input, asked } => {
                let picked = questions::picked(asked, commit)?;
                let mut answers = Map::new();
                for (question, picked) in asked.iter().zip(picked) {
                    let mut said = picked.labels;
                    said.extend(picked.own);
                    answers.insert(question.text.clone(), Value::String(said.join(", ")));
                }
                let mut input = input.clone();
                input.insert("answers".to_owned(), Value::Object(answers));
                json!({ "behavior": "allow", "updatedInput": input })
            }
        };
        serde_json::to_string(&json!({
            "hookSpecificOutput": { "hookEventName": EVENT, "decision": decision }
        }))
        .map_err(|_| Error::Json)
    }
}

fn deny(message: &str) -> Value {
    json!({ "behavior": "deny", "message": message })
}
