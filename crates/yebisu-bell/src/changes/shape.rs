//! Changes in the shape devices read, kept within the limits of one answer.

use super::{
    MAX_BYTES, MAX_FILE_LINES, MAX_FILES, MAX_LINES,
    patch::{File, Line, Mark, Status},
};
use crate::origin::{ChangedFile, Changes, DiffLine};
use yebisu_bell_core::text::{self, REPLACEMENT};

/// The longest path shown, in bytes; a longer one keeps its start and end.
const MAX_PATH: usize = 512;
/// Characters kept of one line.
const MAX_LINE: usize = 500;
/// What the JSON of a file and of a line needs besides their text.
const FILE_COST: usize = 110;
const LINE_COST: usize = 64;

pub(super) struct Shape {
    base: String,
    total: usize,
    files: Vec<ChangedFile>,
    lines: usize,
    bytes: usize,
    pub(super) truncated: bool,
}

impl Shape {
    pub(super) fn new(base: String) -> Self {
        Self {
            base,
            total: 0,
            files: Vec::new(),
            lines: 0,
            bytes: 0,
            truncated: false,
        }
    }

    pub(super) fn finish(self) -> Changes {
        Changes {
            base: self.base,
            total: u32::try_from(self.total).unwrap_or(u32::MAX),
            truncated: self.truncated,
            files: self.files,
        }
    }

    /// Whether another file would still get lines.
    pub(super) fn has_room(&self) -> bool {
        self.files.len() < MAX_FILES && self.lines < MAX_LINES && self.bytes < MAX_BYTES
    }

    /// Counts a file that is not listed.
    pub(super) fn skip(&mut self) {
        self.total += 1;
        self.truncated = true;
    }

    pub(super) fn file(&mut self, file: File<'_>) {
        let remark = match (&file.counts, file.old_path) {
            (_, Some(old)) if file.status == Status::Renamed => {
                Some(format!("名前の変更元: {}", path(old)))
            }
            (None, _) => Some("バイナリファイル".to_owned()),
            _ if !file.patched => Some("表示を省略しました".to_owned()),
            _ if file.lines.is_empty() => Some("内容の変更なし".to_owned()),
            _ => None,
        };
        let (added, removed) = file.counts.unwrap_or_default();
        self.add(
            file.path,
            file.status,
            (added, removed),
            remark,
            &file.lines,
        );
    }

    pub(super) fn add(
        &mut self,
        name: &[u8],
        status: Status,
        (added, removed): (u32, u32),
        remark: Option<String>,
        lines: &[Line<'_>],
    ) {
        let path = path(name);
        let cost = FILE_COST + escaped(&path);
        if self.files.len() >= MAX_FILES || self.bytes + cost > MAX_BYTES {
            self.skip();
            return;
        }
        self.total += 1;
        self.bytes += cost;
        let mut file = ChangedFile {
            path,
            status: status.name().to_owned(),
            added,
            removed,
            truncated: false,
            lines: Vec::new(),
        };
        let remark = remark.map(|text| DiffLine {
            kind: "hunk".to_owned(),
            old: None,
            new: None,
            text,
        });
        for line in remark.into_iter().chain(lines.iter().map(shown)) {
            let cost = LINE_COST + escaped(&line.text);
            if file.lines.len() >= MAX_FILE_LINES
                || self.lines >= MAX_LINES
                || self.bytes + cost > MAX_BYTES
            {
                file.truncated = true;
                self.truncated = true;
                break;
            }
            self.lines += 1;
            self.bytes += cost;
            file.lines.push(line);
        }
        self.files.push(file);
    }
}

fn shown(line: &Line<'_>) -> DiffLine {
    DiffLine {
        kind: match line.mark {
            Mark::Hunk => "hunk",
            Mark::Context => "context",
            Mark::Added => "added",
            Mark::Removed => "removed",
        }
        .to_owned(),
        old: line.old,
        new: line.new,
        text: one_line(line.text),
    }
}

/// Untrusted bytes as one line that is safe to show, cut to [`MAX_LINE`].
fn one_line(bytes: &[u8]) -> String {
    // Four bytes per character at most, so a minified file is not converted whole.
    let start = bytes.get(..MAX_LINE * 4 + 4).unwrap_or(bytes);
    let clean = text::clean(&String::from_utf8_lossy(start));
    let mut out: String = clean
        .chars()
        .take(MAX_LINE)
        .map(|character| {
            if character == '\n' {
                REPLACEMENT
            } else {
                character
            }
        })
        .collect();
    if start.len() < bytes.len() || clean.chars().nth(MAX_LINE).is_some() {
        out.push('…');
    }
    out
}

fn path(bytes: &[u8]) -> String {
    let clean = text::clean(&String::from_utf8_lossy(bytes));
    text::cut(&clean.replace('\n', &REPLACEMENT.to_string()), MAX_PATH).0
}

/// Bytes of `text` inside a JSON string. It has no control characters.
fn escaped(text: &str) -> usize {
    text.len()
        + text
            .bytes()
            .filter(|byte| matches!(byte, b'"' | b'\\'))
            .count()
}
