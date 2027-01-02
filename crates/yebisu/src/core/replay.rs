//! The first bytes of an attached Herdr 2 terminal, without two empty rows
//! that are not the terminal's (herdr-core 0.1.13). The core clears a screen
//! that is clear, which leaves a row above the history, and it scrolls the
//! history out by a whole screen, one row more than there is, which leaves a
//! row between the history and the screen.
use sheprd_backend::Size;

const CLEAR: &[u8] = b"\x1b[H\x1b[2J";
/// The clear comes right after the resets a replay begins with. Later ones
/// are the program's.
const PREFACE: usize = 1024;

pub(super) struct Replay {
    /// How many bytes may still come before the first clear.
    preface: Option<usize>,
    /// What ends the history, until it came.
    seam: Option<Vec<u8>>,
    /// The end of what came, while it may be the start of either.
    held: Vec<u8>,
}

impl Replay {
    /// For a terminal that has `size` on the host.
    pub(super) fn new(size: Size) -> Self {
        let mut seam = vec![b'\n'; usize::from(size.rows())];
        seam.extend(CLEAR);
        Self {
            preface: Some(PREFACE),
            seam: Some(seam),
            held: Vec::new(),
        }
    }

    /// Whether what came is all from above the screen.
    pub(super) fn awaits_screen(&self) -> bool {
        self.seam.is_some()
    }

    /// Somebody types: what comes now is the program's, as it comes. Without
    /// this, each output that ends with a line break would come a read late.
    pub(super) fn over(&mut self) {
        (self.preface, self.seam) = (None, None);
    }

    /// What of `bytes` and those held back is the terminal's.
    pub(super) fn next(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.held);
        all.extend(bytes);
        if self.preface.is_none() && self.seam.is_none() {
            return all;
        }
        let mut shown = Vec::new();
        if let Some(left) = self.preface {
            if let Some(at) = find(&all, CLEAR).filter(|at| *at <= left) {
                let after = all.split_off(at + CLEAR.len());
                all.truncate(at);
                shown = std::mem::replace(&mut all, after);
                self.preface = None;
            } else if all.len() > left {
                self.preface = None;
            } else {
                self.held = all.split_off(all.len() - begun(&all, CLEAR));
                self.preface = Some(left - all.len());
                return all;
            }
        }
        if let Some(seam) = &self.seam {
            if let Some(at) = find(&all, seam) {
                all.remove(at);
                self.seam = None;
            } else {
                self.held = all.split_off(all.len() - begun(&all, seam));
            }
        }
        shown.extend(all);
        shown
    }

    /// What was held back, once nothing more comes for now.
    pub(super) fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

fn find(bytes: &[u8], pattern: &[u8]) -> Option<usize> {
    memchr::memmem::find(bytes, pattern)
}

/// How many of the last `bytes` may be the start of `pattern`.
fn begun(bytes: &[u8], pattern: &[u8]) -> usize {
    let most = bytes.len().min(pattern.len() - 1);
    let begins = |length: &usize| bytes.ends_with(&pattern[..*length]);
    (1..=most).rev().find(begins).unwrap_or(0)
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
