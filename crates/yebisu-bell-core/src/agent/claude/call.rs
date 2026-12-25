//! The tools that wait for permission, in words for a person.

use super::{AGENT, PLAN_TOOL, Payload};
use crate::{
    agent::{
        Arguments, EXPLANATION, FOLDER, Facts, Permission, compact,
        diff::{self, Scope},
        pretty, shown_path, trimmed,
    },
    card::{Effect, Kind, MAX_BODY},
    policy::{Policy, Risk},
    text,
};
use serde_json::{Map, Value};
use std::borrow::Cow;

/// A file larger than this is not compared, and a change that would make one
/// larger is not carried out for show.
const MAX_FILE: usize = 4 * 1024 * 1024;
/// Edits of one `MultiEdit` call that are shown.
const MAX_EDITS: usize = 256;
/// How much text the edits of one call may be carried out on, in bytes. Each
/// edit reads the whole file again.
const MAX_EDITED: usize = 32 * 1024 * 1024;

pub(super) fn describe<'a>(
    payload: &'a Payload,
    policy: &Policy,
    current: Option<&str>,
) -> Permission<'a> {
    let empty = Map::new();
    let input = payload.input.as_object().unwrap_or(&empty);
    let text = |name: &str| input.get(name).and_then(Value::as_str);
    let call = Call {
        payload,
        policy,
        input,
    };
    match payload.tool.as_str() {
        PLAN_TOOL => call.plan(text("plan")),
        "Edit" | "MultiEdit" | "Write" => match text("file_path") {
            Some(path) => call.file(path, current),
            None => call.other(),
        },
        "NotebookEdit" => match text("notebook_path") {
            Some(path) => call.notebook(path),
            None => call.other(),
        },
        "Read" | "Glob" | "Grep" => call.read(text("file_path").or(text("path"))),
        "WebFetch" => match text("url") {
            Some(url) => call.fetch(url, text("prompt").unwrap_or_default()),
            None => call.other(),
        },
        "WebSearch" => match text("query") {
            Some(query) => call.search(query),
            None => call.other(),
        },
        "PowerShell" => call.other(),
        name if name.starts_with("mcp__") => call.server_tool(),
        // `Bash`, `Monitor`, and whatever else runs a command line.
        _ => match text("command") {
            Some(command) => call.command(command),
            None => call.other(),
        },
    }
}

struct Call<'a, 'b> {
    payload: &'a Payload,
    policy: &'b Policy,
    input: &'b Map<String, Value>,
}

