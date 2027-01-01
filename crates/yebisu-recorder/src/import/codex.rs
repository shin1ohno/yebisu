//! One line of a Codex rollout.
//!
//! No rollout was at hand: shapes are from the source of openai/codex (`main`,
//! December 2026) and from the rules of the owner's session search, whose
//! conformance vectors are tests. Messages are read from `response_item` only;
//! `event_msg` repeats them.

use super::{
    Voice,
    carry::{Carry, MAX_TITLE, once, shown_name},
    facts::{Call, Does, FactKind, Outcome, TurnEnd, Watch, exit_code},
    find::Found,
    json::{Raw, Text, each_item, field, inside, number, small, unescaped},
    out::{Known, Out},
    proof::digest,
    tool,
};
use serde::Deserialize;
use std::collections::VecDeque;

/// Outputs whose second copy may still come.
const MAX_OUTPUTS: usize = 16;

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<&'a Raw>,
    #[serde(borrow)]
    timestamp: Option<&'a Raw>,
    #[serde(borrow)]
    payload: Option<&'a Raw>,
    #[serde(borrow)]
    ordinal: Option<&'a Raw>,
}

/// Command outputs that were read once. A thread with paginated history keeps
/// each twice: as the model saw it, and as an event with the exit code.
#[derive(Debug, Default)]
pub(super) struct Outputs(VecDeque<(String, Known)>);

impl Outputs {
    fn take(&mut self, id: &str) -> Option<Known> {
        let at = self.0.iter().position(|(known, _)| known == id)?;
        self.0.remove(at).map(|(_, known)| known)
    }

    fn keep(&mut self, id: String, known: Known) {
        if self.0.len() >= MAX_OUTPUTS {
            self.0.pop_front();
        }
        self.0.push_back((id, known));
    }
}

struct Reading<'c, 'o, 'a> {
    carry: &'c mut Carry,
    out: &'o mut Out<'a>,
    outputs: &'c mut Outputs,
}

/// Reads one line. False when it is damaged, or not all of it could be told.
pub(super) fn read(
    line: &str,
    offset: u64,
    found: &Found,
    carry: &mut Carry,
    outputs: &mut Outputs,
    out: &mut Out<'_>,
) -> bool {
    let Ok(row) = serde_json::from_str::<Row<'_>>(line) else {
        return false;
    };
    let kind = small(row.kind).unwrap_or_default();
    let own = carry
        .inherit
        .accept(&found.thread, &kind, row.payload, row.ordinal);
    // Without its own header a file says nothing about whose thread it is.
    if !own || !carry.inherit.header_seen {
        return true;
    }
    out.place.at = out.moment(carry, small(row.timestamp));
    out.place.seq = offset;
    let Some(payload) = row.payload else {
        return true;
    };
    let directory = match &*kind {
        "session_meta" | "turn_context" => small(field(payload, "cwd")),
        _ => None,
    };
    if !out.is_wanted(found, carry, directory) {
        return true;
    }
    let mut reading = Reading {
        carry,
        out,
        outputs,
    };
    match &*kind {
        "session_meta" => reading.header(payload),
        "response_item" => reading.item(payload),
        "event_msg" => reading.event(payload),
        _ => {}
    }
    !reading.out.left_out
}

