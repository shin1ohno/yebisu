//! Proof that masking worked: given the secrets that were planted, finds every
//! piece of eight or more characters that survived, in bytes, in events, on
//! any screen those events draw, and in files. For tests of every crate part;
//! it shares no code with the rules it checks.

use super::{Error, Result};
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::Line,
    term::cell::Cell,
};
use base64::Engine;
use std::{collections::HashMap, fs, ops::Range, path::Path};
use yebisu_recall::{
    model::{Event, Moment},
    tap::{Observer, Op, Tap, row_text},
};

/// Characters of the shortest fragment that counts.
pub const FRAGMENT: usize = 8;

/// A piece of a planted secret that somebody could read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leak {
    /// Which of the planted secrets.
    pub secret: usize,
    /// Bytes of it that lie together.
    pub bytes: usize,
    /// Where, in words.
    pub place: String,
}

/// Secrets that must not be anywhere.
pub struct Planted {
    /// Every fragment in every form it is looked for.
    fragments: HashMap<[u8; FRAGMENT], usize>,
    /// Secrets shorter than a fragment are looked for whole.
    short: Vec<(usize, Vec<u8>)>,
}

/// Blanks and frames say nothing about a value; without them one that a
/// program broke over rows is in one piece again.
fn is_filler(character: char) -> bool {
    character.is_whitespace()
        || character.is_control()
        || matches!(character, '\u{2500}'..='\u{259f}' | '|')
}

fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !is_filler(*c)).collect()
}

impl Planted {
    pub fn new<S: AsRef<str>>(secrets: impl IntoIterator<Item = S>) -> Self {
        let mut planted = Self {
            fragments: HashMap::new(),
            short: Vec::new(),
        };
        for (index, secret) in secrets.into_iter().enumerate() {
            let secret = secret.as_ref();
            if secret.len() < FRAGMENT {
                planted.short.push((index, secret.as_bytes().to_vec()));
                continue;
            }
            planted.add(index, secret.as_bytes());
            planted.add(index, squeezed(secret).as_bytes());
            planted.add_encoded(index, secret.as_bytes());
        }
        planted
    }

    fn add(&mut self, index: usize, form: &[u8]) {
        for window in form.windows(FRAGMENT) {
            if let Ok(window) = window.try_into() {
                self.fragments.entry(window).or_insert(index);
            }
        }
    }

