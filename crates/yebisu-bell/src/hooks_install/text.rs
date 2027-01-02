//! Edits JSON as text, so that everything the edit is not about keeps its
//! bytes: order, indentation, line endings and number spelling. A parsed and
//! rewritten file would lose all of them, and this file belongs to the owner.

use serde_json::Value;

/// A value and where it stands in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    Text(String),
    /// A number, `true`, `false` or `null`.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub key: String,
    /// Where the key begins.
    pub start: usize,
    pub value: Node,
}

impl Node {
    /// The last member of that name counts, as in every JSON reader here.
    pub fn get(&self, key: &str) -> Option<&Member> {
        match &self.kind {
            Kind::Object(members) => members.iter().rev().find(|member| member.key == key),
            _ => None,
        }
    }

    pub fn items(&self) -> &[Node] {
        match &self.kind {
            Kind::Array(items) => items,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The spans of what this value contains, commas excluded.
    fn children(&self) -> Vec<(usize, usize)> {
        match &self.kind {
            Kind::Object(members) => members
                .iter()
                .map(|member| (member.start, member.value.end))
                .collect(),
            Kind::Array(items) => items.iter().map(|item| (item.start, item.end)).collect(),
            Kind::Text(_) | Kind::Other => Vec::new(),
        }
    }
}

/// Locates every value of `text`. `None` when it is not strict JSON.
pub fn parse(text: &str) -> Option<Node> {
    // The strict reader decides what is valid, so the walk below may be simple.
    serde_json::from_str::<Value>(text).ok()?;
    Walk { text, at: 0 }.value()
}

struct Walk<'a> {
    text: &'a str,
    at: usize,
}

impl Walk<'_> {
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.at), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
        bytes.get(self.at).copied()
    }

    fn take(&mut self, wanted: u8) -> Option<()> {
        (self.peek()? == wanted).then(|| self.at += 1)
    }

    fn string(&mut self) -> Option<String> {
        self.peek()?;
        let start = self.at;
        let bytes = self.text.as_bytes();
        self.at += 1;
        while *bytes.get(self.at)? != b'"' {
            self.at += if bytes[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        serde_json::from_str(self.text.get(start..self.at)?).ok()
    }

    /// Reads `item` after `item` up to `close`.
    fn list<T>(&mut self, close: u8, item: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        self.at += 1;
        let mut all = Vec::new();
        if self.peek()? == close {
            self.at += 1;
            return Some(all);
        }
        loop {
            all.push(item(self)?);
            if self.peek()? == close {
                self.at += 1;
                return Some(all);
            }
            self.take(b',')?;
        }
    }

    fn value(&mut self) -> Option<Node> {
        let first = self.peek()?;
        let start = self.at;
        let kind = match first {
            b'{' => Kind::Object(self.list(b'}', |walk| {
                walk.peek()?;
                let start = walk.at;
                let key = walk.string()?;
                walk.take(b':')?;
                let value = walk.value()?;
                Some(Member { key, start, value })
            })?),
            b'[' => Kind::Array(self.list(b']', Self::value)?),
            b'"' => Kind::Text(self.string()?),
            _ => {
                let rest = self.text.get(start..)?;
                let length = rest
                    .find([',', ']', '}', ' ', '\t', '\r', '\n'])
                    .unwrap_or(rest.len());
                self.at += length;
                Kind::Other
            }
        };
        Some(Node {
            start,
            end: self.at,
            kind,
        })
    }
}

/// JSON to insert, with its members in the written order.
#[derive(Debug, Clone)]
pub enum New {
    Object(Vec<(&'static str, New)>),
    Array(Vec<New>),
    Value(Value),
}

/// How a file is laid out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    unit: String,
    newline: &'static str,
}

impl Layout {
    /// Guesses from the first indented line; two spaces when there is none.
    pub fn of(text: &str) -> Self {
        let unit = text
            .lines()
            .skip(1)
            .map(|line| &line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
            .find(|indent| !indent.is_empty())
            .unwrap_or("  ");
        Self {
            unit: unit.to_owned(),
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
        }
    }

    /// Writes `new`. `indent` is that of its own line, `None` for one line.
    fn write(&self, out: &mut String, new: &New, indent: Option<&str>) {
        let deeper = indent.map(|indent| format!("{indent}{}", self.unit));
        let brake = |out: &mut String, indent: Option<&str>| {
            if let Some(indent) = indent {
                out.push_str(self.newline);
                out.push_str(indent);
            }
        };
        let comma = |out: &mut String, index: usize| {
            if index > 0 {
                out.push_str(if indent.is_some() { "," } else { ", " });
            }
        };
        match new {
            New::Value(value) => out.push_str(&value.to_string()),
            New::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    comma(out, index);
                    brake(out, deeper.as_deref());
                    self.write(out, item, deeper.as_deref());
                }
                brake(out, indent);
                out.push(']');
            }
            New::Object(members) => {
                out.push('{');
                for (index, (key, value)) in members.iter().enumerate() {
                    comma(out, index);
                    brake(out, deeper.as_deref());
                    out.push_str(&member(key));
                    self.write(out, value, deeper.as_deref());
                }
                brake(out, indent);
                out.push('}');
            }
        }
    }

    /// `text` with `new` as the last child of `parent`, under `key` when the
    /// parent is an object.
    pub fn insert(&self, text: &str, parent: &Node, key: Option<&str>, new: &New) -> String {
        let children = parent.children();
        let line = |at: usize| {
            let line = text[..at].rfind('\n').map_or(0, |end| end + 1);
            let indent = text[line..at].trim_start_matches([' ', '\t']);
            // The indentation, and whether nothing else stands before `at`.
            (&text[line..at - indent.len()], indent.is_empty())
        };
        let mut piece = String::new();
        let (from, to) = match children.last() {
            Some(&(start, end)) => {
                let (indent, alone) = line(start);
                piece.push(',');
                if alone {
                    piece.push_str(self.newline);
                    piece.push_str(indent);
                } else {
                    piece.push(' ');
                }
                piece.push_str(&key.map(member).unwrap_or_default());
                self.write(&mut piece, new, alone.then_some(indent));
                (end, end)
            }
            None => {
                let outer = text[..parent.start].rfind('\n').map_or(0, |end| end + 1);
                let before = &text[outer..parent.start];
                let indent = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
                // An empty object on a line of a larger file still gets lines.
                let inner = format!("{indent}{}", self.unit);
                piece.push_str(self.newline);
                piece.push_str(&inner);
                piece.push_str(&key.map(member).unwrap_or_default());
                self.write(&mut piece, new, Some(&inner));
                piece.push_str(self.newline);
                piece.push_str(indent);
                (parent.start + 1, parent.end - 1)
            }
        };
        format!("{}{piece}{}", &text[..from], &text[to..])
    }
}

fn member(key: &str) -> String {
    format!("{}: ", Value::from(key))
}

/// `text` without the child `index` of `parent`, and without its comma.
pub fn remove(text: &str, parent: &Node, index: usize) -> String {
    let children = parent.children();
    let (from, to) = match (index.checked_sub(1), children.get(index + 1)) {
        (_, Some(next)) => (children[index].0, next.0),
        (Some(before), None) => (children[before].1, children[index].1),
        (None, None) => (parent.start + 1, parent.end - 1),
    };
    format!("{}{}", &text[..from], &text[to..])
}
