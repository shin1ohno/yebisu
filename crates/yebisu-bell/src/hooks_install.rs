//! Puts the entries of `yebisu-bell hook claude` into Claude Code's user
//! settings, takes them out again, and says what is there.
//!
//! The file belongs to the owner and Claude Code writes it too. Everything
//! else in it therefore keeps its bytes, the first version is kept as a
//! backup, and a file that is not understood is left alone.

mod file;
mod status;
mod text;

use crate::{Error, Result, source::claude::HOOK_TIMEOUT_S};
use file::SettingsFile;
use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};
use text::{Kind, Layout, New, Node};

pub use status::{Outcome, State, Status};

/// Every event that is reported, and whether it names a tool.
///
/// `Interrupt` (Esc at a dialog) is left out on purpose. Claude Code knows it
/// since 2.1.335, and a version that finds an event it does not know in this
/// file stops at a warning whenever it starts (measured with a made-up event
/// and 2.1.358). Nothing is lost: Esc also ends the waiting hook, and the
/// transcript records the refusal.
const EVENTS: [(&str, bool); 7] = [
    ("PermissionRequest", true),
    ("PostToolUse", true),
    ("PostToolUseFailure", true),
    ("UserPromptSubmit", false),
    ("Stop", false),
    ("SubagentStop", false),
    ("SessionEnd", false),
];
/// The end of every command written here, a comment to the shell. Entries are
/// recognised by it, wherever the program was installed at the time.
const MARK: &str = "# yebisu-bell";
/// Claude Code may save its settings at the same moment.
const ATTEMPTS: usize = 3;

/// The settings of one user, and the program that they should start.
#[derive(Clone, Debug)]
pub struct Hooks {
    file: SettingsFile,
    program: PathBuf,
    command: String,
}

/// `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn claude_directory() -> Result<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    set("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".claude")))
        .filter(|path| path.is_absolute())
        .ok_or(Error::NotFound("Claude Code settings directory"))
}