impl<'a> Call<'a, '_> {
    fn text(&self, name: &str) -> &str {
        self.input.get(name).and_then(Value::as_str).unwrap_or("")
    }

    /// Whether a switch is on. A value of another type counts as on, so that it
    /// is never passed over.
    fn is_set(&self, name: &str) -> bool {
        !matches!(
            self.input.get(name),
            None | Some(Value::Null | Value::Bool(false))
        )
    }

    fn permission(
        &self,
        question: &'a str,
        body: String,
        evidence: String,
        risk: Option<Risk>,
    ) -> Permission<'a> {
        Permission {
            agent: AGENT,
            folder: &self.payload.folder,
            kind: Kind::Approval,
            title: self.payload.tool.clone(),
            body,
            question,
            allow: "許可",
            deny: "拒否",
            evidence,
            // Half a character was replaced: this is not quite what would run.
            risk: risk.or_else(|| self.payload.mended.then_some(Risk::Unreadable)),
            effect: Effect::Allow,
            can_allow: true,
            reply: self.policy.reply(),
        }
    }

    fn command(&self, command: &str) -> Permission<'a> {
        let unguarded = self.is_set("dangerouslyDisableSandbox");
        let mut facts = Facts::default();
        facts.path(FOLDER, &self.payload.folder);
        facts.add(EXPLANATION, self.text("description"));
        if self.is_set("run_in_background") {
            facts.note("バックグラウンドで実行します");
        }
        if unguarded {
            facts.note("サンドボックスの外で実行します");
        }
        let arguments = Arguments {
            shown: &[
                "command",
                "description",
                "dangerouslyDisableSandbox",
                "run_in_background",
            ],
            minor: &["persistent", "timeout", "timeout_ms"],
        };
        let unknown = facts.rest(self.input, arguments);
        let risk = unguarded
            .then_some(Risk::Unguarded)
            .or_else(|| self.policy.command_risk(command))
            .or_else(|| unfamiliar(&unknown));
        self.permission(
            "このコマンドを実行してよいですか",
            unknown.unwrap_or_default() + command,
            facts.before(command),
            risk,
        )
    }

    fn file(&self, path: &str, current: Option<&str>) -> Permission<'a> {
        let shown = shown_path(path, &self.payload.folder);
        let writes = self.payload.tool == "Write";
        let current = current.filter(|text| text.len() <= MAX_FILE);
        let mut facts = Facts::default();
        let change = if writes {
            self.input
                .get("content")
                .and_then(Value::as_str)
                .map(|content| Change::written(content, current))
        } else {
            self.edits().map(|edits| Change::edited(&edits, current))
        };
        // Arguments of an unknown shape: show them as they came.
        let Some(change) = change else {
            return self.other();
        };
        match change.basis {
            Basis::Alone if current.is_some() => {
                facts.note("今のファイルとは一致しません。行番号は分かりません");
            }
            Basis::TooMuch => facts.note("変更が大きいため、今のファイルとは比べていません"),
            Basis::Alone | Basis::File => {}
        }
        let mut risk = self.policy.write_risk(path, &self.payload.folder);
        if !change.complete {
            facts.note("変更が多いため、一部だけを表示しています");
            risk = risk.or(Some(Risk::Unreadable));
        }
        let shown_arguments: &[&str] = match self.payload.tool.as_str() {
            "Write" => &["file_path", "content"],
            "MultiEdit" => &["file_path", "edits"],
            _ => EDIT_ARGUMENTS,
        };
        let arguments = Arguments {
            shown: shown_arguments,
            minor: &[],
        };
        let unknown = facts.rest(self.input, arguments);
        risk = risk.or_else(|| unfamiliar(&unknown));
        let evidence = if change.is_diff {
            format!("--- {shown}\n+++ {shown}\n{}", change.wide)
        } else {
            facts.path("ファイル", &shown);
            change.wide
        };
        self.permission(
            if writes {
                "このファイルに書き込んでよいですか"
            } else {
                "このファイルを変更してよいですか"
            },
            format!("{shown}\n{}{}", unknown.unwrap_or_default(), change.narrow),
            facts.before(&evidence),
            risk,
        )
    }

    /// The edits of `Edit` and `MultiEdit`, or `None` when they have another
    /// shape than expected.
    fn edits(&self) -> Option<Vec<Edit<'_>>> {
        if self.payload.tool == "Edit" {
            return Some(vec![Edit::new(self.input)?]);
        }
        let edits = self.input.get("edits")?.as_array()?;
        let edits: Option<Vec<Edit<'_>>> = edits
            .iter()
            .map(|edit| {
                let known = |name: &String| EDIT_ARGUMENTS.contains(&name.as_str());
                let edit = edit.as_object().filter(|edit| edit.keys().all(known))?;
                Edit::new(edit)
            })
            .collect();
        edits.filter(|edits| !edits.is_empty())
    }

    fn notebook(&self, path: &str) -> Permission<'a> {
        let shown = shown_path(path, &self.payload.folder);
        let source = self.text("new_source");
        let mut action = match self.input.get("edit_mode").map(Value::as_str) {
            Some(Some("insert")) => "セルを追加します",
            Some(Some("delete")) => "セルを削除します",
            None | Some(Some("replace")) => "セルを置き換えます",
            Some(_) => return self.other(),
        }
        .to_owned();
        let cell = text::clean_line(self.text("cell_id"));
        if !cell.is_empty() {
            action = format!("{action}: {cell}");
        }
        let mut facts = Facts::default();
        facts.path("ファイル", &shown);
        facts.note(&action);
        let arguments = Arguments {
            shown: &["notebook_path", "new_source", "edit_mode", "cell_id"],
            minor: &["cell_type"],
        };
        let unknown = facts.rest(self.input, arguments);
        let risk = self.policy.write_risk(path, &self.payload.folder);
        self.permission(
            "このファイルを変更してよいですか",
            format!(
                "{shown}\n{action}\n{}{source}",
                unknown.as_deref().unwrap_or_default()
            ),
            facts.before(source),
            risk.or_else(|| unfamiliar(&unknown)),
        )
    }

    fn read(&self, path: Option<&str>) -> Permission<'a> {
        let path = path.unwrap_or(&self.payload.folder);
        let shown = shown_path(path, &self.payload.folder);
        let evidence = pretty(&self.payload.input);
        let body = match self.text("pattern") {
            "" => shown,
            pattern => format!("{shown}\n{pattern}"),
        };
        // They choose what is shown of files that are read anyway.
        let arguments = Arguments {
            shown: &["file_path", "path", "pattern"],
            minor: &[
                "-A",
                "-B",
                "-C",
                "-i",
                "-n",
                "-o",
                "context",
                "glob",
                "head_limit",
                "limit",
                "multiline",
                "offset",
                "output_mode",
                "pages",
                "type",
            ],
        };
        let unknown = Facts::default().rest(self.input, arguments);
        let risk = self.policy.read_risk(path);
        self.permission(
            "このファイルを読んでよいですか",
            unknown.clone().unwrap_or_default() + &body,
            evidence,
            risk.or_else(|| unfamiliar(&unknown)),
        )
    }

    fn fetch(&self, url: &str, prompt: &str) -> Permission<'a> {
        let mut facts = Facts::default();
        facts.add("URL", url);
        let arguments = Arguments {
            shown: &["url", "prompt"],
            minor: &["offset"],
        };
        let unknown = facts.rest(self.input, arguments);
        let risk = self.policy.owner_rule(url);
        self.permission(
            "このURLを読み込んでよいですか",
            format!("{url}\n{}{prompt}", unknown.as_deref().unwrap_or_default()),
            facts.before(prompt),
            risk.or_else(|| unfamiliar(&unknown)),
        )
    }

    fn search(&self, query: &str) -> Permission<'a> {
        let mut facts = Facts::default();
        let arguments = Arguments {
            shown: &["query"],
            minor: &["allowed_domains", "blocked_domains", "mode"],
        };
        let unknown = facts.rest(self.input, arguments);
        let risk = self.policy.owner_rule(query);
        self.permission(
            "この検索をしてよいですか",
            unknown.clone().unwrap_or_default() + query,
            facts.before(query),
            risk.or_else(|| unfamiliar(&unknown)),
        )
    }

    fn plan(&self, plan: Option<&str>) -> Permission<'a> {
        let plan = plan.filter(|plan| !plan.trim().is_empty());
        let body = plan.unwrap_or("計画の内容を受け取れませんでした。端末で確認してください。");
        let mut facts = Facts::default();
        // An approval repeats all of them to Claude.
        let arguments = Arguments {
            shown: &["plan", "planFilePath"],
            // Claude accepts this one and ignores it.
            minor: &["allowedPrompts"],
        };
        let unknown = facts.rest(self.input, arguments);
        let evidence = facts.before(body);
        let body = unknown.clone().unwrap_or_default() + body;
        let shown = trimmed(&body);
        // A long plan may still be approved anywhere, because every later call
        // asks again. Whoever does so should know that there is more of it.
        let question = if shown.len() > MAX_BODY || text::hides_its_end(&shown) {
            "この計画で進めてよいですか。計画の全文はアプリにあります"
        } else {
            "この計画で進めてよいですか"
        };
        Permission {
            kind: Kind::Plan,
            title: "計画".to_owned(),
            allow: "計画どおり進める",
            deny: "計画を練り直す",
            can_allow: plan.is_some() && !self.payload.mended,
            ..self.permission(question, body, evidence, unfamiliar(&unknown))
        }
    }

    fn server_tool(&self) -> Permission<'a> {
        let name = self.payload.tool.trim_start_matches("mcp__");
        let (prefix, tool) = name.split_once("__").unwrap_or(("", name));
        let server = self.payload.server.as_deref().unwrap_or(prefix);
        let arguments = pretty(&self.payload.input);
        let mut facts = Facts::default();
        facts.add("サーバー", server);
        facts.add("ツール", tool);
        Permission {
            title: format!("{server} / {tool}"),
            ..self.permission(
                "このツールを使ってよいですか",
                arguments.clone(),
                facts.before(&arguments),
                self.policy.tool_risk(tool, &compact(&self.payload.input)),
            )
        }
    }

    /// A tool this program does not know, or arguments it does not understand.
    fn other(&self) -> Permission<'a> {
        let known = [
            "Bash",
            "Edit",
            "Monitor",
            "MultiEdit",
            "NotebookEdit",
            "PowerShell",
            "WebFetch",
            "WebSearch",
            "Write",
        ];
        let arguments = pretty(&self.payload.input);
        let risk = known
            .contains(&self.payload.tool.as_str())
            .then_some(Risk::Unreadable)
            .or_else(|| self.policy.owner_rule(&compact(&self.payload.input)));
        self.permission(
            "このツールを使ってよいですか",
            arguments.clone(),
            arguments,
            risk,
        )
    }
}

