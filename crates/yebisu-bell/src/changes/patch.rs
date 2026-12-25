//! Reads `git diff --raw --numstat --patch -z`: every changed file, then every
//! file's counts, then the patches, all in the same order. A patch is given to
//! a file only when its header names that file.

/// How a file changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Added,
    Deleted,
    Modified,
    Renamed,
    Untracked,
}

impl Status {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Deleted => "deleted",
            Self::Modified => "modified",
            Self::Renamed => "renamed",
            Self::Untracked => "untracked",
        }
    }
}

/// What a line of a diff is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// The heading of a hunk, or a remark in place of lines.
    Hunk,
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line<'a> {
    pub(super) mark: Mark,
    pub(super) old: Option<u32>,
    pub(super) new: Option<u32>,
    pub(super) text: &'a [u8],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct File<'a> {
    pub(super) path: &'a [u8],
    pub(super) old_path: Option<&'a [u8]>,
    pub(super) status: Status,
    /// Lines added and removed; `None` for a binary file.
    pub(super) counts: Option<(u32, u32)>,
    pub(super) lines: Vec<Line<'a>>,
    /// Its patch was in the output, though it may have had no lines.
    pub(super) patched: bool,
    /// A file that became a link or the other way round has two patches.
    patches: u8,
}

pub(super) struct Patch<'a> {
    pub(super) files: Vec<File<'a>>,
    /// False when some patches could not be matched to their files.
    pub(super) complete: bool,
}

pub(super) fn parse(output: &[u8]) -> Patch<'_> {
    let mut rest = output;
    let mut files = Vec::new();
    while let Some(after) = rest.strip_prefix(b":") {
        let Some(file) = raw(after, &mut rest) else {
            return Patch {
                files,
                complete: false,
            };
        };
        files.push(file);
    }
    let mut complete = counts(&mut rest, &mut files);
    complete &= patches(rest, &mut files);
    Patch { files, complete }
}

/// The field up to the next zero byte.
fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = rest.iter().position(|byte| *byte == 0)?;
    let (field, after) = rest.split_at(end);
    *rest = after.get(1..).unwrap_or_default();
    Some(field)
}

/// `100644 100644 4cb29ea 0000000 M`, then one path, or two for a rename.
fn raw<'a>(mut from: &'a [u8], rest: &mut &'a [u8]) -> Option<File<'a>> {
    let heading = field(&mut from)?;
    let word = heading.rsplit(|byte| *byte == b' ').next()?;
    let first = field(&mut from)?;
    let (status, second) = match word.first()? {
        b'A' => (Status::Added, None),
        b'C' => (Status::Added, Some(field(&mut from)?)),
        b'D' => (Status::Deleted, None),
        b'R' => (Status::Renamed, Some(field(&mut from)?)),
        _ => (Status::Modified, None),
    };
    *rest = from;
    Some(File {
        path: second.unwrap_or(first),
        old_path: second.map(|_| first),
        status,
        counts: None,
        lines: Vec::new(),
        patched: false,
        patches: if word.starts_with(b"T") { 2 } else { 1 },
    })
}

/// `2\t1\tpath`, or `2\t1\t`, old path, new path. An empty field ends them.
fn counts<'a>(rest: &mut &'a [u8], files: &mut [File<'a>]) -> bool {
    let mut files = files.iter_mut();
    while !rest.is_empty() {
        let Some(entry) = field(rest) else {
            return false;
        };
        if entry.is_empty() {
            return true;
        }
        let mut parts = entry.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let path = if path.is_empty() {
            let _old = field(rest);
            field(rest)
        } else {
            Some(path)
        };
        let Some(file) = files.next().filter(|file| Some(file.path) == path) else {
            return false;
        };
        file.counts = number(added).zip(number(removed));
    }
    true
}

fn number(digits: &[u8]) -> Option<u32> {
    std::str::from_utf8(digits).ok()?.parse().ok()
}

const HEADER: &[u8] = b"diff --git ";

fn patches<'a>(output: &'a [u8], files: &mut [File<'a>]) -> bool {
    let mut lines = output.split_inclusive(|byte| *byte == b'\n').peekable();
    for file in files {
        for _ in 0..file.patches {
            // Without a header the output was cut before this file; another
            // file's header means that the order is not understood.
            if !lines.next().is_some_and(|header| names(header, file)) {
                return false;
            }
            file.patched = true;
            // Between the header and the first hunk are only Git's own remarks.
            while let Some(line) = lines.next_if(|line| !line.starts_with(HEADER)) {
                if let Some((old, new)) = hunk(line) {
                    file.lines.push(Line {
                        mark: Mark::Hunk,
                        old: None,
                        new: None,
                        text: content(line),
                    });
                    body(&mut lines, &mut file.lines, old, new);
                }
            }
        }
    }
    lines.next().is_none()
}

/// Whether a `diff --git` line is about `file`. Git quotes some names; those
/// are recognised by their quotes and their place in the order.
fn names(header: &[u8], file: &File<'_>) -> bool {
    let Some(names) = content(header).strip_prefix(HEADER) else {
        return false;
    };
    let quoted = |path: &[u8]| {
        path.iter()
            .any(|byte| *byte < b' ' || matches!(*byte, b'"' | b'\\' | 0x7f))
    };
    let old = file.old_path.unwrap_or(file.path);
    if quoted(old) || quoted(file.path) {
        return names.contains(&b'"');
    }
    names == [b"a/", old, b" b/", file.path].concat()
}

/// The two ranges of `@@ -1,3 +1,4 @@ heading`: first line and length each.
fn hunk(line: &[u8]) -> Option<((u32, u32), (u32, u32))> {
    let ranges = std::str::from_utf8(line.strip_prefix(b"@@ -")?.split(|b| *b == b'@').next()?);
    let (old, new) = ranges.ok()?.trim_end().split_once(" +")?;
    let range = |text: &str| {
        let (first, length) = text.split_once(',').unwrap_or((text, "1"));
        Some((first.parse().ok()?, length.parse().ok()?))
    };
    Some((range(old)?, range(new)?))
}

/// Reads exactly the lines the hunk announced, so that nothing inside a file
/// is taken for a header.
fn body<'a>(
    lines: &mut impl Iterator<Item = &'a [u8]>,
    out: &mut Vec<Line<'a>>,
    (mut old, mut old_left): (u32, u32),
    (mut new, mut new_left): (u32, u32),
) {
    while old_left > 0 || new_left > 0 {
        let Some(line) = lines.next() else { return };
        let (Some(first), text) = (line.first(), content(line)) else {
            return;
        };
        let text = text.get(1..).unwrap_or_default();
        let mark = match first {
            b'+' => Mark::Added,
            b'-' => Mark::Removed,
            // "\ No newline at end of file"
            b'\\' => continue,
            _ => Mark::Context,
        };
        let (in_old, in_new) = (mark != Mark::Added, mark != Mark::Removed);
        out.push(Line {
            mark,
            old: in_old.then_some(old),
            new: in_new.then_some(new),
            text,
        });
        if in_old {
            old = old.saturating_add(1);
            old_left = old_left.saturating_sub(1);
        }
        if in_new {
            new = new.saturating_add(1);
            new_left = new_left.saturating_sub(1);
        }
    }
}

/// A line without its end.
pub(super) fn content(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
