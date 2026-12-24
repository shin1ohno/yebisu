//! Codex: requests its app server sends to every client, and the `result` of
//! the one JSON-RPC response that answers them.
//!
//! A request that [`Request::parse`] does not know must be left alone. Any
//! response, an error too, would use it up and close the prompt in the
//! owner's terminal.

use super::{
    Facts, Permission, Verdict, compact, diff, place,
    questions::{self, Answer, Question},
    shown_path, verdict,
};
use crate::{
    Error, Result,
    card::{Kind, Reply},
    desk::Commit,
    policy::{self, Policy, Risk},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fmt};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE_CHANGE: &str = "item/fileChange/requestApproval";
const USER_INPUT: &str = "item/tool/requestUserInput";
const AGENT: &str = "codex";
/// How the terminal client marks words that are not one of the options.
const OWN_WORDS: &str = "user_note: ";

/// One request of the server, with only what is needed here.
#[derive(Clone)]
pub struct Request {
    pub thread: String,
    pub turn: String,
    pub item: String,
    ask: Kinds,
}

#[derive(Clone)]
enum Kinds {
    Command(Box<Command>),
    FileChange(FileChange),
    UserInput(UserInput),
}

/// Names no content, so a log line can never carry a question.
impl fmt::Debug for Request {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Request")
            .field("method", &self.method())
            .field("item", &self.item)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Origin {
    thread_id: String,
    turn_id: String,
    item_id: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Command {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    network_approval_context: Option<Network>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    additional_permissions: Value,
    #[serde(default)]
    available_decisions: Option<Vec<Value>>,
}

#[derive(Clone, Deserialize)]
struct Network {
    host: String,
    #[serde(default)]
    protocol: Value,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileChange {
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    grant_root: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserInput {
    questions: Vec<Asked>,
    #[serde(default)]
    auto_resolution_ms: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    id: String,
    #[serde(default)]
    header: String,
    question: String,
    #[serde(default)]
    is_other: bool,
    #[serde(default)]
    is_secret: bool,
    #[serde(default)]
    options: Option<Vec<AskedOption>>,
}

#[derive(Clone, Deserialize)]
struct AskedOption {
    label: String,
    #[serde(default)]
    description: String,
}

impl Request {
    /// Reads a server request, or returns `None` for a method that is not a
    /// question this adapter knows. The caller bounds the size of the message.
    pub fn parse(method: &str, params: &Value) -> Result<Option<Self>> {
        fn read<'de, T: Deserialize<'de>>(params: &'de Value) -> Result<T> {
            T::deserialize(params).map_err(|_| Error::Json)
        }
        let ask = match method {
            COMMAND => Kinds::Command(read(params)?),
            FILE_CHANGE => Kinds::FileChange(read(params)?),
            USER_INPUT => Kinds::UserInput(read(params)?),
            _ => return Ok(None),
        };
        let origin: Origin = read(params)?;
        Ok(Some(Self {
            thread: origin.thread_id,
            turn: origin.turn_id,
            item: origin.item_id,
            ask,
        }))
    }

    pub fn method(&self) -> &'static str {
        match self.ask {
            Kinds::Command(_) => COMMAND,
            Kinds::FileChange(_) => FILE_CHANGE,
            Kinds::UserInput(_) => USER_INPUT,
        }
    }

    /// When Codex goes on by itself, in milliseconds after asking. Its field
    /// `isBlocking` is not used: Codex 0.180.0 sends `false` for questions that
    /// its turn does wait for.
    pub fn resolves_itself_after_ms(&self) -> Option<u64> {
        match &self.ask {
            Kinds::UserInput(input) => input.auto_resolution_ms,
            Kinds::Command(_) | Kinds::FileChange(_) => None,
        }
    }
}

/// What the request leaves out and the caller knows from the thread.
#[derive(Clone, Copy, Default)]
pub struct Context<'a> {
    /// The folder of the thread.
    pub folder: &'a str,
    /// `changes` of the `fileChange` item that the request names.
    pub changes: Option<&'a Value>,
}

pub type Prepared = super::Prepared<Responder>;

pub fn prepare(request: &Request, policy: &Policy, context: Context<'_>) -> Prepared {
    match &request.ask {
        Kinds::Command(command) => command.prepare(policy, context),
        Kinds::FileChange(change) => change.prepare(policy, context),
        Kinds::UserInput(input) => input.prepare(policy, context),
    }
}

fn permission<'a>(folder: &'a str, title: &str, question: &'a str) -> Permission<'a> {
    Permission {
        agent: AGENT,
        folder,
        kind: Kind::Approval,
        title: title.to_owned(),
        body: String::new(),
        question,
        allow: "許可",
        deny: "拒否",
        evidence: String::new(),
        risk: None,
        can_allow: true,
        // Codex takes a decision here, not words.
        reply: Reply::None,
    }
}

fn approval(permission: Permission<'_>, policy: &Policy) -> Prepared {
    let can_allow = permission.can_allow;
    Prepared {
        ask: permission.ask(policy),
        responder: Responder(Form::Approval { can_allow }),
    }
}

impl Command {
    fn prepare(&self, policy: &Policy, context: Context<'_>) -> Prepared {
        let folder = self.cwd.as_deref().unwrap_or(context.folder);
        let mut facts = Facts::default();
        facts.add(
            "エージェントの説明",
            self.reason.as_deref().unwrap_or_default(),
        );
        let offered = self.available_decisions.as_ref().is_none_or(|decisions| {
            decisions
                .iter()
                .any(|decision| decision.as_str() == Some("accept"))
        });
        if let Some(network) = &self.network_approval_context {
            let protocol = network.protocol.as_str().unwrap_or_default();
            let target = format!("{} {protocol}", network.host);
            facts.add("接続先", &target);
            return approval(
                Permission {
                    body: target.clone(),
                    evidence: facts.before(""),
                    risk: policy.owner_rule(&target),
                    can_allow: offered && !network.host.trim().is_empty(),
                    ..permission(
                        folder,
                        "ネットワーク接続",
                        "この接続先への通信を許可してよいですか",
                    )
                },
                policy,
            );
        }
        let command = self.command.as_deref().unwrap_or_default();
        facts.add("フォルダ", folder);
        let mut risk = policy.command_risk(command);
        if !self.additional_permissions.is_null() {
            facts.add("追加の権限", &compact(&self.additional_permissions));
            risk = Some(Risk::Unguarded);
        }
        // Input for a program that already runs is not a command line, and
        // what reads it is not known here.
        let (title, question) = match self.kind.as_deref() {
            None | Some("command" | "humanCommand") => {
                ("コマンドの実行", "このコマンドを実行してよいですか")
            }
            _ => {
                risk = Some(Risk::Unseen);
                ("実行中のプログラムへの入力", "この入力を送ってよいですか")
            }
        };
        let empty = command.trim().is_empty();
        approval(
            Permission {
                body: if empty {
                    "コマンドの内容を受け取れませんでした。端末で確認してください。".to_owned()
                } else {
                    policy::inner_script(command).unwrap_or_else(|| command.to_owned())
                },
                evidence: facts.before(command),
                risk,
                can_allow: offered && !empty,
                ..permission(folder, title, question)
            },
            policy,
        )
    }
}

#[derive(Deserialize)]
struct Changed {
    path: String,
    #[serde(default)]
    kind: Value,
    diff: String,
}

impl FileChange {
    fn prepare(&self, policy: &Policy, context: Context<'_>) -> Prepared {
        let folder = context.folder;
        let changes = context
            .changes
            .and_then(|changes| Vec::<Changed>::deserialize(changes).ok())
            .filter(|changes| !changes.is_empty());
        let mut facts = Facts::default();
        facts.add(
            "エージェントの説明",
            self.reason.as_deref().unwrap_or_default(),
        );
        let mut risk = None;
        if let Some(root) = &self.grant_root {
            facts.add("このフォルダへの書き込みも以後許可します", root);
            risk = Some(Risk::Unguarded);
        }
        let mut body = String::new();
        let mut evidence = String::new();
        for change in changes.iter().flatten() {
            let shown = shown_path(&change.path, folder);
            let kind = change.kind.get("type").and_then(Value::as_str);
            let (label, lines) = match kind {
                Some("add") => ("追加", diff::all('+', &change.diff)),
                Some("delete") => ("削除", diff::all('-', &change.diff)),
                _ => ("変更", change.diff.replace("\r\n", "\n").replace('\r', "␍")),
            };
            let moved = change.kind.get("move_path").and_then(Value::as_str);
            let target = moved.map_or_else(|| shown.clone(), |path| shown_path(path, folder));
            let ending = if lines.ends_with('\n') { "" } else { "\n" };
            body.push_str(&format!("{label}: {target}\n{lines}{ending}"));
            evidence.push_str(&format!("--- {shown}\n+++ {target}\n{lines}{ending}"));
            risk = risk
                .or_else(|| policy.write_risk(&change.path, folder))
                .or_else(|| policy.write_risk(moved?, folder));
        }
        let known = changes.is_some();
        approval(
            Permission {
                body: if known {
                    body
                } else {
                    "変更の内容を受け取れませんでした。端末で確認してください。".to_owned()
                },
                evidence: facts.before(&evidence),
                risk,
                can_allow: known,
                ..permission(folder, "ファイルの変更", "このファイルを変更してよいですか")
            },
            policy,
        )
    }
}

impl UserInput {
    fn prepare(&self, policy: &Policy, context: Context<'_>) -> Prepared {
        let asked: Vec<Question> = self
            .questions
            .iter()
            .map(|asked| {
                let options = asked.options.as_deref().unwrap_or_default();
                Question {
                    header: asked.header.clone(),
                    text: asked.question.clone(),
                    options: options
                        .iter()
                        .map(|option| Answer {
                            label: option.label.clone(),
                            description: option.description.clone(),
                            preview: String::new(),
                        })
                        .collect(),
                    multi: false,
                    own: asked.is_other || options.is_empty(),
                }
            })
            .collect();
        let mut ids = HashSet::new();
        let secret = self.questions.iter().any(|asked| asked.is_secret);
        let answerable = !secret
            && questions::is_clear(&asked)
            && self
                .questions
                .iter()
                .all(|asked| ids.insert(asked.id.as_str()));
        let refusal = if secret {
            "秘密の値を尋ねています。端末で入力してください。"
        } else {
            "この質問は端末で答えてください。"
        };
        let ask = questions::ask(
            AGENT,
            place(context.folder),
            &asked,
            answerable,
            refusal,
            policy,
        );
        let form = if answerable {
            let ids = self.questions.iter().map(|asked| asked.id.clone());
            Form::Questions {
                ids: ids.collect(),
                asked,
            }
        } else {
            Form::Nothing
        };
        Prepared {
            ask,
            responder: Responder(form),
        }
    }
}

/// Writes the accepted answer of one request.
#[derive(Clone)]
pub struct Responder(Form);

#[derive(Clone)]
enum Form {
    Approval {
        can_allow: bool,
    },
    Questions {
        ids: Vec<String>,
        asked: Vec<Question>,
    },
    /// Shown, but only the terminal can answer it.
    Nothing,
}

impl fmt::Debug for Responder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.0 {
            Form::Approval { .. } => "Responder(approval)",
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

    /// The `result` of the JSON-RPC response for `commit`.
    pub fn respond(&self, commit: &Commit) -> Result<Value> {
        match &self.0 {
            Form::Nothing => Err(Error::Shape("answer")),
            Form::Approval { can_allow } => match verdict(commit, *can_allow)? {
                Verdict::Allow => Ok(json!({ "decision": "accept" })),
                // Codex goes on with "rejected by user"; `cancel` would also
                // end its turn and leave it waiting at the terminal.
                Verdict::Deny => Ok(json!({ "decision": "decline" })),
                Verdict::Said(_) => Err(Error::Shape("answer")),
            },
            Form::Questions { ids, asked } => {
                let picked = questions::picked(asked, commit)?;
                let mut answers = Map::new();
                for (id, picked) in ids.iter().zip(picked) {
                    let mut said = picked.labels;
                    said.extend(picked.own.map(|words| format!("{OWN_WORDS}{words}")));
                    answers.insert(id.clone(), json!({ "answers": said }));
                }
                Ok(json!({ "answers": answers }))
            }
        }
    }
}
