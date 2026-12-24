//! The tools that wait for permission, in words for a person.

use super::{AGENT, PLAN_TOOL, Payload};
use crate::{
    agent::{
        Facts, Permission, compact,
        diff::{self, Scope},
        pretty, shown_path,
    },
    card::Kind,
    policy::{Policy, Risk},
};
use serde_json::{Map, Value};
use std::borrow::Cow;

/// A file larger than this is not compared, and a change that would make one
/// larger is not carried out for show.
const MAX_FILE: usize = 4 * 1024 * 1024;
/// Edits of one `MultiEdit` call that are shown.
const MAX_EDITS: usize = 256;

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

    fn is_set(&self, name: &str) -> bool {
        self.input.get(name).and_then(Value::as_bool) == Some(true)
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
            risk,
            can_allow: true,
            reply: self.policy.reply(),
        }
    }

    fn command(&self, command: &str) -> Permission<'a> {
        let unguarded = self.is_set("dangerouslyDisableSandbox");
        let mut facts = Facts::default();
        facts.add("フォルダ", &self.payload.folder);
        facts.add("エージェントの説明", self.text("description"));
        if self.is_set("run_in_background") {
            facts.note("バックグラウンドで実行します");
        }
        if unguarded {
            facts.note("サンドボックスの外で実行します");
        }
        facts.rest(
            self.input,
            &[
                "command",
                "description",
                "dangerouslyDisableSandbox",
                "run_in_background",
            ],
        );
        let risk = unguarded
            .then_some(Risk::Unguarded)
            .or_else(|| self.policy.command_risk(command));
        self.permission(
            "このコマンドを実行してよいですか",
            command.to_owned(),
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
        if current.is_some() && !change.matches {
            facts.note("今のファイルとは一致しません。行番号は分かりません");
        }
        let mut risk = self.policy.write_risk(path, &self.payload.folder);
        if !change.complete {
            facts.note("変更が多いため、一部だけを表示しています");
            risk = risk.or(Some(Risk::Unreadable));
        }
        let known: &[&str] = if writes {
            &["file_path", "content"]
        } else {
            &[
                "file_path",
                "old_string",
                "new_string",
                "replace_all",
                "edits",
            ]
        };
        facts.rest(self.input, known);
        let evidence = if change.is_diff {
            format!("--- {shown}\n+++ {shown}\n{}", change.wide)
        } else {
            facts.add("ファイル", &shown);
            change.wide
        };
        self.permission(
            if writes {
                "このファイルに書き込んでよいですか"
            } else {
                "このファイルを変更してよいですか"
            },
            format!("{shown}\n{}", change.narrow),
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
            .map(|edit| edit.as_object().and_then(Edit::new))
            .collect();
        edits.filter(|edits| !edits.is_empty())
    }

    fn notebook(&self, path: &str) -> Permission<'a> {
        let shown = shown_path(path, &self.payload.folder);
        let source = self.text("new_source");
        let action = match self.text("edit_mode") {
            "insert" => "セルを追加します",
            "delete" => "セルを削除します",
            _ => "セルを置き換えます",
        };
        let mut facts = Facts::default();
        facts.add("ファイル", &shown);
        facts.note(action);
        facts.rest(self.input, &["notebook_path", "new_source", "edit_mode"]);
        self.permission(
            "このファイルを変更してよいですか",
            format!("{shown}\n{action}\n{source}"),
            facts.before(source),
            self.policy.write_risk(path, &self.payload.folder),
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
        self.permission(
            "このファイルを読んでよいですか",
            body,
            evidence,
            self.policy.read_risk(path),
        )
    }

    fn fetch(&self, url: &str, prompt: &str) -> Permission<'a> {
        let mut facts = Facts::default();
        facts.add("URL", url);
        facts.rest(self.input, &["url", "prompt"]);
        self.permission(
            "このURLを読み込んでよいですか",
            format!("{url}\n{prompt}"),
            facts.before(prompt),
            self.policy.owner_rule(url),
        )
    }

    fn search(&self, query: &str) -> Permission<'a> {
        let mut facts = Facts::default();
        facts.rest(self.input, &["query"]);
        self.permission(
            "この検索をしてよいですか",
            query.to_owned(),
            facts.before(query),
            self.policy.owner_rule(query),
        )
    }

    fn plan(&self, plan: Option<&str>) -> Permission<'a> {
        let plan = plan.filter(|plan| !plan.trim().is_empty());
        let body = plan.unwrap_or("計画の内容を受け取れませんでした。端末で確認してください。");
        Permission {
            kind: Kind::Plan,
            title: "計画".to_owned(),
            allow: "計画どおり進める",
            deny: "計画を練り直す",
            can_allow: plan.is_some(),
            ..self.permission(
                "この計画で進めてよいですか",
                body.to_owned(),
                body.to_owned(),
                None,
            )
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

/// A change of one file, for the evidence and shorter for the body.
struct Change {
    wide: String,
    narrow: String,
    is_diff: bool,
    /// Whether it was made from the file as it is now.
    matches: bool,
    /// Whether everything is shown.
    complete: bool,
}

impl Change {
    fn between(old: &str, new: &str) -> Self {
        let mut change = Self {
            wide: diff::hunks(old, new, 3, Scope::File),
            narrow: diff::hunks(old, new, 0, Scope::File),
            is_diff: true,
            matches: true,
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
                matches: false,
                complete: true,
            },
        }
    }

    fn edited(edits: &[Edit<'_>], current: Option<&str>) -> Self {
        let shown = &edits[..edits.len().min(MAX_EDITS)];
        let complete = shown.len() == edits.len();
        if let Some(current) = current.filter(|_| complete) {
            let after = edits.iter().try_fold(Cow::Borrowed(current), |text, edit| {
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
            matches: false,
            complete,
        }
    }
}
