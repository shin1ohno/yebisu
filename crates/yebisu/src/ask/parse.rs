//! The strict, bounded reading of the documents. Everything in them is
//! untrusted: a slot that is not exactly the contract's shape is refused as a
//! whole and drawn as unreadable. Fields this version does not know are named
//! on the card.
use super::{
    digest, flags,
    model::{
        Ask, AskOption, Body, Card, Change, Choice, FileChange, Given, Hunk, Look, Question,
        QuestionKind, Recommendation, Risk, Settled, Sign, Slot, Style, TerminalOnly, Then,
        Warning, Why,
    },
    rows::{self, Said},
    segments,
    text::{self, Kind},
};
use serde_json::{Map, Value};
use std::sync::Arc;

/// Why a document was refused. No word of the document is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refusal {
    // keep-sorted start
    #[error("its field \"{0}\" is missing or has another type")]
    Field(&'static str),
    #[error("its field \"{0}\" is larger than the limit")]
    Large(&'static str),
    #[error("it is not an object")]
    Shape,
    #[error("its state is not one this version knows")]
    State,
    #[error("it is written for another version of yebisu")]
    Version,
    // keep-sorted end
}

type Result<T, E = Refusal> = std::result::Result<T, E>;

/// The one version read; 1 was never released.
const VERSION: u64 = 2;
/// herdr-core's own limit for a value; longer fields cannot arrive.
const MAX_TEXT: usize = 1 << 20;
const MAX_NAME: usize = 4096;
const MAX_CHOICES: usize = 16;
const MAX_ASKS: usize = 16;
const MAX_OPTIONS: usize = 64;
const MAX_FILES: usize = 2048;
const MAX_LINES: usize = 400_000;
const MAX_ITEMS: usize = 64;
/// Characters of a name drawn in a header or a button.
const NAME_CHARS: usize = 200;
const LABEL_CHARS: usize = 600;

const CARD_FIELDS: [&str; 17] = [
    "agent",
    "agent_session",
    "agent_version",
    "attach",
    "choices",
    "created_ms",
    "cwd",
    "dialog_hidden",
    "hold_until_ms",
    "host",
    "project",
    "question",
    "session",
    "session_cwd",
    "session_name",
    "terminal",
    "terminal_only",
];
const QUESTION_FIELDS: [&str; 14] = [
    "agent_note",
    "asks",
    "body",
    "command",
    "context",
    "extra",
    "files",
    "grants",
    "kind",
    "terminal_text",
    "title",
    "tool",
    "truncated",
    "warnings",
];
const CHOICE_FIELDS: [&str; 7] = ["grants", "key", "label", "n", "style", "text", "then"];

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().ok_or(Refusal::Shape)
}

fn field<'a>(map: &'a Map<String, Value>, name: &'static str) -> Result<&'a Value> {
    map.get(name).ok_or(Refusal::Field(name))
}

fn string<'a>(map: &'a Map<String, Value>, name: &'static str, limit: usize) -> Result<&'a str> {
    let text = field(map, name)?.as_str().ok_or(Refusal::Field(name))?;
    if text.len() > limit {
        return Err(Refusal::Large(name));
    }
    Ok(text)
}

fn list<'a>(map: &'a Map<String, Value>, name: &'static str, limit: usize) -> Result<&'a [Value]> {
    let items = field(map, name)?.as_array().ok_or(Refusal::Field(name))?;
    if items.len() > limit {
        return Err(Refusal::Large(name));
    }
    Ok(items)
}

fn flag(map: &Map<String, Value>, name: &'static str) -> Result<bool> {
    field(map, name)?.as_bool().ok_or(Refusal::Field(name))
}

fn number(map: &Map<String, Value>, name: &'static str) -> Result<u64> {
    field(map, name)?.as_u64().ok_or(Refusal::Field(name))
}

