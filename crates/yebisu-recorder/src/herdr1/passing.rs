//! Whether lines may have run through a screen between two looks at it. The
//! history of a pane holds what scrolls out at the top, and nothing of what a
//! program writes over: a window of six rows that shows the end of a long log,
//! or a full-screen program. All that tells of the lines nobody saw is that
//! nothing of the rows before is left.

use super::{
    history::Placed,
    row::{Row, VEIL, ink},
};
use std::collections::{HashMap, HashSet};

/// Rows that must have moved together for the old screen to count as seen to
/// its end.
const RUN: usize = 4;
/// Adjacent rows that are replaced at once before they count as a window that
/// lines run through. Fewer are a prompt or a line of progress.
const WINDOW: usize = 4;
/// Rows from the top that agree before a history counts as grown from a screen.
const LEAD: usize = 5;
/// Characters that agree at the start of a line that was cut to a new width.
const CUT: usize = 16;
/// Rows of the longest prompt. A screen with no more than that may be what
/// `clear` left of anything.
const PROMPT: usize = 3;
/// Reads that a shell may need to show its first prompt.
const START: u64 = 8;

/// The screen at the last look and what is new since.
pub struct Sight<'a> {
    pub was: &'a [Row],
    /// The rows that scrolled out, then the screen.
    pub now: &'a [Placed],
    pub rows: usize,
    pub resized: bool,
    /// Rows that scroll out at the top are kept.
    pub history: bool,
    /// The history went away with this look: another screen took its place.
    pub entered: bool,
    /// Reads of the program's output between the two looks.
    pub reads: u64,
    /// The pane showed something before: its shell is not just starting.
    pub started: bool,
}

/// What the two screens say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Passed {
    /// Lines may have passed that no look saw.
    pub lost: bool,
    /// Lines run through a screen that keeps no history.
    pub runs: bool,
}

/// Whether a row says something that tells it from the lines of a frame, or
/// did before it was hidden.
pub fn words(row: &Row) -> bool {
    row.is_veil() || row.chars().any(char::is_alphanumeric)
}

/// What stays of a row whose numbers, bars and spinner move.
fn letters(row: &Row) -> String {
    row.chars().filter(|c| c.is_alphabetic()).collect()
}

fn trimmed(row: &Row) -> String {
    if row.is_veil() {
        return VEIL.to_owned();
    }
    row.text().trim_end().to_owned()
}

impl Sight<'_> {
    pub fn judge(&self) -> Passed {
        if self.resized {
            return self.across_sizes();
        }
        let start = self.now.len().saturating_sub(self.rows);
        let screen: Vec<&Row> = self.now[start..].iter().map(|placed| &placed.row).collect();
        let now: Vec<String> = self
            .now
            .iter()
            .filter(|placed| words(&placed.row))
            .map(|placed| trimmed(&placed.row))
            .collect();
        let several = self.reads > 1;
        let filled = now.len() * 2 >= self.rows;
        let stayed = self.was.iter().zip(&screen).any(|(was, is)| stays(was, is));
        if self.entered {
            // A new screen, after more than one read: something else may have
            // been on it before.
            let lost = !stayed && several;
            return Passed {
                lost,
                runs: lost && filled,
            };
        }
        let everywhere: HashSet<&str> = now.iter().map(String::as_str).collect();
        let left = now.iter().filter(|row| *row == VEIL).count();
        let many = (self.rows / 4).max(WINDOW + 2);
        let mut passed = Passed::default();
        let mut survived = false;
        for moved in self.windows(&screen) {
            if self.history {
                // Hidden rows all look alike: only their number tells.
                let (veils, words): (Vec<_>, Vec<_>) = moved.iter().partition(|row| *row == VEIL);
                let gone = words
                    .iter()
                    .filter(|row| !everywhere.contains(row.as_str()));
                let gone = gone.count() + veils.len().saturating_sub(left);
                passed.lost |= several && gone >= WINDOW;
                continue;
            }
            let here = survives(&moved, &now, |a, b| a == b);
            survived |= here;
            passed.lost |= !here && (moved.len() >= many || several && moved.len() >= WINDOW);
            passed.runs |= here && moved.len() >= many;
        }
        if !self.history && several && !survived {
            passed.lost |= !stayed && (filled || self.was.iter().any(|row| !row.is_blank()));
            passed.lost |= self.is_cleared(&screen);
        }
        passed.runs |= passed.lost && !self.history;
        passed
    }

    /// The rows of each stretch that was written over, without those that only
    /// count or turn in their place.
    fn windows(&self, screen: &[&Row]) -> Vec<Vec<String>> {
        let mut windows = Vec::new();
        let mut window: Vec<(&Row, &Row)> = Vec::new();
        for (was, is) in self.was.iter().zip(screen.iter().copied()) {
            if !was.same_text(is) {
                window.push((was, is));
            } else if words(was) {
                windows.push(std::mem::take(&mut window));
            }
        }
        windows.push(window);
        windows.into_iter().map(|window| moved(&window)).collect()
    }

    /// A screen that begins as before and shows no more than a prompt, although
    /// more was written than that: this is what `clear` leaves of anything.
    fn is_cleared(&self, screen: &[&Row]) -> bool {
        let was: Vec<&Row> = self.was.iter().filter(|row| !row.is_blank()).collect();
        let is = screen.iter().copied().filter(|row| !row.is_blank());
        let is: Vec<&Row> = is.take(PROMPT + 1).collect();
        if is.len() > PROMPT {
            return false;
        }
        if was.is_empty() {
            // Each row may have come with a read of its own.
            let least = if self.started { 0 } else { START };
            return self.reads > least.max(is.len() as u64 + 1);
        }
        let Some((last, first)) = is.split_last() else {
            // It was not blank, and nothing of it stayed.
            return true;
        };
        // The command that was typed behind the prompt is gone.
        was.len() >= is.len()
            && first.iter().zip(&was).all(|(is, was)| was.same_text(is))
            && was.get(first.len()).is_some_and(|row| last.goes_on_in(row))
    }

    /// After a resize no row is where it was: whole lines are looked for.
    fn across_sizes(&self) -> Passed {
        let was = lines(self.was.iter());
        let now = lines(self.now.iter().map(|placed| &placed.row));
        if was.len() < WINDOW {
            return Passed::default();
        }
        let lost = if self.history {
            let gone = |line: &&String| !now.iter().any(|here| same_line(line, here));
            self.reads > 1 && was.iter().filter(gone).count() >= WINDOW
        } else {
            !survives(&was, &now, same_line)
        };
        let runs = lost && !self.history;
        Passed { lost, runs }
    }
}

