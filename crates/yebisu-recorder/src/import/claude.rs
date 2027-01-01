//! One line of a Claude Code session record.
//!
//! Shapes were read from files of version 2.1.358 and from the rules of the
//! owner's session search. Unlike that service this keeps whole tool output and
//! what the person saw of slash commands; like it, thinking, `isMeta` and
//! `isCompactSummary` lines and system reminders are left out.

use super::{
    Voice,
    carry::{Carry, MAX_TITLE, once},
    facts::{Call, Does, FactKind, MAX_FACT, Outcome, PullAct, TurnEnd, Watch, exit_code},
    find::{Found, Kind},
    json::{Raw, Text, each_item, field, inside, is_true, number, small, unescaped},
    out::{Known, Out},
    proof::digest,
    text::clip,
    tool,
};
use serde::Deserialize;
use std::borrow::Cow;

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<&'a Raw>,
    #[serde(borrow)]
    subtype: Option<&'a Raw>,
    #[serde(borrow)]
    timestamp: Option<&'a Raw>,
    #[serde(borrow, rename = "isMeta")]
    is_meta: Option<&'a Raw>,
    #[serde(borrow, rename = "isCompactSummary")]
    is_summary: Option<&'a Raw>,
    #[serde(borrow, rename = "isSidechain")]
    is_side: Option<&'a Raw>,
    #[serde(borrow, rename = "isApiErrorMessage")]
    is_error: Option<&'a Raw>,
    #[serde(borrow)]
    error: Option<&'a Raw>,
    #[serde(borrow)]
    cwd: Option<&'a Raw>,
    #[serde(borrow, rename = "gitBranch")]
    branch: Option<&'a Raw>,
    #[serde(borrow)]
    version: Option<&'a Raw>,
    #[serde(borrow)]
    entrypoint: Option<&'a Raw>,
    #[serde(borrow)]
    message: Option<&'a Raw>,
    #[serde(borrow, rename = "toolUseResult")]
    result: Option<&'a Raw>,
    #[serde(borrow)]
    attachment: Option<&'a Raw>,
    #[serde(borrow)]
    content: Option<&'a Raw>,
    #[serde(borrow, rename = "customTitle")]
    custom_title: Option<&'a Raw>,
    #[serde(borrow, rename = "aiTitle")]
    ai_title: Option<&'a Raw>,
    #[serde(borrow)]
    summary: Option<&'a Raw>,
    #[serde(borrow, rename = "prUrl")]
    pull: Option<&'a Raw>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    id: Option<&'a Raw>,
    #[serde(borrow)]
    stop_reason: Option<&'a Raw>,
    #[serde(borrow)]
    content: Option<&'a Raw>,
}

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<&'a Raw>,
    #[serde(borrow)]
    text: Option<&'a Raw>,
    #[serde(borrow)]
    id: Option<&'a Raw>,
    #[serde(borrow)]
    name: Option<&'a Raw>,
    #[serde(borrow)]
    input: Option<&'a Raw>,
    #[serde(borrow)]
    tool_use_id: Option<&'a Raw>,
    #[serde(borrow)]
    content: Option<&'a Raw>,
    #[serde(borrow)]
    is_error: Option<&'a Raw>,
}

#[derive(Deserialize)]
struct Attached<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<&'a Raw>,
    #[serde(borrow)]
    prompt: Option<&'a Raw>,
    #[serde(borrow, rename = "commandMode")]
    mode: Option<&'a Raw>,
    #[serde(borrow, rename = "isMeta")]
    is_meta: Option<&'a Raw>,
}

/// The state one line works on.
struct Reading<'c, 'o, 'a> {
    found: &'c Found,
    carry: &'c mut Carry,
    out: &'o mut Out<'a>,
    /// Old versions wrote sub-agents into the file of their session. Their
    /// text counts; their turns are not the session's.
    aside: bool,
}

