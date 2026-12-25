//! One file's difference from the last commit, as numbered and coloured
//! lines: what `changes.py diff` printed, read as untrusted data on a worker.
use super::{
    Error,
    listing::Fields,
    syntax::{Language, Token},
    text,
};
use std::ops::Range;

/// Lines kept from one file; the rest are only noted as not shown.
pub(super) const MAX_LINES: usize = 5_000;
pub(super) const CUT: &str = "The rest of this file is not shown.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Added,
    Context,
    /// Where the next lines are in the file.
    Hunk,
    /// The app's own words, never the host's.
    Note,
    Removed,
}

impl Kind {
    /// git's own mark, so colour is never the only sign.
    pub(crate) const fn mark(self) -> &'static str {
        match self {
            Self::Added => "+",
            Self::Removed => "-",
            Self::Context | Self::Hunk | Self::Note => " ",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) kind: Kind,
    /// Its number in the new file, or in the old one for a removed line.
    pub(crate) number: Option<u32>,
    /// As it is drawn.
    pub(crate) text: String,
    /// As the file has it, where that is not the same.
    pub(crate) source: Option<text::Source>,
    pub(crate) tokens: Vec<(Range<usize>, Token)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Diff {
    pub(crate) lines: Vec<Line>,
    /// The index of the longest line, which sets how far the view scrolls.
    pub(crate) widest: usize,
}

struct Builder {
    language: &'static Language,
    diff: Diff,
    longest: usize,
}

impl Builder {
    fn full(&self) -> bool {
        self.diff.lines.len() >= MAX_LINES
    }

    fn note(&mut self, words: &str) {
        self.line(Kind::Note, None, words.to_owned());
    }

    fn code(&mut self, kind: Kind, number: u32, bytes: &[u8]) {
        let drawn = text::code(bytes);
        let source = text::source(bytes, &drawn);
        self.push(kind, Some(number), drawn, source);
    }

    fn line(&mut self, kind: Kind, number: Option<u32>, text: String) {
        self.push(kind, number, text, None);
    }

    fn push(
        &mut self,
        kind: Kind,
        number: Option<u32>,
        text: String,
        source: Option<text::Source>,
    ) {
        let tokens = match number {
            Some(_) => self.language.tokens(&text),
            None => Vec::new(),
        };
        let length = text.chars().count();
        if length > self.longest {
            self.longest = length;
            self.diff.widest = self.diff.lines.len();
        }
        self.diff.lines.push(Line {
            kind,
            number,
            text,
            source,
            tokens,
        });
    }
}

/// The difference in what the host printed for `path`.
pub(crate) fn parse(output: &[u8], path: &[u8]) -> Result<Diff, Error> {
    let mut fields = Fields::open(output)?;
    let kind = fields.next()?;
    if kind == b"nogit" {
        return Err(Error::NoGit);
    }
    let cut = fields.next()? == b"cut";
    let data = fields.counted()?;
    let mut build = Builder {
        language: Language::of(path),
        diff: Diff::default(),
        longest: 0,
    };
    let whole = match kind {
        b"diff" => patch(&mut build, data, cut),
        b"new" if data.contains(&0) => {
            build.note("Binary file");
            true
        }
        b"new" => new_file(&mut build, data, cut),
        b"link" => {
            build.note("Link to:");
            build.code(Kind::Added, 1, data);
            true
        }
        b"folder" => {
            build.note("A folder with a repository of its own");
            true
        }
        b"other" => {
            build.note("Not a regular file");
            true
        }
        b"gone" => {
            build.note("The file is no longer there. Refresh the list.");
            true
        }
        b"failed" => return Err(Error::Unreadable),
        _ => return Err(Error::Answer),
    };
    if cut || !whole {
        build.note(CUT);
    }
    Ok(build.diff)
}

/// The lines of `data`; without the last one when the host cut it.
fn lines(data: &[u8], cut: bool) -> impl Iterator<Item = &[u8]> {
    let end = match data.iter().rposition(|byte| *byte == b'\n') {
        Some(at) if cut || at + 1 == data.len() => at,
        _ => data.len(),
    };
    data[..end]
        .split(|byte| *byte == b'\n')
        .filter(move |_| !data.is_empty())
}

fn new_file(build: &mut Builder, data: &[u8], cut: bool) -> bool {
    if data.is_empty() {
        build.note("Empty file");
    }
    for (number, line) in (1..).zip(lines(data, cut)) {
        if build.full() {
            return false;
        }
        build.code(Kind::Added, number, line);
    }
    true
}

/// A unified diff. Only counted hunk lines are code: a removed `-- x` looks
/// like a header otherwise.
fn patch(build: &mut Builder, data: &[u8], cut: bool) -> bool {
    let (mut old, mut new) = (0_u32, 0_u32);
    let (mut old_left, mut new_left) = (0_u32, 0_u32);
    let mut facts = Vec::new();
    for line in lines(data, cut) {
        if build.full() {
            return false;
        }
        if old_left > 0 || new_left > 0 {
            match line.split_first() {
                Some((b'+', code)) => {
                    build.code(Kind::Added, new, code);
                    new = new.saturating_add(1);
                    new_left = new_left.saturating_sub(1);
                }
                Some((b'-', code)) => {
                    build.code(Kind::Removed, old, code);
                    old = old.saturating_add(1);
                    old_left = old_left.saturating_sub(1);
                }
                Some((b'\\', _)) => build.note("No line break at the end of the file"),
                context => {
                    build.code(Kind::Context, new, context.map_or(b"", |(_, code)| code));
                    old = old.saturating_add(1);
                    new = new.saturating_add(1);
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                }
            }
        } else if let Some(hunk) = hunk(line) {
            [old, old_left, new, new_left] = hunk;
            let place = if new_left == 0 { old } else { new };
            build.line(Kind::Hunk, None, format!("Line {}", place.max(1)));
        } else if line.starts_with(b"\\") {
            build.note("No line break at the end of the file");
        } else if line.starts_with(b"Binary files ") {
            facts.push("Binary file");
        } else if line.starts_with(b"old mode ") {
            facts.push("The file mode changed");
        } else if line.starts_with(b"rename from ") {
            facts.push("Renamed");
        } else if line.starts_with(b"deleted file ") {
            facts.push("Deleted");
        }
    }
    if build.diff.lines.is_empty() {
        if facts.is_empty() && !cut {
            facts.push("No difference from the last commit");
        }
        for fact in facts {
            build.note(fact);
        }
    }
    true
}

/// `@@ -old,count +new,count @@ …`; a count of one is left out.
fn hunk(line: &[u8]) -> Option<[u32; 4]> {
    let line = std::str::from_utf8(line.get(..line.len().min(80))?)
        .or_else(|error| std::str::from_utf8(&line[..error.valid_up_to()]))
        .ok()?;
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let side = |text: &str| -> Option<(u32, u32)> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let (old, old_count) = side(parts.next()?)?;
    let (new, new_count) = side(parts.next()?.strip_prefix('+')?)?;
    (parts.next()? == "@@").then_some([old, old_count, new, new_count])
}