/// A field that may be null.
fn nullable<'a, T>(
    map: &'a Map<String, Value>,
    name: &'static str,
    read: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>> {
    match field(map, name)? {
        Value::Null => Ok(None),
        value => read(value).map(Some).ok_or(Refusal::Field(name)),
    }
}

/// A field that need not be there, for the documents that name an answer
/// only when there was one.
fn absent<'a, T>(
    map: &'a Map<String, Value>,
    name: &'static str,
    read: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>> {
    match map.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => read(value).map(Some).ok_or(Refusal::Field(name)),
    }
}

fn is_hex(text: &str, len: usize) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f');
    text.len() == len && text.bytes().all(hex)
}

fn hex(map: &Map<String, Value>, name: &'static str, len: usize) -> Result<String> {
    let text = string(map, name, len)?;
    if !is_hex(text, len) {
        return Err(Refusal::Field(name));
    }
    Ok(text.to_owned())
}

fn versioned(map: &Map<String, Value>) -> Result<()> {
    if map.get("v").and_then(Value::as_u64) == Some(VERSION) {
        Ok(())
    } else {
        Err(Refusal::Version)
    }
}

fn unknown_fields(map: &Map<String, Value>, known: &[&str], out: &mut Vec<String>) {
    out.extend(
        map.keys()
            .filter(|key| !known.contains(&key.as_str()))
            .map(|key| text::line(key, 40).text),
    );
}

/// Counts the hidden characters of every text it cleans.
#[derive(Default)]
struct Cleaner {
    marks: usize,
}

impl Cleaner {
    fn text(&mut self, raw: &str, kind: Kind) -> String {
        let clean = text::clean(raw, kind);
        self.marks += clean.marks;
        clean.text
    }

    fn line(&mut self, raw: &str, chars: usize) -> String {
        let clean = text::line(raw, chars);
        self.marks += clean.marks;
        clean.text
    }

    /// A command or path on one line.
    fn path(&mut self, raw: &str) -> String {
        self.text(&raw.replace('\n', "\u{240a}"), Kind::Code)
    }

    /// What a choice allows from now on, word for word. Before the place it
    /// goes to stands a rule, which is a command or a path.
    fn grants(&mut self, items: &[Value]) -> Result<Vec<String>> {
        const PLACE: &str = " — in ";
        items
            .iter()
            .map(|item| {
                let text = item.as_str().ok_or(Refusal::Field("grants"))?;
                let Some((rule, place)) = text.rsplit_once(PLACE) else {
                    return Ok(self.text(text, Kind::Prose).replace('\n', " "));
                };
                let place = self.text(place, Kind::Prose).replace('\n', " ");
                Ok(format!("{}{PLACE}{place}", self.path(rule)))
            })
            .collect()
    }

    fn lines(&mut self, items: &[Value], name: &'static str) -> Result<Vec<String>> {
        items
            .iter()
            .map(|item| {
                let text = item.as_str().ok_or(Refusal::Field(name))?;
                Ok(self.line(text, LABEL_CHARS))
            })
            .collect()
    }
}

/// A slot's document, read at `version`.
pub(crate) fn slot(value: &Value, version: u64) -> Slot {
    Slot {
        version,
        body: body(value).unwrap_or_else(Body::Unreadable),
    }
}

fn body(value: &Value) -> Result<Body> {
    if value.is_null() {
        return Ok(Body::Free);
    }
    let map = object(value)?;
    versioned(map)?;
    let id = hex(map, "id", 32)?;
    match string(map, "state", MAX_NAME)? {
        "open" => card(id, string(map, "card", MAX_TEXT)?).map(|card| Body::Open(Arc::new(card))),
        "answered" => Ok(Body::Answered(settled(map, id)?)),
        "received" => Ok(Body::Received(settled(map, id)?)),
        "applied" => Ok(Body::Applied(settled(map, id)?)),
        "superseded" => {
            let why = match map.get("why").and_then(Value::as_str) {
                Some("terminal") => Why::Terminal,
                Some("gone") => Why::Gone,
                Some("unused") => Why::Unused,
                _ => Why::Unsaid,
            };
            Ok(Body::Superseded(settled(map, id)?, why))
        }
        _ => Err(Refusal::State),
    }
}