/// Reads one line. False when it is damaged, or not all of it could be told.
pub(super) fn read(
    line: &str,
    offset: u64,
    found: &Found,
    carry: &mut Carry,
    out: &mut Out<'_>,
) -> bool {
    let Ok(row) = serde_json::from_str::<Row<'_>>(line) else {
        return false;
    };
    out.place.at = out.moment(carry, small(row.timestamp));
    out.place.seq = offset;
    if !out.is_wanted(found, carry, small(row.cwd)) {
        return true;
    }
    once(&mut carry.branch, small(row.branch), out.mask);
    once(&mut carry.version, small(row.version), out.mask);
    once(&mut carry.entry, small(row.entrypoint), out.mask);
    let aside = found.kind == Kind::Main && is_true(row.is_side);
    let mut reading = Reading {
        found,
        carry,
        out,
        aside,
    };
    match small(row.kind).as_deref() {
        Some("user") => reading.user(&row),
        Some("assistant") => reading.assistant(&row),
        Some("attachment") => reading.attachment(&row),
        Some("system") => reading.system(&row),
        Some("custom-title") => reading.title(row.custom_title, |title| &mut title.custom),
        Some("ai-title") => reading.title(row.ai_title, |title| &mut title.made),
        Some("summary") => reading.title(row.summary, |title| &mut title.summary),
        Some("pr-link") => reading.pull(row.pull),
        _ => {}
    }
    !reading.out.left_out
}