impl Reading<'_, '_, '_> {
    fn header(&mut self, payload: &Raw) {
        let mask = self.out.mask;
        let git = field(payload, "git");
        let source = field(payload, "source");
        once(
            &mut self.carry.version,
            small(field(payload, "cli_version")),
            mask,
        );
        once(
            &mut self.carry.branch,
            git.and_then(|git| small(field(git, "branch"))),
            mask,
        );
        self.carry.entry = format!("codex-{}", entry(source));
        let spawned = source
            .and_then(|source| field(source, "subagent").or_else(|| field(source, "subAgent")))
            .and_then(|agent| field(agent, "thread_spawn"));
        let parent = small(field(payload, "parent_thread_id"))
            .or_else(|| small(spawned.and_then(|spawned| field(spawned, "parent_thread_id"))));
        self.carry.parent = parent.map(|id| shown_name(&id, mask));
        let role =
            small(field(payload, "agent_nickname")).or_else(|| small(field(payload, "agent_role")));
        if let Some(role) = role {
            self.carry.title.task = self.out.clip(Text::plain(&role), MAX_TITLE);
        }
    }

    fn item(&mut self, payload: &Raw) {
        match small(field(payload, "type")).as_deref() {
            Some("message") => self.message(payload),
            Some("agent_message") => self.agent_message(payload),
            Some(kind @ ("function_call" | "custom_tool_call")) => {
                let input = if kind == "function_call" {
                    "arguments"
                } else {
                    "input"
                };
                let name = small(field(payload, "name")).unwrap_or_default();
                self.call(payload, &name, field(payload, input));
            }
            Some("local_shell_call") => {
                self.call(payload, "local_shell", field(payload, "action"));
            }
            Some("web_search_call") => {
                if let Some(action) = field(payload, "action") {
                    tool::input(action, self.out, &mut Watch::Nothing);
                }
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                let id = small(field(payload, "call_id")).unwrap_or_default();
                if let Some(output) = field(payload, "output") {
                    self.output(&id, output);
                }
            }
            _ => {}
        }
    }

    fn message(&mut self, payload: &Raw) {
        let role = small(field(payload, "role"));
        let analysis = small(field(payload, "channel")).is_some_and(|name| name == "analysis");
        let voice = match role.as_deref() {
            Some("user") if !analysis => Voice::Human,
            Some("assistant") if !analysis => Voice::Assistant,
            _ => return,
        };
        let Some(content) = field(payload, "content") else {
            return;
        };
        let text = text_of(content);
        // Written by the program in the person's name.
        const NOT_TYPED: [&str; 4] = [
            "# AGENTS.md instructions",
            "<environment_context>",
            "<user_instructions>",
            "<turn_aborted>",
        ];
        let start = text.trim_start();
        if NOT_TYPED.iter().any(|mark| start.starts_with(mark)) || start.is_empty() {
            return;
        }
        if voice == Voice::Human {
            self.prompt(&text);
            return;
        }
        let mut watch = Watch::Speech(Vec::new());
        self.out
            .say(Voice::Assistant, "", Text::plain(&text), &mut watch);
        self.carry.turns.goes_on();
        let said = self.out.whole(Text::plain(&text));
        self.out.fact(FactKind::Said { text: said });
        self.out.tell(watch, &mut self.carry.turns, true);
        self.carry.turns.spoke(self.out.place);
    }

    /// What one agent wrote to another.
    fn agent_message(&mut self, payload: &Raw) {
        if let Some(content) = field(payload, "content") {
            let text = text_of(content);
            if !text.trim().is_empty() {
                self.prompt(&text);
            }
        }
    }

    fn prompt(&mut self, text: &str) {
        self.out
            .say(Voice::Human, "", Text::plain(text), &mut Watch::Nothing);
        if self.carry.title.first.is_empty() {
            self.carry.title.first = self.out.clip(Text::plain(text), MAX_TITLE);
        }
        if let Some((at, seq, end)) = self.carry.turns.prompted() {
            self.out.fact_at(at, seq, end);
        }
        let text = self.out.clip_fact(Text::plain(text));
        self.out.fact(FactKind::Prompt { text });
    }

    fn call(&mut self, payload: &Raw, name: &str, input: Option<&Raw>) {
        self.carry.turns.works();
        let Some(input) = input else { return };
        let is_shell = matches!(
            name,
            "shell" | "shell_command" | "exec_command" | "local_shell" | "container.exec"
        );
        let mut watch = if is_shell {
            Watch::command()
        } else {
            Watch::Nothing
        };
        // Arguments are JSON inside a string; a custom tool's input is text.
        let decoded = inside(input).map(unescaped);
        let object = match &decoded {
            Some(text) if text.trim_start().starts_with('{') => {
                serde_json::from_str::<&Raw>(text).ok()
            }
            Some(_) => None,
            None => Some(input),
        };
        let mut text = String::new();
        if let Some(object) = object {
            let command = field(object, "command").or_else(|| field(object, "cmd"));
            if let Some(words) = command.filter(|_| is_shell).and_then(words) {
                self.out
                    .say(Voice::ToolInput, "", Text::plain(&words), &mut watch);
                text = self.out.script(Text::plain(&words));
                tool::input_beside_command(object, self.out);
            } else {
                tool::input(object, self.out, &mut watch);
            }
        } else if let Some(decoded) = &decoded {
            self.out
                .say(Voice::ToolInput, "", Text::plain(decoded), &mut watch);
            if is_shell {
                text = self.out.script(Text::plain(decoded));
            }
        }
        let mut does = watch.does();
        does.opens_pull = does.opens_pull || name.ends_with("create_pull_request");
        let id = small(field(payload, "call_id")).unwrap_or_default();
        // Input to a process that still runs: its command's result is there.
        let process = object
            .filter(|_| name == "write_stdin")
            .and_then(|object| number(field(object, "session_id")))
            .and_then(|process| self.carry.turns.process(process));
        if let Some(call) = process {
            let id = digest(id.as_bytes());
            self.carry.turns.call(Call { id, ..call });
            return;
        }
        let questions = object.and_then(|object| tool::questions(name, object, self.out));
        let asks = questions.is_some();
        if let Some(questions) = questions {
            self.out.fact(FactKind::Asked { questions });
        }
        if is_shell || asks || does != Does::default() {
            self.carry.turns.call(Call {
                id: digest(id.as_bytes()),
                text,
                began: self.out.place.at,
                does,
                asks,
                process: None,
            });
        }
    }

    fn output(&mut self, id: &str, output: &Raw) {
        self.carry.turns.goes_on();
        let call = self.carry.turns.result(id);
        let mut watch = Watch::output(call.as_ref());
        let before = self.outputs.take(id);
        let is_second = before.is_some();
        self.out.known = Some(before.map_or_else(Known::default, Known::again));
        // Older versions put JSON with the exit code into the string.
        let wrapped = inside(output)
            .filter(|text| text.starts_with('{') && text.contains("\\\"exit_code\\\""))
            .map(unescaped);
        let wrapped = wrapped
            .as_deref()
            .and_then(|text| serde_json::from_str::<&Raw>(text).ok());
        let shown = wrapped.and_then(|wrapped| field(wrapped, "output"));
        let shown = shown.unwrap_or(output);
        let head = tool::output(shown, self.out, &mut watch);
        let known = self.out.known.take().unwrap_or_default();
        if !is_second {
            self.outputs.keep(id.to_owned(), known);
        }
        let Some(mut call) = call else { return };
        if call.asks {
            let text = self.out.clip_fact(Text::plain(&head));
            self.out.fact(FactKind::Answered { text });
        }
        if let Some(process) = running(&head) {
            call.process = Some(process);
            self.carry.turns.call(call);
            return;
        }
        let code = exit_code(&head).or_else(|| {
            let metadata = wrapped.and_then(|wrapped| field(wrapped, "metadata"))?;
            i32::try_from(number(field(metadata, "exit_code"))?).ok()
        });
        let outcome = match code {
            Some(0) => Outcome::Succeeded,
            Some(code) => Outcome::Failed(Some(code)),
            None if head.starts_with("aborted by user") => Outcome::Interrupted,
            None => Outcome::Unknown,
        };
        let output = tool::tail(shown, self.out);
        self.ended(call, outcome, output, watch);
    }

    fn ended(&mut self, call: Call, outcome: Outcome, output: Vec<String>, watch: Watch) {
        // A tool without exit codes says what it did only in its text.
        let succeeded = matches!(outcome, Outcome::Succeeded)
            || (call.text.is_empty() && outcome == Outcome::Unknown);
        if !call.text.is_empty() {
            self.out.fact(FactKind::Command {
                text: call.text,
                began: call.began,
                outcome,
                output,
            });
        }
        self.out.tell(watch, &mut self.carry.turns, succeeded);
    }

    fn event(&mut self, payload: &Raw) {
        match small(field(payload, "type")).as_deref() {
            Some("task_started" | "turn_started") => self.carry.turns.works(),
            Some("task_complete" | "turn_complete") => {
                self.end(TurnEnd::Finished, field(payload, "error"));
            }
            Some("turn_aborted") => {
                let reason = small(field(payload, "reason"));
                let how = if reason.as_deref() == Some("budget_limited") {
                    TurnEnd::Limit
                } else {
                    TurnEnd::Interrupted
                };
                self.end(how, field(payload, "error"));
            }
            Some("item_completed") => {
                if let Some(item) = field(payload, "item")
                    && small(field(item, "type")).is_some_and(|kind| kind == "CommandExecution")
                {
                    self.executed(item);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, how: TurnEnd, error: Option<&Raw>) {
        let message = error
            .and_then(|error| field(error, "message"))
            .and_then(inside);
        let shown = message.map_or_else(String::new, |text| {
            let text = Text::escaped(text);
            self.out
                .say(Voice::Notice, "", text.clone(), &mut Watch::Nothing);
            self.out.clip_fact(text)
        });
        // A word, or an object whose only name is the word.
        let is_limit = error
            .and_then(|error| field(error, "codex_error_info"))
            .is_some_and(|info| {
                let info = info.get();
                info.contains("limit_exceeded") || info.contains("budget_exceeded")
            })
            || self.out.patterns.is_limit(&shown);
        let how = match how {
            TurnEnd::Finished if is_limit => TurnEnd::Limit,
            TurnEnd::Finished if message.is_some() => TurnEnd::Failed,
            how => how,
        };
        if let Some(end) = self.carry.turns.end(how, shown) {
            self.out.fact(end);
        }
    }

    /// The program's own record of a command, with its exit code.
    fn executed(&mut self, item: &Raw) {
        let id = small(field(item, "id")).unwrap_or_default();
        let before = self.outputs.take(&id);
        let call = self.carry.turns.result(&id);
        // Already told by the output the model saw, or typed by the person.
        let is_told = before.is_some() && call.is_none();
        let command = field(item, "command").and_then(words).unwrap_or_default();
        let call = call.unwrap_or_else(|| {
            let mut does = Watch::command();
            if !is_told {
                self.out
                    .say(Voice::ToolInput, "", Text::plain(&command), &mut does);
            }
            Call {
                text: self.out.script(Text::plain(&command)),
                began: self.out.place.at,
                does: does.does(),
                ..Call::default()
            }
        });
        let mut watch = Watch::output(Some(&call));
        let is_second = before.is_some();
        self.out.known = Some(before.map_or_else(Known::default, Known::again));
        if let Some(output) = field(item, "aggregated_output").and_then(inside) {
            self.out
                .say(Voice::ToolOutput, "", Text::escaped(output), &mut watch);
        }
        let known = self.out.known.take().unwrap_or_default();
        if !is_second {
            self.outputs.keep(id.into_owned(), known);
        }
        if is_told {
            return;
        }
        let code = number(field(item, "exit_code")).and_then(|code| i32::try_from(code).ok());
        let status = small(field(item, "status"));
        let outcome = match (code, status.as_deref()) {
            (Some(0), _) => Outcome::Succeeded,
            (None, Some("declined")) => Outcome::Refused,
            (Some(_), _) | (None, Some("failed")) => Outcome::Failed(code),
            _ => Outcome::Unknown,
        };
        let output = field(item, "aggregated_output");
        let output = output.map_or_else(Vec::new, |output| tool::tail(output, self.out));
        self.ended(call, outcome, output, watch);
    }
}

fn entry(source: Option<&Raw>) -> &'static str {
    let Some(source) = source else {
        return "unknown";
    };
    if field(source, "subagent").is_some() || field(source, "subAgent").is_some() {
        return "subagent";
    }
    match small(Some(source)).as_deref() {
        Some("cli") => "cli",
        Some("vscode") => "vscode",
        Some("appServer") => "appServer",
        Some("exec") => "exec",
        _ => "unknown",
    }
}

/// The text of a message: a string, or its text blocks on lines of their own.
fn text_of(content: &Raw) -> String {
    if let Some(text) = inside(content) {
        return unescaped(text);
    }
    let mut out = String::new();
    each_item(content, |block| {
        let kind = small(field(block, "type"));
        if matches!(kind.as_deref(), Some("input_text" | "output_text" | "text"))
            && let Some(text) = field(block, "text").and_then(inside)
        {
            if !out.is_empty() {
                out.push('\n');
            }
            Text::escaped(text).fill(&mut out, usize::MAX);
        }
    });
    out
}

/// A command as the person would type it. `["bash", "-lc", script]` is the
/// script.
fn words(command: &Raw) -> Option<String> {
    if let Some(text) = inside(command) {
        return Some(unescaped(text));
    }
    let mut all = String::new();
    let mut ends = Vec::with_capacity(2);
    let is_list = each_item(command, |word| {
        let Some(word) = inside(word) else { return };
        if !all.is_empty() {
            all.push(' ');
        }
        Text::escaped(word).fill(&mut all, usize::MAX);
        if ends.len() < 2 {
            ends.push(all.len());
        }
    });
    if !is_list || all.is_empty() {
        return None;
    }
    if let [first, second] = ends[..] {
        let shell = all[..first].rsplit('/').next().unwrap_or_default();
        let flag = all.get(first + 1..second);
        let is_script = matches!(shell, "sh" | "bash" | "zsh")
            && matches!(flag, Some("-c" | "-lc" | "-ic"))
            && all.len() > second;
        if is_script {
            // In place: a script may be as long as a line is allowed to be.
            all.drain(..=second);
        }
    }
    Some(all)
}

/// Codex's number of a process that did not end within its call.
fn running(head: &str) -> Option<i64> {
    head.lines()
        .take(8)
        .take_while(|line| *line != "Output:")
        .find_map(|line| line.strip_prefix("Process running with session ID "))?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