/// Every argument of one edit; `MultiEdit` has them once per edit.
const EDIT_ARGUMENTS: &[&str] = &["file_path", "old_string", "new_string", "replace_all"];

/// The risk of arguments this program does not know, by their line for the body.
fn unfamiliar(unknown: &Option<String>) -> Option<Risk> {
    unknown.as_ref().map(|_| Risk::Unfamiliar)
}

struct Edit<'a> {
    old: &'a str,
    new: &'a str,
    everywhere: bool,
}

impl<'a> Edit<'a> {
    fn new(input: &'a Map<String, Value>) -> Option<Self> {
        Some(Self {
            old: input.get("old_string")?.as_str()?,
            new: input.get("new_string")?.as_str()?,
            everywhere: match input.get("replace_all") {
                None | Some(Value::Null) => false,
                Some(value) => value.as_bool()?,
            },
        })
    }

    /// The text after this edit, or `None` where Claude would refuse it too.
    fn apply(&self, text: &str) -> Option<String> {
        if self.old.is_empty() {
            return text.is_empty().then(|| self.new.to_owned());
        }
        let count = text.matches(self.old).take(2).count();
        if count == 0 || (count > 1 && !self.everywhere) {
            return None;
        }
        let count = if self.everywhere {
            text.matches(self.old).count()
        } else {
            1
        };
        let added = self.new.len().saturating_mul(count);
        (text.len().saturating_add(added) <= 2 * MAX_FILE).then(|| text.replace(self.old, self.new))
    }
}