impl Reading<'_, '_, '_> {
    /// A part of the line. One that is not what it should be is missing from
    /// what is told, and that is told.
    fn part<'r, T: Deserialize<'r>>(&mut self, raw: &'r Raw) -> Option<T> {
        let part = serde_json::from_str(raw.get()).ok();
        self.out.left_out |= part.is_none();
        part
    }

    fn title(
        &mut self,
        text: Option<&Raw>,
        slot: impl FnOnce(&mut super::carry::Title) -> &mut String,
    ) {
        if let Some(text) = text.and_then(inside) {
            *slot(&mut self.carry.title) = self.out.clip(Text::escaped(text), MAX_TITLE);
        }
    }

    /// The program's own note that this session has a pull request.
    fn pull(&mut self, url: Option<&Raw>) {
        if let Some(url) = small(url) {
            let act = PullAct::Named;
            let pull = self.out.clip_fact(Text::plain(&url));
            let watch = Watch::Speech(vec![FactKind::PullRequest { pull, act }]);
            self.out.tell(watch, &mut self.carry.turns, true);
        }
    }

    fn user(&mut self, row: &Row<'_>) {
        if is_true(row.is_meta) || is_true(row.is_summary) {
            return;
        }
        let Some(content) = row.message.and_then(|message| field(message, "content")) else {
            return;
        };
        if let Some(text) = inside(content) {
            self.asked(&unescaped(text), Voice::Human);
            return;
        }
        each_item(content, |item| {
            let Some(block) = self.part::<Block<'_>>(item) else {
                return;
            };
            match small(block.kind).as_deref() {
                Some("text") => {
                    if let Some(text) = block.text.and_then(inside) {
                        self.asked(&unescaped(text), Voice::Human);
                    }
                }
                Some("tool_result") => self.result(&block, row.result),
                _ => {}
            }
        });
    }

    /// What the person typed, behind the blocks the program puts before it.
    fn asked(&mut self, text: &str, voice: Voice) {
        let mut rest = text.trim_start();
        let mut command = String::new();
        while let Some((tag, body, after)) = leading(rest) {
            rest = after.trim_start();
            let shown = match tag {
                "command-name" | "command-args" => {
                    command.push_str(body.trim());
                    command.push(' ');
                    continue;
                }
                "bash-input" => {
                    self.say(Voice::Human, "! ", Text::plain(body));
                    continue;
                }
                "task-notification" => {
                    self.notice(body);
                    continue;
                }
                "local-command-stdout" | "local-command-stderr" | "bash-stdout" | "bash-stderr" => {
                    body
                }
                // Reminders to the model, and copies of the above.
                _ => continue,
            };
            self.say(Voice::ToolOutput, "", Text::plain(shown));
        }
        let command = command.trim();
        if !command.is_empty() {
            self.say(Voice::Human, "", Text::plain(command));
            if voice == Voice::Human && !self.aside {
                self.prompted(command);
            }
        }
        let rest = rest.trim_end();
        if rest.is_empty() {
            return;
        }
        if voice != Voice::Human || rest.starts_with("[Request interrupted by user") {
            self.say(Voice::Notice, "", Text::plain(rest));
            if voice == Voice::Human && !self.aside {
                self.end(TurnEnd::Interrupted, String::new());
            }
            return;
        }
        self.say(Voice::Human, "", Text::plain(rest));
        if self.aside {
            return;
        }
        if self.carry.title.first.is_empty() {
            self.carry.title.first = self.out.clip(Text::plain(rest), MAX_TITLE);
        }
        self.prompted(rest);
    }

    fn prompted(&mut self, text: &str) {
        if let Some((at, seq, end)) = self.carry.turns.prompted() {
            self.out.fact_at(at, seq, end);
        }
        let text = self.out.clip_fact(Text::plain(text));
        self.out.fact(FactKind::Prompt { text });
    }

    fn say(&mut self, voice: Voice, prefix: &str, text: Text<'_>) {
        self.out.say(voice, prefix, text, &mut Watch::Nothing);
    }

    fn end(&mut self, how: TurnEnd, text: String) {
        if let Some(end) = self.carry.turns.end(how, text) {
            self.out.fact(end);
        }
    }

    /// Something that ran in the background is over.
    fn notice(&mut self, body: &str) {
        self.say(Voice::Notice, "", Text::plain(body));
        let status = tag(body, "status").unwrap_or_default();
        let call = tag(body, "tool-use-id").and_then(|id| self.carry.turns.result(id));
        let Some(call) = call.filter(|call| !call.text.is_empty()) else {
            return;
        };
        let code = tag(body, "summary")
            .and_then(|summary| summary.rsplit_once("exit code "))
            .and_then(|(_, code)| {
                let end = code.find(|c: char| !c.is_ascii_digit());
                code[..end.unwrap_or(code.len())].parse().ok()
            });
        let outcome = match (status.trim(), code) {
            ("completed", None | Some(0)) => Outcome::Succeeded,
            ("killed" | "stopped", _) => Outcome::Interrupted,
            (_, Some(0)) => Outcome::Succeeded,
            ("failed", code) | (_, code @ Some(_)) => Outcome::Failed(code),
            _ => Outcome::Unknown,
        };
        self.command(call, outcome, Vec::new());
    }

    fn command(&mut self, call: Call, outcome: Outcome, output: Vec<String>) {
        self.out.fact(FactKind::Command {
            text: call.text,
            began: call.began,
            outcome,
            output,
        });
    }

    fn assistant(&mut self, row: &Row<'_>) {
        let Some(message) = row
            .message
            .and_then(|message| self.part::<Message<'_>>(message))
        else {
            return;
        };
        let Some(content) = message.content else {
            return;
        };
        if is_true(row.is_error) {
            self.failed(content, row.error);
            return;
        }
        if !self.aside {
            let id = small(message.id).unwrap_or_default();
            self.carry.turns.message(&id);
        }
        let stop = small(message.stop_reason);
        if let Some(text) = inside(content) {
            self.said(text, stop.as_deref());
            return;
        }
        each_item(content, |item| {
            let Some(block) = self.part::<Block<'_>>(item) else {
                return;
            };
            match small(block.kind).as_deref() {
                Some("text") => {
                    if let Some(text) = block.text.and_then(inside) {
                        self.said(text, stop.as_deref());
                    }
                }
                Some("tool_use" | "server_tool_use" | "mcp_tool_use") => self.call(&block),
                Some(kind) if kind.ends_with("_tool_result") => self.result(&block, None),
                _ => {}
            }
        });
    }

    fn said(&mut self, text: &str, stop: Option<&str>) {
        let mut watch = Watch::Speech(Vec::new());
        let text = Text::escaped(text);
        self.out.say(Voice::Assistant, "", text.clone(), &mut watch);
        if self.aside {
            return;
        }
        let said = self.out.whole(text);
        if said.is_empty() {
            return;
        }
        self.out.fact(FactKind::Said { text: said });
        self.out.tell(watch, &mut self.carry.turns, true);
        match stop {
            Some("tool_use" | "pause_turn") => {}
            Some("refusal" | "model_context_window_exceeded") => {
                self.end(TurnEnd::Failed, String::new());
            }
            // Cut at a length the program may let the model go on from.
            None | Some("max_tokens") => self.carry.turns.spoke(self.out.place),
            Some(_) => self.end(TurnEnd::Finished, String::new()),
        }
    }

    /// The program's own words in place of an answer: a limit or an error.
    fn failed(&mut self, content: &Raw, error: Option<&Raw>) {
        let mut shown = String::new();
        let mut take = |text: &str| {
            let text = Text::escaped(text);
            self.out
                .say(Voice::Notice, "", text.clone(), &mut Watch::Nothing);
            shown.push_str(&self.out.clip_fact(text));
        };
        if let Some(text) = inside(content) {
            take(text);
        } else {
            each_item(content, |item| {
                if let Some(text) = field(item, "text").and_then(inside) {
                    take(text);
                }
            });
        }
        if self.aside {
            return;
        }
        let kind = small(error).unwrap_or_default();
        let limit = matches!(&*kind, "rate_limit" | "billing_error");
        let how = if limit || self.out.patterns.is_limit(&shown) {
            TurnEnd::Limit
        } else {
            TurnEnd::Failed
        };
        self.carry.turns.works();
        self.end(how, clip(&shown, MAX_FACT));
    }

    fn call(&mut self, block: &Block<'_>) {
        let name = small(block.name).unwrap_or_default();
        let is_shell = matches!(&*name, "Bash" | "PowerShell");
        let mut watch = if is_shell {
            Watch::command()
        } else {
            Watch::Nothing
        };
        let Some(input) = block.input else { return };
        tool::input(input, self.out, &mut watch);
        if self.aside {
            return;
        }
        let mut does = watch.does();
        does.opens_pull = does.opens_pull || name.ends_with("create_pull_request");
        // A sub-agent of a workflow gives its last words to this tool.
        if name == "SubagentHandback"
            && let Some(text) = field(input, "message").and_then(inside)
        {
            let text = self.out.whole(Text::escaped(text));
            self.out.fact(FactKind::Said { text });
            self.end(TurnEnd::Finished, String::new());
            return;
        }
        let questions = tool::questions(&name, input, self.out);
        let asks = questions.is_some();
        if let Some(questions) = questions {
            self.out.fact(FactKind::Asked { questions });
        }
        if !is_shell && !asks && does == Does::default() {
            return;
        }
        let text = field(input, "command")
            .filter(|_| is_shell)
            .and_then(inside)
            .map_or_else(String::new, |text| self.out.script(Text::escaped(text)));
        self.carry.turns.call(Call {
            id: digest(small(block.id).unwrap_or_default().as_bytes()),
            text,
            began: self.out.place.at,
            does,
            asks,
            process: None,
        });
    }

    fn result(&mut self, block: &Block<'_>, whole: Option<&Raw>) {
        let call = small(block.tool_use_id).and_then(|id| self.carry.turns.result(&id));
        let mut watch = Watch::output(call.as_ref());
        let is_moved = block.content.is_some_and(is_moved);
        self.out.known = is_moved.then(Known::default);
        let head = block.content.map_or_else(String::new, |content| {
            tool::output(content, self.out, &mut watch)
        });
        if let Some(known) = self.out.known.take() {
            self.moved(&head, whole, known, &mut watch);
        }
        if self.aside {
            return;
        }
        self.carry.turns.goes_on();
        let Some(call) = call else { return };
        let outcome = if !is_true(block.is_error) {
            Outcome::Succeeded
        } else if head.starts_with("The user doesn't want to") {
            Outcome::Refused
        } else if head.starts_with("[Request interrupted") {
            Outcome::Interrupted
        } else {
            Outcome::Failed(exit_code(&head))
        };
        let stopped = !call.text.is_empty()
            && whole.is_some_and(|whole| is_true(field(whole, "interrupted")));
        let outcome = if stopped {
            Outcome::Interrupted
        } else {
            outcome
        };
        if outcome == Outcome::Succeeded && head.starts_with("Command running in background with") {
            self.carry.turns.call(call);
            return;
        }
        if call.asks {
            let text = self.out.clip_fact(Text::plain(&head));
            self.out.fact(FactKind::Answered { text });
        }
        if !call.text.is_empty() {
            // Of an output that is kept elsewhere the record has the first part twice.
            let moved = whole.filter(|_| is_moved);
            let output = moved
                .and_then(|whole| field(whole, "stdout"))
                .or(block.content)
                .map_or_else(Vec::new, |content| tool::tail(content, self.out));
            self.command(call, outcome, output);
        }
        let succeeded = outcome == Outcome::Succeeded;
        self.out.tell(watch, &mut self.carry.turns, succeeded);
    }

    /// An output that was too long is a file beside the record, which is read on
    /// its own. When the file is gone the record still has the first part of it.
    fn moved(&mut self, head: &str, whole: Option<&Raw>, known: Known, watch: &mut Watch) {
        let part = |name| whole.and_then(|whole| field(whole, name));
        let Some(folder) = self.found.outputs() else {
            return;
        };
        let session = folder.split_once('/').map_or("", |(_, session)| session);
        let path = small(part("persistedOutputPath")).or_else(|| {
            let (_, path) = head.split_once("saved to: ")?;
            let path = path.lines().next()?;
            // A command can print somebody else's record.
            path.contains(session).then_some(Cow::Borrowed(path))
        });
        let Some(file) = path.as_deref().and_then(|path| path.rsplit('/').next()) else {
            return;
        };
        // One that cannot be opened is there, and is told of where it is read.
        let kept = self.out.root.open_file(&format!("{folder}/{file}"));
        if !matches!(kept, Ok(None)) {
            return;
        }
        self.out.known = Some(known.again());
        let mut bytes = 0;
        for name in ["stdout", "stderr"] {
            if let Some(text) = part(name).and_then(inside) {
                let text = Text::escaped(text);
                bytes += text.clone().length();
                self.out.say(Voice::ToolOutput, "", text, watch);
            }
        }
        self.out.known = None;
        let size = number(part("persistedOutputSize")).and_then(|size| u64::try_from(size).ok());
        let missing = size.map(|size| size.saturating_sub(bytes));
        if missing != Some(0) {
            self.out.fact(FactKind::Unread { bytes: missing });
        }
    }

    /// Only what somebody typed while the agent worked, and what ended in the
    /// background; the other attachments are context for the model.
    fn attachment(&mut self, row: &Row<'_>) {
        let Some(attached) = row
            .attachment
            .and_then(|attached| self.part::<Attached<'_>>(attached))
        else {
            return;
        };
        let queued = small(attached.kind).is_some_and(|kind| kind == "queued_command");
        let mode = small(attached.mode);
        let known = matches!(mode.as_deref(), Some("prompt" | "task-notification"));
        if !queued || !known || is_true(attached.is_meta) {
            return;
        }
        let Some(prompt) = attached.prompt else {
            return;
        };
        if let Some(text) = inside(prompt) {
            self.asked(&unescaped(text), Voice::Human);
            return;
        }
        each_item(prompt, |item| {
            if let Some(text) = field(item, "text").and_then(inside) {
                self.asked(&unescaped(text), Voice::Human);
            }
        });
    }

    fn system(&mut self, row: &Row<'_>) {
        let kind = small(row.subtype);
        if matches!(
            kind.as_deref(),
            Some("turn_duration" | "stop_hook_summary" | "away_summary")
        ) && !self.aside
        {
            self.end(TurnEnd::Finished, String::new());
        }
        if is_true(row.is_meta) {
            return;
        }
        if let Some(text) = row.content.and_then(inside) {
            self.asked(&unescaped(text), Voice::Notice);
        }
    }
}