/// A command typed behind a prompt is still that prompt, and a line that
/// counts is still that line.
fn stays(was: &Row, is: &Row) -> bool {
    let letters = letters(was);
    !was.is_blank() && was.goes_on_in(is) || !letters.is_empty() && letters == self::letters(is)
}

fn moved(window: &[(&Row, &Row)]) -> Vec<String> {
    let mut before: HashMap<String, usize> = HashMap::new();
    let mut after: HashMap<String, usize> = HashMap::new();
    for (was, is) in window {
        *before.entry(letters(was)).or_default() += 1;
        *after.entry(letters(is)).or_default() += 1;
    }
    // Rows that all read alike but for their numbers may be a log that runs.
    let counts = |was: &Row, is: &Row| {
        let name = letters(was);
        let own = |all: &HashMap<String, usize>| all.get(&name) == Some(&1);
        !name.is_empty() && name == letters(is) && own(&before) && own(&after)
    };
    window
        .iter()
        .filter(|(was, is)| words(was) && !counts(was, is))
        .map(|(was, _)| trimmed(was))
        .collect()
}

/// Whether some lines that stood together still do.
fn survives(was: &[String], now: &[String], same: impl Fn(&str, &str) -> bool) -> bool {
    let run = RUN.min(was.len()).max(1);
    was.windows(run).any(|run| {
        now.windows(run.len())
            .any(|here| run.iter().zip(here).all(|(a, b)| same(a, b)))
    })
}

/// The lines with words that rows make up, without their blanks.
fn lines<'a>(rows: impl Iterator<Item = &'a Row>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for row in rows {
        line.extend(ink(row.chars()));
        if !row.wrapped {
            lines.push(std::mem::take(&mut line));
        }
    }
    lines.push(line);
    lines.retain(|line| line.chars().any(char::is_alphanumeric));
    lines
}

/// The same line, or what a narrower screen without a history left of it.
fn same_line(a: &str, b: &str) -> bool {
    let long = a.chars().take(CUT).count() == CUT && b.chars().take(CUT).count() == CUT;
    a == b || long && (a.starts_with(b) || b.starts_with(a))
}

/// Whether a history begins with the screen before it, so that nothing was
/// cleared in between. `None` when that screen showed nothing.
pub fn leads(was: &[Row], now: &[Placed]) -> Option<bool> {
    let last = was.iter().rposition(|row| !row.is_blank())?;
    let mut agreed = 0;
    for (at, row) in was[..=last].iter().enumerate() {
        if row.is_blank() {
            continue;
        }
        let same = now.get(at).is_some_and(|placed| {
            placed.row.same_text(row) || at == last && row.goes_on_in(&placed.row)
        });
        if !same {
            // Below them a program may have drawn its prompt again, and in the
            // place of the last row the line of its progress.
            return Some(agreed >= LEAD || at == last && agreed > 0);
        }
        agreed += 1;
    }
    Some(true)
}

#[cfg(test)]
#[path = "passing_tests.rs"]
mod tests;