fn settled(map: &Map<String, Value>, id: String) -> Result<Settled> {
    let words = |value: &Value| {
        let text = value.as_str().filter(|text| text.len() <= MAX_NAME)?;
        Some(text::line(text, NAME_CHARS).text)
    };
    // An answer's own document holds its choice one level down.
    let answer = map.get("answer").and_then(Value::as_object).unwrap_or(map);
    Ok(Settled {
        id,
        answer_id: absent(map, "answer_id", |value| value.as_str().map(str::to_owned))?,
        digest: absent(map, "shown_digest", |value| {
            value
                .as_str()
                .filter(|text| is_hex(text, 64))
                .map(str::to_owned)
        })?,
        choice: absent(answer, "choice", words)?,
        from: absent(map, "from", words)?,
        at_ms: absent(map, "at_ms", Value::as_u64)?,
    })
}

/// The document of an open slot, as the host wrote it.
pub(crate) fn open_document(id: &str, raw: &str) -> Value {
    serde_json::json!({"v": VERSION, "id": id, "state": "open", "card": raw})
}

fn card(id: String, raw: &str) -> Result<Card> {
    let value = serde_json::from_str::<Value>(raw).map_err(|_| Refusal::Field("card"))?;
    let map = object(&value)?;
    let mut cleaner = Cleaner::default();
    let mut unknown = Vec::new();
    unknown_fields(map, &CARD_FIELDS, &mut unknown);
    let raw_question = object(field(map, "question")?)?;
    unknown_fields(raw_question, &QUESTION_FIELDS, &mut unknown);
    let question = question(raw_question, &mut cleaner)?;
    let choices = choices(map, &question, &mut cleaner, &mut unknown)?;
    let terminal_only = list(map, "terminal_only", MAX_ITEMS)?
        .iter()
        .map(|item| {
            let item = object(item)?;
            Ok(TerminalOnly {
                n: nullable(item, "n", digit)?,
                label: cleaner.line(string(item, "label", MAX_TEXT)?, LABEL_CHARS),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    unknown.sort();
    unknown.dedup();
    unknown.truncate(MAX_ITEMS);
    let agent = cleaner.line(string(map, "agent", MAX_NAME)?, NAME_CHARS);
    let session = string(map, "session", MAX_NAME)?;
    let terminal = nullable(map, "terminal", |value| {
        value.as_str().filter(|address| is_address(address))
    })?;
    let cwd = cleaner.path(string(map, "cwd", MAX_NAME)?);
    let segments = segments::split(&question.command);
    let terminal_says = rows::terminal_says(&question);
    let flags = flags::find(&question, &segments, &cwd);
    let dialog_hidden = flag(map, "dialog_hidden")?;
    let said = said(&agent, &question, dialog_hidden);
    let evidence = rows::build(
        &question,
        &choices,
        &terminal_only,
        &segments,
        &flags,
        &said,
    );
    Ok(Card {
        id,
        digest: digest::hex(raw.as_bytes()),
        raw: raw.into(),
        created_ms: number(map, "created_ms")?,
        hold_until_ms: nullable(map, "hold_until_ms", Value::as_u64)?,
        host_name: cleaner.line(string(map, "host", MAX_NAME)?, NAME_CHARS),
        agent_version: cleaner.line(string(map, "agent_version", MAX_NAME)?, NAME_CHARS),
        agent_session: string(map, "agent_session", MAX_NAME)?.to_owned(),
        session_name: cleaner.line(string(map, "session_name", MAX_NAME)?, NAME_CHARS),
        terminal: terminal.map(|terminal| (session.to_owned(), terminal.to_owned())),
        dialog_hidden,
        attach: cleaner.path(string(map, "attach", MAX_NAME)?),
        project: cleaner.line(string(map, "project", MAX_NAME)?, NAME_CHARS),
        session_cwd: cleaner.path(string(map, "session_cwd", MAX_NAME)?),
        cwd,
        repeat: rows::repeat(&agent, &question),
        agent,
        question,
        choices,
        terminal_only,
        marks: cleaner.marks,
        unknown,
        segments,
        terminal_says,
        flags,
        evidence: Arc::new(evidence),
    })
}

/// What the contract has the card say about what nobody told it.
fn said(agent: &str, question: &Question, dialog_hidden: bool) -> Vec<Said> {
    let permission = question.kind == QuestionKind::Permission;
    let codex = agent == "codex";
    let unread = question.terminal_text.trim().is_empty() && !dialog_hidden;
    let mut said = Vec::new();
    if permission && !codex && unread {
        said.push(Said::MayWarn);
    }
    if codex && !question.command.trim().is_empty() {
        said.push(Said::MayLeaveSandbox);
    }
    said.push(Said::MayOffer);
    if codex {
        said.push(Said::GoesOn);
    }
    said
}

/// A terminal's address: nothing but printable ASCII.
fn is_address(text: &str) -> bool {
    !text.is_empty() && text.len() <= 256 && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The number of a dialog's row.
fn digit(value: &Value) -> Option<u8> {
    value.as_u64().and_then(|n| u8::try_from(n).ok())
}

fn question(map: &Map<String, Value>, cleaner: &mut Cleaner) -> Result<Question> {
    let kind = match string(map, "kind", MAX_NAME)? {
        "permission" => QuestionKind::Permission,
        "question" => QuestionKind::Question,
        "plan" => QuestionKind::Plan,
        _ => return Err(Refusal::Field("kind")),
    };
    let extra = list(map, "extra", MAX_ITEMS)?
        .iter()
        .map(|pair| match pair.as_array().map(Vec::as_slice) {
            Some([Value::String(name), Value::String(text)]) => Ok((
                cleaner.line(name, NAME_CHARS),
                cleaner.text(text, Kind::Prose),
            )),
            _ => Err(Refusal::Field("extra")),
        })
        .collect::<Result<_>>()?;
    let warnings = list(map, "warnings", MAX_ITEMS)?
        .iter()
        .map(|warning| {
            let warning = object(warning)?;
            let path = cleaner.path(string(warning, "path", MAX_NAME)?);
            Ok(match string(warning, "code", MAX_NAME)? {
                "outside_project" => Warning::OutsideProject(path),
                "other_directory" => Warning::OtherDirectory(path),
                code => Warning::Other(cleaner.line(code, NAME_CHARS), path),
            })
        })
        .collect::<Result<_>>()?;
    let question = Question {
        kind,
        tool: cleaner.line(string(map, "tool", MAX_NAME)?, NAME_CHARS),
        title: cleaner.line(string(map, "title", MAX_TEXT)?, LABEL_CHARS),
        agent_note: cleaner.text(string(map, "agent_note", MAX_TEXT)?, Kind::Prose),
        command: cleaner.text(string(map, "command", MAX_TEXT)?, Kind::Code),
        body: cleaner.text(string(map, "body", MAX_TEXT)?, Kind::Prose),
        files: files(map, cleaner)?,
        asks: asks(map, cleaner)?,
        grants: cleaner.grants(list(map, "grants", MAX_ITEMS)?)?,
        extra,
        warnings,
        context: cleaner.text(string(map, "context", MAX_TEXT)?, Kind::Prose),
        terminal_text: cleaner.text(string(map, "terminal_text", MAX_TEXT)?, Kind::Prose),
        truncated: flag(map, "truncated")?,
    };
    if question.title.is_empty() {
        return Err(Refusal::Field("title"));
    }
    Ok(question)
}

fn files(map: &Map<String, Value>, cleaner: &mut Cleaner) -> Result<Vec<FileChange>> {
    let mut lines = 0;
    list(map, "files", MAX_FILES)?
        .iter()
        .map(|file| {
            let file = object(file)?;
            let hunks = list(file, "hunks", MAX_LINES)?
                .iter()
                .map(|hunk| {
                    let hunk = object(hunk)?;
                    let read = list(hunk, "lines", MAX_LINES)?;
                    lines += read.len();
                    if lines > MAX_LINES {
                        return Err(Refusal::Large("lines"));
                    }
                    Ok(Hunk {
                        old_start: number(hunk, "old_start")?,
                        new_start: number(hunk, "new_start")?,
                        lines: read
                            .iter()
                            .map(|line| diff_line(line, cleaner))
                            .collect::<Result<_>>()?,
                    })
                })
                .collect::<Result<_>>()?;
            Ok(FileChange {
                path: cleaner.path(string(file, "path", MAX_NAME)?),
                change: match string(file, "change", MAX_NAME)? {
                    "add" => Change::Add,
                    "edit" => Change::Edit,
                    "delete" => Change::Delete,
                    "move" => Change::Move,
                    _ => return Err(Refusal::Field("change")),
                },
                note: cleaner.line(string(file, "note", MAX_TEXT)?, LABEL_CHARS),
                hunks,
            })
        })
        .collect()
}

/// `["+", "text"]`. A line that holds a line break would draw as two, the
/// second without its sign.
fn diff_line(line: &Value, cleaner: &mut Cleaner) -> Result<(Sign, String)> {
    let Some([Value::String(sign), Value::String(text)]) = line.as_array().map(Vec::as_slice)
    else {
        return Err(Refusal::Field("lines"));
    };
    let sign = match sign.as_str() {
        "+" => Sign::Added,
        "-" => Sign::Removed,
        " " | "" => Sign::Same,
        _ => return Err(Refusal::Field("lines")),
    };
    if text.contains('\n') {
        return Err(Refusal::Field("lines"));
    }
    Ok((sign, cleaner.text(text, Kind::Prose)))
}

fn asks(map: &Map<String, Value>, cleaner: &mut Cleaner) -> Result<Vec<Ask>> {
    list(map, "asks", MAX_ASKS)?
        .iter()
        .map(|ask| {
            let ask = object(ask)?;
            let question = cleaner.text(string(ask, "question", MAX_TEXT)?, Kind::Prose);
            if question.trim().is_empty() {
                return Err(Refusal::Field("asks"));
            }
            let options = list(ask, "options", MAX_OPTIONS)?
                .iter()
                .map(|option| {
                    let option = object(option)?;
                    let label = cleaner.line(string(option, "label", MAX_TEXT)?, LABEL_CHARS);
                    if label.is_empty() {
                        return Err(Refusal::Field("options"));
                    }
                    let description = string(option, "description", MAX_TEXT)?;
                    Ok(AskOption {
                        label,
                        description: cleaner.text(description, Kind::Prose),
                        preview: cleaner.text(string(option, "preview", MAX_TEXT)?, Kind::Prose),
                    })
                })
                .collect::<Result<_>>()?;
            Ok(Ask {
                question,
                header: cleaner.line(string(ask, "header", MAX_NAME)?, NAME_CHARS),
                multi: flag(ask, "multi")?,
                own_words: flag(ask, "own_words")?,
                options,
            })
        })
        .collect()
}

fn choices(
    map: &Map<String, Value>,
    question: &Question,
    cleaner: &mut Cleaner,
    unknown: &mut Vec<String>,
) -> Result<Vec<Choice>> {
    let mut choices = Vec::<Choice>::new();
    for choice in list(map, "choices", MAX_CHOICES)? {
        let choice = object(choice)?;
        unknown_fields(choice, &CHOICE_FIELDS, unknown);
        let key = string(choice, "key", 128)?;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_-.:".contains(&byte);
        if key.is_empty() || !key.bytes().all(plain) || choices.iter().any(|c| c.key == key) {
            return Err(Refusal::Field("choices"));
        }
        let n = nullable(choice, "n", digit)?;
        if n.is_some() && choices.iter().any(|choice| choice.n == n) {
            return Err(Refusal::Field("n"));
        }
        let label = cleaner.line(string(choice, "label", MAX_TEXT)?, LABEL_CHARS);
        if label.is_empty() {
            return Err(Refusal::Field("label"));
        }
        let choice = Choice {
            key: key.to_owned(),
            n,
            label,
            then: match string(choice, "then", MAX_NAME)? {
                "runs" => Then::Runs,
                "goes_on" => Then::GoesOn,
                "stops" => Then::Stops,
                _ => return Err(Refusal::Field("then")),
            },
            style: match string(choice, "style", MAX_NAME)? {
                "default" => Style::Default,
                "primary" => Style::Primary,
                "danger" => Style::Danger,
                _ => return Err(Refusal::Field("style")),
            },
            grants: cleaner.grants(list(choice, "grants", MAX_ITEMS)?)?,
            text: match string(choice, "text", MAX_NAME)? {
                "none" => false,
                "required" => true,
                _ => return Err(Refusal::Field("text")),
            },
        };
        // What was cut cannot be approved, whatever the host offers.
        if !(question.truncated && choice.approves()) {
            choices.push(choice);
        }
    }
    Ok(choices)
}

/// A slot's recommendation; `None` when there is none.
pub(crate) fn recommendation(value: &Value) -> Result<Option<Recommendation>> {
    /// Limits of the contract, in full-width characters.
    const HEADLINE: usize = 28;
    const TEXT: usize = 120;
    const LOOK: usize = 3;
    if value.is_null() {
        return Ok(None);
    }
    let map = object(value)?;
    versioned(map)?;
    let mut cleaner = Cleaner::default();
    let wide = |text: &str| unicode_width::UnicodeWidthStr::width(text).div_ceil(2);
    let headline = cleaner.line(string(map, "headline", MAX_NAME)?, NAME_CHARS);
    if wide(&headline) > HEADLINE {
        return Err(Refusal::Large("headline"));
    }
    // One line, as the helper writes it: a line break could push the
    // beginning out of the text field.
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = one_line(string(map, "text", MAX_NAME)?);
    if wide(&text) > TEXT {
        return Err(Refusal::Large("text"));
    }
    let answers = list(map, "answers", MAX_ASKS)?
        .iter()
        .map(|entry| {
            let entry = object(entry)?;
            let options = list(entry, "options", MAX_OPTIONS)?
                .iter()
                .map(|place| place.as_u64().and_then(|place| usize::try_from(place).ok()))
                .collect::<Option<_>>()
                .ok_or(Refusal::Field("options"))?;
            Ok(Given {
                options,
                text: one_line(string(entry, "text", MAX_TEXT)?),
            })
        })
        .collect::<Result<_>>()?;
    let look = list(map, "look", LOOK)?
        .iter()
        .map(|look| {
            let look = object(look)?;
            Ok(Look {
                path: cleaner.path(string(look, "path", MAX_NAME)?),
                line: number(look, "line")?,
                why: cleaner.line(string(look, "why", MAX_NAME)?, NAME_CHARS),
            })
        })
        .collect::<Result<_>>()?;
    Ok(Some(Recommendation {
        id: hex(map, "id", 32)?,
        digest: hex(map, "digest", 64)?,
        choice: string(map, "choice", 128)?.to_owned(),
        answers,
        text_shown: cleaner.text(&text, Kind::Prose),
        text,
        headline,
        reason: cleaner.text(string(map, "reason", MAX_TEXT)?, Kind::Prose),
        checked: cleaner.lines(list(map, "checked", MAX_ITEMS)?, "checked")?,
        look,
        risk: match string(map, "risk", MAX_NAME)? {
            "low" => Risk::Low,
            "medium" => Risk::Medium,
            "high" => Risk::High,
            _ => return Err(Refusal::Field("risk")),
        },
    }))
}

#[cfg(test)]
#[path = "recorded_tests.rs"]
mod recorded_tests;
#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
