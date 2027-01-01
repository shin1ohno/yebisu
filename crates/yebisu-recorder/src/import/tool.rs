//! Tool calls and results, the same for both agents.

use super::{
    Voice,
    facts::{Question, Watch},
    json::{Raw, Text, each_entry, each_item, field, inside, small},
    out::Out,
};

/// Values inside values. Deeper ones are written as they are in the record.
const MAX_DEPTH: usize = 8;
/// Bytes of the start of a result that say how it ended.
const HEAD: usize = 1024;

/// Every value of a tool's input. A well-known name is left out; any other
/// stands before its value, as the program shows it and so that the masking
/// rules see `password: …`.
pub(super) fn input(raw: &Raw, out: &mut Out<'_>, watch: &mut Watch) {
    Input { out, watch }.walk(Name::First(""), raw, 0);
}

/// An input whose command was told already.
pub(super) fn input_beside_command(raw: &Raw, out: &mut Out<'_>) {
    let watch = &mut Watch::Nothing;
    let mut input = Input { out, watch };
    each_entry(raw, |name, value| {
        if name != "command" && name != "cmd" {
            input.name(name, value, 1);
        }
    });
}

/// Characters of a name that are written before a value, and of its last word:
/// the rules on names look at no more than 40 around the word that says it is a
/// secret, and know no longer one.
const MAX_NAME: usize = 128;
const MAX_WORD: usize = 40;
/// Shorter values are no secrets, for any rule.
const SHORT: usize = 4;