fn quoted(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or(Error::Unsupported("hooks need absolute UTF-8 paths"))?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

impl Hooks {
    /// `directory` holds `settings.json`; `program` is the installed
    /// `yebisu-bell`; `state` is its state directory. The state directory is
    /// written into the command, because an agent's environment is not the
    /// daemon's.
    pub fn new(directory: &Path, program: &Path, state: &Path) -> Result<Self> {
        let (at, state) = (quoted(program)?, quoted(state)?);
        Ok(Self {
            file: SettingsFile::new(directory),
            program: program.to_owned(),
            // `exec`: the agent must be the parent, and its signals must arrive.
            command: format!(
                "test -x {at} || exit 0; exec {at} hook claude --state {state} 2>/dev/null {MARK}"
            ),
        })
    }

    fn handler(&self, event: &str) -> Vec<(&'static str, Value)> {
        let limit = if event == "PermissionRequest" {
            ("timeout", json!(HOOK_TIMEOUT_S))
        } else {
            ("async", json!(true))
        };
        vec![
            ("type", json!("command")),
            ("command", json!(self.command)),
            limit,
        ]
    }

    fn group(&self, event: &str, tool: bool) -> New {
        let handler = self
            .handler(event)
            .into_iter()
            .map(|(key, value)| (key, New::Value(value)))
            .collect();
        let mut group = vec![("hooks", New::Array(vec![New::Object(handler)]))];
        if tool {
            group.insert(0, ("matcher", New::Value(json!("*"))));
        }
        New::Object(group)
    }

    fn wrong(&self, reason: &'static str) -> Error {
        self.file.wrong(reason)
    }

    /// Checks everything the edits below rely on.
    fn parse(&self, text: &str) -> Result<Node> {
        let root = text::parse(text).ok_or_else(|| self.wrong("it is not valid JSON"))?;
        let Kind::Object(members) = &root.kind else {
            return Err(self.wrong("it is not a JSON object"));
        };
        let mut hooks = members.iter().filter(|member| member.key == "hooks");
        let events = match (hooks.next(), hooks.next()) {
            (None, _) => return Ok(root),
            (Some(hooks), None) => &hooks.value.kind,
            (Some(_), Some(_)) => return Err(self.wrong("it has \"hooks\" twice")),
        };
        let Kind::Object(events) = events else {
            return Err(self.wrong("\"hooks\" is not an object"));
        };
        for (index, event) in events.iter().enumerate() {
            if events[..index].iter().any(|other| other.key == event.key) {
                return Err(self.wrong("it has an event twice"));
            }
            if !matches!(event.value.kind, Kind::Array(_)) {
                return Err(self.wrong("the hooks of an event are not a list"));
            }
        }
        Ok(root)
    }

    pub fn status(&self) -> Result<Status> {
        let text = self.file.read()?.unwrap_or_else(|| "{}".to_owned());
        self.parse(&text)?;
        self.status_of(&text)
    }

    fn status_of(&self, text: &str) -> Result<Status> {
        let value: Value =
            serde_json::from_str(text).map_err(|_| self.wrong("it is not valid JSON"))?;
        let mut strays = 0;
        let mut events: Vec<_> = EVENTS.map(|(event, _)| (event, State::Missing)).into();
        for (event, groups) in value["hooks"].as_object().into_iter().flatten() {
            let ours: Vec<(&Value, &Value)> = groups
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|group| {
                    let handlers = group["hooks"].as_array().into_iter().flatten();
                    handlers.map(move |handler| (group, handler))
                })
                .filter(|(_, handler)| handler["command"].as_str().is_some_and(is_ours))
                .collect();
            let known = EVENTS.iter().position(|(name, _)| name == event);
            let Some(index) = known else {
                strays += ours.len();
                continue;
            };
            let (_, tool) = EVENTS[index];
            let wanted: Value = self
                .handler(event)
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect();
            events[index].1 = match ours.as_slice() {
                [] => State::Missing,
                [(group, handler)] => {
                    let matcher = group.get("matcher").and_then(Value::as_str);
                    let everything = !tool || matches!(matcher, None | Some("" | "*"));
                    if everything && **handler == wanted {
                        State::Installed
                    } else {
                        State::Outdated
                    }
                }
                _ => State::Outdated,
            };
        }
        Ok(Status {
            settings: self.file.path(),
            events,
            strays,
            program: self.program.clone(),
            program_found: std::fs::metadata(&self.program)
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0),
            hooks_disabled: value["disableAllHooks"] == json!(true),
        })
    }

    /// Adds what is missing and replaces what is outdated.
    pub fn install(&self) -> Result<Outcome> {
        self.edit(|text| {
            if self.status_of(text)?.complete() {
                return Ok(text.to_owned());
            }
            let mut text = self.without_ours(text)?;
            let layout = Layout::of(&text);
            for (event, tool) in EVENTS {
                let root = self.parse(&text)?;
                let group = self.group(event, tool);
                let hooks = root.get("hooks").map(|member| &member.value);
                let groups = hooks.and_then(|hooks| hooks.get(event));
                text = match (hooks, groups) {
                    (_, Some(groups)) => layout.insert(&text, &groups.value, None, &group),
                    (Some(hooks), None) => {
                        layout.insert(&text, hooks, Some(event), &New::Array(vec![group]))
                    }
                    (None, None) => {
                        let hooks = New::Object(vec![(event, New::Array(vec![group]))]);
                        layout.insert(&text, &root, Some("hooks"), &hooks)
                    }
                };
            }
            Ok(text)
        })
    }

    /// Removes every entry of this program, and nothing else.
    pub fn uninstall(&self) -> Result<Outcome> {
        self.edit(|text| self.without_ours(text))
    }

    fn without_ours(&self, text: &str) -> Result<String> {
        let mut text = text.to_owned();
        loop {
            let root = self.parse(&text)?;
            match first_ours(&root) {
                Some((parent, index)) => text = text::remove(&text, parent, index),
                None => return Ok(text),
            }
        }
    }

    fn edit(&self, change: impl Fn(&str) -> Result<String>) -> Result<Outcome> {
        for _ in 0..ATTEMPTS {
            let old = self.file.read()?;
            let before = old.as_deref().unwrap_or("{}\n");
            self.parse(before)?;
            let after = change(before)?;
            if after == before {
                return Ok(Outcome::Unchanged);
            }
            self.check(before, &after)?;
            let backup = match &old {
                Some(old) => self.file.back_up(old)?,
                None => None,
            };
            if self.file.replace(old.as_deref(), &after)? {
                return Ok(Outcome::Changed { backup });
            }
        }
        Err(self.wrong("another program keeps changing it"))
    }

    /// The last guard before the file is replaced: apart from this program's
    /// entries, a JSON reader must see exactly what it saw before.
    fn check(&self, before: &str, after: &str) -> Result<()> {
        let rest = |text: &str| -> Option<Value> {
            let mut rest: Value = serde_json::from_str(&self.without_ours(text).ok()?).ok()?;
            // A section left empty means the same as none.
            if let Some(events) = rest["hooks"].as_object_mut() {
                events.retain(|_, groups| *groups != json!([]));
            }
            let sections = rest.as_object_mut()?;
            sections.retain(|name, section| name != "hooks" || !is_empty(section));
            Some(rest)
        };
        match (rest(before), rest(after)) {
            (Some(before), Some(after)) if before == after => Ok(()),
            _ => Err(self.wrong("the edit would have changed something else")),
        }
    }
}

fn is_empty(section: &Value) -> bool {
    section.is_null() || section.as_object().is_some_and(serde_json::Map::is_empty)
}

fn is_ours(command: &str) -> bool {
    command.trim_end().ends_with(MARK)
}

/// The largest part of the file that exists only for one of our entries: the
/// entry itself, or its group, event or the whole section when nothing else is
/// in there.
fn first_ours(root: &Node) -> Option<(&Node, usize)> {
    let Kind::Object(sections) = &root.kind else {
        return None;
    };
    let section = sections.iter().position(|member| member.key == "hooks")?;
    let hooks = &sections[section].value;
    let Kind::Object(events) = &hooks.kind else {
        return None;
    };
    for (event, groups) in events.iter().enumerate() {
        let groups = &groups.value;
        for (group, handlers) in groups.items().iter().enumerate() {
            let Some(handlers) = handlers.get("hooks").map(|member| &member.value) else {
                continue;
            };
            let ours = |handler: &Node| {
                handler
                    .get("command")
                    .and_then(|command| command.value.text())
                    .is_some_and(is_ours)
            };
            let Some(handler) = handlers.items().iter().position(ours) else {
                continue;
            };
            return Some(if handlers.items().len() > 1 {
                (handlers, handler)
            } else if groups.items().len() > 1 {
                (groups, group)
            } else if events.len() > 1 {
                (hooks, event)
            } else {
                (root, section)
            });
        }
    }
    None
}