/// Whether a result only tells where its output is kept.
fn is_moved(content: &Raw) -> bool {
    let is_moved = |text: &str| text.starts_with("<persisted-output>");
    if let Some(text) = inside(content) {
        return is_moved(text);
    }
    let mut first = None;
    each_item(content, |block| {
        first = first.or_else(|| field(block, "text").and_then(inside).map(is_moved));
    });
    first == Some(true)
}

/// The block that starts `text`, if it is one the program writes:
/// `(tag, inside, what follows)`.
fn leading(text: &str) -> Option<(&str, &str, &str)> {
    const TAGS: [&str; 12] = [
        "system-reminder",
        "command-name",
        "command-message",
        "command-args",
        "local-command-stdout",
        "local-command-stderr",
        "local-command-caveat",
        "task-notification",
        "bash-input",
        "bash-stdout",
        "bash-stderr",
        "user-prompt-submit-hook",
    ];
    let (tag, body) = text.strip_prefix('<')?.split_once('>')?;
    let name = tag.split(' ').next()?;
    if !TAGS.contains(&name) {
        return None;
    }
    let close = format!("</{name}>");
    let (body, after) = body.split_once(&close)?;
    Some((name, body, after))
}

/// The inside of the first `<name>` in `body`.
fn tag<'t>(body: &'t str, name: &str) -> Option<&'t str> {
    let (_, rest) = body.split_once(&format!("<{name}>"))?;
    Some(rest.split_once(&format!("</{name}>"))?.0)
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