/// The name of a value: its own, or one it shares with the items before it.
#[derive(Clone, Copy)]
enum Name<'n> {
    First(&'n str),
    Again(&'n str),
}

struct Input<'i, 'o> {
    out: &'i mut Out<'o>,
    watch: &'i mut Watch,
}

impl Input<'_, '_> {
    fn name(&mut self, name: &str, raw: &Raw, depth: usize) {
        let mut limit = MAX_NAME;
        let word = name.rsplit(char::is_whitespace).next().unwrap_or(name);
        if word.chars().nth(MAX_WORD).is_some() {
            limit = MAX_WORD;
        }
        let start = name.char_indices().rev().nth(limit - 1);
        let start = start.map_or(0, |(at, _)| at);
        if start > 0 {
            // Too long for a name: it is a text of its own, and its end is what
            // tells the rules about the value.
            self.say("", Text::plain(name));
        }
        self.walk(Name::First(&name[start..]), raw, depth);
    }

    fn walk(&mut self, name: Name<'_>, raw: &Raw, depth: usize) {
        let text = raw.get();
        // A list of numbers is one line, as it is written.
        let nested = text.starts_with('{') || (text.starts_with('[') && text.contains('"'));
        if nested && depth < MAX_DEPTH {
            if text.starts_with('{') {
                each_entry(raw, |name, value| self.name(name, value, depth + 1));
                return;
            }
            let mut name = name;
            each_item(raw, |value| {
                self.walk(name, value, depth + 1);
                if let Name::First(first) = name {
                    name = Name::Again(first);
                }
            });
            return;
        }
        let (Name::First(own) | Name::Again(own)) = name;
        let is_said = !own.is_empty() && !is_plain(own) && !matches!(text, "null" | "[]");
        let (value, length) = match inside(raw) {
            Some(string) => (Text::escaped(string), string.len()),
            None if nested => (Text::escaped(text), text.len()),
            None if is_said => (Text::plain(text), text.len()),
            None => return,
        };
        if let Some(prefix) = self.prefix(name, &value, length) {
            self.say(&prefix, value);
        } else {
            self.out.left_out = true;
        }
    }

    /// What stands before a value, or `None` when the value has to be left out:
    /// only its name says that it is a secret, and there is no more room for names.
    fn prefix(&mut self, name: Name<'_>, value: &Text<'_>, length: usize) -> Option<String> {
        let (Name::First(text) | Name::Again(text)) = name;
        if text.is_empty() || is_plain(text) {
            return Some(String::new());
        }
        let prefix = format!("{text}: ");
        if matches!(name, Name::First(_)) {
            return Some(prefix);
        }
        if let Some(spare) = self.out.spare.checked_sub(prefix.len()) {
            self.out.spare = spare;
            return Some(prefix);
        }
        let can_stand_alone = length < SHORT || !self.out.needs_name(&prefix, value.clone());
        can_stand_alone.then(String::new)
    }

    fn say(&mut self, prefix: &str, text: Text<'_>) {
        self.out.say(Voice::ToolInput, prefix, text, self.watch);
    }
}

/// Names whose value explains itself.
fn is_plain(name: &str) -> bool {
    matches!(
        name,
        "chars"
            | "cmd"
            | "command"
            | "content"
            | "description"
            | "file_path"
            | "input"
            | "message"
            | "new_source"
            | "new_string"
            | "notebook_path"
            | "old_string"
            | "path"
            | "pattern"
            | "plan"
            | "prompt"
            | "query"
            | "question"
            | "script"
            | "text"
            | "url"
    )
}

/// What a result shows: a string, or blocks of which the text ones count.
/// Returns its first bytes, unmasked, to be read and never kept.
pub(super) fn output(content: &Raw, out: &mut Out<'_>, watch: &mut Watch) -> String {
    let mut head = String::new();
    if let Some(text) = inside(content) {
        Text::escaped(text).fill(&mut head, HEAD);
        out.say(Voice::ToolOutput, "", Text::escaped(text), watch);
        return head;
    }
    let blocks = each_item(content, |block| {
        // Pictures have none of these.
        let block = field(block, "resource").unwrap_or(block);
        for name in ["text", "tool_name", "title", "url"] {
            let Some(text) = field(block, name).and_then(inside) else {
                continue;
            };
            if head.is_empty() {
                Text::escaped(text).fill(&mut head, HEAD);
            }
            out.say(Voice::ToolOutput, "", Text::escaped(text), watch);
        }
    });
    if !blocks && content.get() != "null" {
        walk_output(content, 0, out, watch);
    }
    head
}

/// A result of a shape no version was seen to write: every string in it.
fn walk_output(raw: &Raw, depth: usize, out: &mut Out<'_>, watch: &mut Watch) {
    if let Some(text) = inside(raw) {
        out.say(Voice::ToolOutput, "", Text::escaped(text), watch);
    } else if raw.get().starts_with('{') && depth < MAX_DEPTH {
        each_entry(raw, |name, value| {
            // Pictures and sound, as base64.
            if name != "data" {
                walk_output(value, depth + 1, out, watch);
            }
        });
    } else if raw.get().starts_with('[') && depth < MAX_DEPTH {
        each_item(raw, |value| walk_output(value, depth + 1, out, watch));
    }
}

/// Questions of one dialog, and answers that one of them offers.
const MAX_QUESTIONS: usize = 8;

/// What a tool asks the person, if it is one that does.
pub(super) fn questions(name: &str, input: &Raw, out: &Out<'_>) -> Option<Vec<Question>> {
    let mut asked = Vec::new();
    match name {
        "AskUserQuestion" | "request_user_input" => {
            each_item(field(input, "questions")?, |question| {
                let Some(text) = small(field(question, "question")) else {
                    return;
                };
                let mut choices = Vec::new();
                if let Some(options) = field(question, "options") {
                    each_item(options, |option| {
                        let label = small(field(option, "label").or(Some(option)));
                        if let Some(label) = label.filter(|_| choices.len() < MAX_QUESTIONS) {
                            choices.push(out.clip_fact(Text::plain(&label)));
                        }
                    });
                }
                if asked.len() < MAX_QUESTIONS {
                    let text = out.clip_fact(Text::plain(&text));
                    asked.push(Question { text, choices });
                }
            });
        }
        "ExitPlanMode" => {
            let mut text = "Plan: ".to_owned();
            if let Some(plan) = field(input, "plan").and_then(inside) {
                Text::escaped(plan).fill(&mut text, HEAD);
            }
            asked.push(Question {
                text: out.clip_fact(Text::plain(&text)),
                choices: Vec::new(),
            });
        }
        _ => return None,
    }
    Some(asked)
}

/// The last rows of what a command printed: its result is mostly there.
pub(super) fn tail(content: &Raw, out: &Out<'_>) -> Vec<String> {
    let mut last = inside(content);
    if last.is_none() {
        each_item(content, |block| {
            last = field(block, "text").and_then(inside).or(last);
        });
    }
    last.map_or_else(Vec::new, |text| out.tail(text))
}
