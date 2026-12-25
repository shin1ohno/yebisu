//! Records, statuses and foreground programs as JSON, never larger than a
//! reader takes.
//!
//! A segment cannot start without a record, and a reader stops at an entry it
//! cannot read. So a fact that is too large is not refused but shortened, and
//! shows it: a text that was cut ends in `…`, and `…+3` stands for three
//! arguments or labels that were left out.

use crate::{
    Error, Result,
    model::{Foreground, MAX_TEXT, Record, Status},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, io};

/// Bytes of one fact as JSON.
pub(super) const MAX_FACT: usize = 1 << 20;

/// Bytes of JSON in a shortened fact: for each text, for all arguments and for
/// all labels. A record, which has the most, has six texts beside its lists;
/// the rest of [`MAX_FACT`] is for field names and numbers.
const TEXT: usize = MAX_TEXT;
const ARGUMENTS: usize = 448 << 10;
const LABELS: usize = 160 << 10;

/// Stands where something was left out. The marks have no blank in them:
/// an argument with one can be taken for the task of an agent.
const MARK: &str = "…";

/// A fact that can be made to fit [`MAX_FACT`].
pub(super) trait Shorten: Serialize + DeserializeOwned {
    fn shortened(&self) -> Self;
}

/// Appends `fact` to `out`, shortened if it has to be.
pub(super) fn write<T: Shorten>(fact: &T, out: &mut Vec<u8>) -> Result<()> {
    if append(fact, out)? || append(&fact.shortened(), out)? {
        Ok(())
    } else {
        Err(Error::Invalid("fact"))
    }
}

pub(super) fn parse<T: Shorten>(payload: &[u8], what: &'static str) -> Result<T> {
    if payload.len() > MAX_FACT {
        return Err(Error::TooLarge {
            what,
            got: payload.len() as u64,
            limit: MAX_FACT as u64,
        });
    }
    serde_json::from_slice(payload).map_err(|_| Error::Invalid(what))
}

/// Appends `fact` if it fits; otherwise `out` is as before.
fn append(fact: &impl Serialize, out: &mut Vec<u8>) -> Result<bool> {
    let start = out.len();
    let left = MAX_FACT;
    match serde_json::to_writer(Bounded { out, left }, fact) {
        Ok(()) => Ok(true),
        Err(error) if error.is_io() => {
            out.truncate(start);
            Ok(false)
        }
        Err(_) => Err(Error::Invalid("fact")),
    }
}

/// Refuses what is too much while it is written, so that a huge fact never
/// takes more memory than one that fits.
struct Bounded<'a> {
    out: &'a mut Vec<u8>,
    left: usize,
}

impl io::Write for Bounded<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.left = self
            .left
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        self.out.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shorten for Record {
    fn shortened(&self) -> Self {
        // Every field is named, so that a new one has to be thought of here.
        let Self {
            origin,
            session,
            core,
            address,
            created,
            name,
            argv,
            cwd,
            labels: named,
            parent,
            cols,
            rows,
        } = self;
        Self {
            origin: *origin,
            session: clip(session),
            core: clip(core),
            address: clip(address),
            created: *created,
            name: name.as_deref().map(clip),
            argv: arguments(argv),
            cwd: clip(cwd),
            labels: labels(named),
            parent: parent.as_deref().map(clip),
            cols: *cols,
            rows: *rows,
        }
    }
}

impl Shorten for Option<Box<Foreground>> {
    fn shortened(&self) -> Self {
        let Foreground { name, argv, cwd } = &**self.as_ref()?;
        Some(Box::new(Foreground {
            name: clip(name),
            argv: arguments(argv),
            cwd: clip(cwd),
        }))
    }
}

impl Shorten for Option<Box<Status>> {
    fn shortened(&self) -> Self {
        let Status {
            app,
            state,
            kind,
            msg,
            progress,
            title,
        } = &**self.as_ref()?;
        Some(Box::new(Status {
            app: clip(app),
            state: clip(state),
            kind: kind.as_deref().map(clip),
            msg: clip(msg),
            progress: *progress,
            title: clip(title),
        }))
    }
}

/// The first arguments, as many as fit.
fn arguments(argv: &[String]) -> Vec<String> {
    let mut left = ARGUMENTS;
    let mut kept: Vec<String> = argv
        .iter()
        .map(|argument| clip(argument))
        .take_while(|argument| fits(&mut left, &[argument]))
        .collect();
    let dropped = argv.len() - kept.len();
    if dropped > 0 {
        kept.push(format!("{MARK}+{dropped}"));
    }
    kept
}

/// The first labels in the order of their names, as many as fit.
fn labels(all: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut left = LABELS;
    let mut kept: BTreeMap<String, String> = all
        .iter()
        .map(|(name, value)| (clip(name), clip(value)))
        .take_while(|(name, value)| fits(&mut left, &[name, value]))
        .collect();
    let dropped = all.len() - kept.len();
    if dropped > 0 {
        // It sorts behind the others, because the first label can name a task.
        let last = kept.last_key_value().map_or("", |(name, _)| name);
        kept.insert(format!("{last}{MARK}"), format!("{MARK}+{dropped}"));
    }
    kept
}

/// Takes the room of one list entry from `left`, if there is that much.
fn fits(left: &mut usize, texts: &[&String]) -> bool {
    // Two quotes, and a comma or a colon.
    let size = texts
        .iter()
        .map(|text| text.chars().map(width).sum::<usize>() + 3)
        .sum();
    let rest = left.checked_sub(size);
    *left = rest.unwrap_or(*left);
    rest.is_some()
}

/// The longest start of `text` that takes at most [`TEXT`] bytes of JSON.
fn clip(text: &str) -> String {
    let mut size = 0;
    // Where to cut so that the mark still fits.
    let mut end = 0;
    for (at, character) in text.char_indices() {
        if size + MARK.len() <= TEXT {
            end = at;
        }
        size += width(character);
        if size > TEXT {
            return format!("{}{MARK}", &text[..end]);
        }
    }
    text.to_owned()
}

/// Bytes a character takes inside a JSON text as `serde_json` writes it.
fn width(character: char) -> usize {
    match character {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '\0'..' ' => 6,
        _ => character.len_utf8(),
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