    /// The forms in which a clipboard or a dump carries a secret.
    fn add_encoded(&mut self, index: usize, secret: &[u8]) {
        for before in 0..3 {
            let mut padded = vec![0; before];
            padded.extend_from_slice(secret);
            let text = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&padded);
            // The first and last characters depend on what is around it.
            let last = text.len().saturating_sub(2);
            self.add(index, text.as_bytes().get(4..last).unwrap_or_default());
        }
        let hex: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        // Sixteen digits are eight characters; half of that proves little.
        for window in hex.as_bytes().windows(2 * FRAGMENT).step_by(2 * FRAGMENT) {
            self.add(index, window);
        }
    }

    fn search(&self, bytes: &[u8], place: &str, leaks: &mut Vec<Leak>) {
        let mut found: Option<(usize, Range<usize>)> = None;
        let mut close = |found: Option<(usize, Range<usize>)>| {
            if let Some((secret, range)) = found {
                leaks.push(Leak {
                    secret,
                    bytes: range.len(),
                    place: format!("{place}, byte {}", range.start),
                });
            }
        };
        for (at, window) in bytes.windows(FRAGMENT).enumerate() {
            let known = <[u8; FRAGMENT]>::try_from(window)
                .ok()
                .and_then(|window| self.fragments.get(&window));
            let Some(secret) = known else { continue };
            match &mut found {
                Some((last, range)) if last == secret && range.end + 1 == at + FRAGMENT => {
                    range.end = at + FRAGMENT;
                }
                _ => close(found.replace((*secret, at..at + FRAGMENT))),
            }
        }
        close(found);
        for (secret, short) in &self.short {
            let hit = bytes
                .windows(short.len().max(1))
                .position(|window| window == short);
            close(hit.map(|at| (*secret, at..at + short.len())));
        }
    }

    /// Looks through `bytes` as they are, and through what a person would read
    /// of them: without control sequences, blanks, frames and line ends.
    pub fn in_bytes(&self, bytes: &[u8], place: &str) -> Vec<Leak> {
        let mut leaks = Vec::new();
        self.search(bytes, place, &mut leaks);
        let shown = squeezed(&String::from_utf8_lossy(&without_sequences(bytes)));
        self.search(shown.as_bytes(), &format!("{place}, as text"), &mut leaks);
        leaks
    }

    /// Looks through everything `events` say, and through every screen they
    /// draw, the ones that were gone a moment later too.
    pub fn in_events(&self, cols: u16, rows: u16, events: &[(Moment, Event)]) -> Vec<Leak> {
        let mut leaks = Vec::new();
        let mut tap = Tap::new(cols, rows, 0, Pictures::default());
        let mut output = Vec::new();
        for (index, (_, event)) in events.iter().enumerate() {
            let place = format!("event {index}");
            match event {
                Event::Output(bytes) => {
                    output.extend_from_slice(bytes);
                    tap.feed(bytes);
                }
                Event::Paint { bytes, .. } => {
                    leaks.extend(self.in_bytes(bytes, &place));
                    tap.restart();
                    tap.feed(bytes);
                }
                Event::Size { cols, rows } => tap.resize(*cols, *rows),
                other => leaks.extend(self.in_bytes(format!("{other:?}").as_bytes(), &place)),
            }
            let shown = squeezed(&rows_text(tap.grid(), 0..tap.rows() as i32));
            let lost = std::mem::take(&mut tap.observer_mut().0);
            for picture in lost.iter().chain([&shown]) {
                self.search(
                    picture.as_bytes(),
                    &format!("{place}, on the screen"),
                    &mut leaks,
                );
            }
        }
        leaks.extend(self.in_bytes(&output, "output"));
        leaks
    }

    /// Looks through every file below `directory`, and through their names.
    /// What is sealed or compressed has to be opened before.
    pub fn in_directory(&self, directory: &Path) -> Result<Vec<Leak>> {
        let mut leaks = Vec::new();
        let mut open = vec![directory.to_owned()];
        while let Some(path) = open.pop() {
            for entry in fs::read_dir(&path).map_err(Error::Read)? {
                let entry = entry.map_err(Error::Read)?;
                let place = entry.path();
                let name = place.display().to_string();
                self.search(name.as_bytes(), "a file name", &mut leaks);
                let kind = entry.file_type().map_err(Error::Read)?;
                if kind.is_dir() {
                    open.push(place);
                } else if kind.is_file() {
                    let bytes = fs::read(&place).map_err(Error::Read)?;
                    leaks.extend(self.in_bytes(&bytes, &name));
                }
            }
        }
        Ok(leaks)
    }
}

/// Rows before they were lost, with their neighbours.
#[derive(Default)]
struct Pictures(Vec<String>);

impl Observer for Pictures {
    const OVERWRITE: bool = true;

    fn before(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>) {
        if op == Op::ClearSaved {
            return;
        }
        let last = grid.screen_lines() as i32;
        let near = (rows.start - 2).max(0)..(rows.end + 2).min(last);
        let picture = squeezed(&rows_text(grid, near));
        if self.0.last() != Some(&picture) {
            self.0.push(picture);
        }
    }
}

fn rows_text(grid: &Grid<Cell>, rows: Range<i32>) -> String {
    let mut text = String::new();
    for line in rows {
        row_text(&grid[Line(line)][..], &mut text);
        text.push('\n');
    }
    text
}

/// `bytes` without control sequences: a simple reader, on purpose not the one
/// that masking uses. The content of strings stays, because it can be read.
fn without_sequences(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().copied().peekable();
    while let Some(byte) = rest.next() {
        if byte != 0x1b {
            out.push(byte);
            continue;
        }
        if rest.peek() == Some(&b'[') {
            rest.next();
            while rest.next_if(|byte| (0x20..0x40).contains(byte)).is_some() {}
            rest.next_if(|byte| (0x40..0x7f).contains(byte));
        }
    }
    out
}

#[cfg(test)]
#[path = "leak_tests.rs"]
mod tests;