/// What a shown change was made from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Basis {
    /// The file as it is now.
    File,
    /// Only the call, because the file is not known or does not fit it.
    Alone,
    /// Only the call, because carrying it out would take too long.
    TooMuch,
}

/// A change of one file, for the evidence and shorter for the body.
struct Change {
    wide: String,
    narrow: String,
    is_diff: bool,
    basis: Basis,
    /// Whether everything is shown.
    complete: bool,
}

impl Change {
    fn between(old: &str, new: &str) -> Self {
        let mut change = Self {
            wide: diff::hunks(old, new, 3, Scope::File),
            narrow: diff::hunks(old, new, 0, Scope::File),
            is_diff: true,
            basis: Basis::File,
            complete: true,
        };
        if change.wide.is_empty() {
            change.wide.push_str("内容は変わりません\n");
            change.narrow.push_str("内容は変わりません\n");
        }
        change
    }

    fn written(content: &str, current: Option<&str>) -> Self {
        match current {
            Some(current) => Self::between(current, content),
            None => Self {
                wide: content.to_owned(),
                narrow: content.to_owned(),
                is_diff: false,
                basis: Basis::Alone,
                complete: true,
            },
        }
    }

    fn edited(edits: &[Edit<'_>], current: Option<&str>) -> Self {
        let shown = &edits[..edits.len().min(MAX_EDITS)];
        let complete = shown.len() == edits.len();
        let mut basis = Basis::Alone;
        if let Some(current) = current.filter(|_| complete) {
            let mut left = MAX_EDITED;
            let after = edits.iter().try_fold(Cow::Borrowed(current), |text, edit| {
                let Some(rest) = left.checked_sub(text.len()) else {
                    basis = Basis::TooMuch;
                    return None;
                };
                left = rest;
                edit.apply(&text).map(Cow::Owned)
            });
            if let Some(after) = after {
                return Self::between(current, &after);
            }
        }
        let fragments = |context| -> String {
            shown
                .iter()
                .map(|edit| {
                    let hunks = diff::hunks(edit.old, edit.new, context, Scope::Fragment);
                    if edit.everywhere {
                        format!("一致する箇所をすべて置き換えます\n{hunks}")
                    } else {
                        hunks
                    }
                })
                .collect()
        };
        Self {
            wide: fragments(3),
            narrow: fragments(0),
            is_diff: true,
            basis,
            complete,
        }
    }
}
