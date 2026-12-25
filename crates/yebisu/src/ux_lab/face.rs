//! How the terminal programs of the fleet look: the part each one draws again
//! and again under its transcript (a question with its options, the input
//! line, the line that tells it works), after the real Claude Code, Codex and
//! Gemini. Text only; `agent.rs` puts it on a screen. Marks that no font of
//! the lab has (the iPad takes them from Apple's symbol fonts) are drawn with
//! near ones: `*` and `◆` for the stars of Claude Code and Gemini.
//!
//! The questions follow Claude Code 2.1.358 (drawn by the program itself in a
//! terminal of 100 and 56 columns), and the sources and snapshots of Codex and
//! Gemini CLI of December 2026.
use super::fleet::{Phase, Question};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

/// What a program shows of itself.
pub(crate) struct Face<'a> {
    pub(crate) app: &'a str,
    pub(crate) phase: Phase,
    pub(crate) question: Option<&'a Question>,
    pub(crate) picked: usize,
    pub(crate) typed: &'a str,
    /// Seconds in this phase.
    pub(crate) seconds: u64,
    pub(crate) folder: &'a str,
    pub(crate) cols: usize,
    pub(crate) rows: usize,
}

/// The rows a program draws again, and where its cursor stands in them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Block {
    pub(crate) rows: Vec<String>,
    /// Row and column; `None` hides the cursor.
    pub(crate) cursor: Option<(usize, usize)>,
}

/// A line of a question that stands for the edge of what it is about: Claude
/// Code draws a dashed line there, Gemini a box around what is between two.
pub(crate) const EDGE: &str = "╌";

const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const OFF: &str = "\x1b[0m";

/// The columns `text` takes, without its escape sequences.
pub(crate) fn columns(text: &str) -> usize {
    plain(text).width()
}

/// `text` without its escape sequences.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI: `[`, parameters, one letter.
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            out.push(c);
        }
    }
    out
}

/// Breaks `text` into rows of at most `width` columns, at spaces and between
/// wide characters, as the programs do it themselves. Later rows start with
/// `hang` spaces.
pub(crate) fn wrap(text: &str, width: usize, hang: usize) -> Vec<String> {
    let width = width.max(8);
    let hang = hang.min(width / 2);
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut used = 0;
    let mut chars = text.chars().peekable();
    while let Some(&first) = chars.peek() {
        // The next piece that stays together: a word, a space, a wide character.
        let mut piece = String::new();
        let mut size = 0;
        while let Some(&c) = chars.peek() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    piece.push(c);
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
                continue;
            }
            let columns = c.width().unwrap_or(0);
            let alone = |c: char| c == ' ' || c.width().unwrap_or(0) > 1;
            if size > 0 && (alone(c) || alone(first)) {
                break;
            }
            piece.push(c);
            size += columns;
            chars.next();
            if alone(c) {
                break;
            }
        }
        if used + size > width && used > hang {
            rows.push(std::mem::replace(&mut row, " ".repeat(hang)));
            used = hang;
            if piece.trim().is_empty() {
                continue;
            }
        }
        // A word longer than a row is cut; escape sequences take no columns.
        let mut escaping = false;
        for c in piece.chars() {
            escaping |= c == '\x1b';
            let columns = if escaping { 0 } else { c.width().unwrap_or(0) };
            escaping &= !c.is_ascii_alphabetic();
            if used + columns > width {
                rows.push(std::mem::replace(&mut row, " ".repeat(hang)));
                used = hang;
            }
            row.push(c);
            used += columns;
        }
    }
    rows.push(row);
    rows
}

/// The first `width` columns of `text`, with `…` for what was cut.
fn cut(text: &str, width: usize) -> String {
    if columns(text) <= width {
        return text.to_owned();
    }
    let mut row = wrap(text, width.saturating_sub(1), 0);
    format!("{}{OFF}…", row.swap_remove(0).trim_end())
}

/// A question of Claude Code in a terminal of `height` rows. It first closes
/// its empty rows; what is still too much goes at the top, and a line above
/// the keys says how much. (The program itself also leaves "Runs in" out, and
/// options one by one. Then only a higher terminal helps, which no person of
/// the lab knows, so here both stay.)
fn fit(mut rows: Vec<String>, height: usize) -> Vec<String> {
    while rows.len() > height
        && let Some(empty) = rows.iter().rposition(String::is_empty)
    {
        rows.remove(empty);
    }
    if rows.len() > height && height > 2 {
        let over = rows.len() + 1 - height;
        rows.drain(..over);
        let lines = if over == 1 { "line" } else { "lines" };
        let keys = rows.len() - 1;
        rows.insert(keys, format!("{DIM} ↑ {over} more {lines}{OFF}"));
    }
    rows
}

/// The rows of one transcript line, hanging under its bullet.
pub(crate) fn transcript(line: &str, cols: usize) -> Vec<String> {
    let text = plain(line);
    let lead = text.chars().take_while(|c| *c == ' ').count();
    let mark = text[lead..].chars().next();
    let hang = match mark {
        Some('⎿') => lead + 3,
        Some('●' | '•' | '◆' | '❯' | '›') => lead + 2,
        _ => lead,
    };
    wrap(line, cols, hang)
}

/// `1m 12s`, as the programs count.
fn time(seconds: u64) -> String {
    match seconds / 60 {
        0 => format!("{seconds}s"),
        minutes => format!("{minutes}m {}s", seconds % 60),
    }
}

/// The input line: a mark, then what was typed, with the cursor behind it.
fn input(
    rows: &mut Vec<String>,
    mark: &str,
    typed: &str,
    empty: &str,
    cols: usize,
) -> (usize, usize) {
    let first = rows.len();
    if typed.is_empty() {
        rows.push(format!("{mark} {DIM}{empty}{OFF}"));
        return (first, columns(mark) + 1);
    }
    let lead = columns(mark) + 1;
    for line in typed.split('\n') {
        for row in wrap(line, cols.saturating_sub(lead + 1), 0) {
            let mark = if rows.len() == first {
                mark.to_owned()
            } else {
                " ".repeat(lead - 1)
            };
            rows.push(format!("{mark} {row}"));
        }
    }
    let last = rows.len() - 1;
    (last, columns(&rows[last]))
}

impl Face<'_> {
    pub(crate) fn block(&self) -> Block {
        match self.app {
            "" => self.shell(),
            "codex" => self.codex(),
            "gemini" => self.gemini(),
            "cli" => self.line(),
            _ => self.claude(),
        }
    }

    /// The options, each on rows of its own under `pick`.
    fn options(&self, rows: &mut Vec<String>, pick: &str, lead: usize, cols: usize) {
        let Some(question) = self.question else {
            return;
        };
        for (index, option) in question.options.iter().enumerate() {
            let here = index == self.picked;
            let mark = if here {
                pick.to_owned()
            } else {
                " ".repeat(columns(pick))
            };
            let color = if here { "\x1b[36m" } else { "" };
            let text = format!("{}. {option}", index + 1);
            let left = lead + columns(pick) + 1;
            for (at, part) in wrap(&text, cols.saturating_sub(left), 3)
                .into_iter()
                .enumerate()
            {
                let mark = if at == 0 {
                    mark.clone()
                } else {
                    " ".repeat(columns(pick))
                };
                rows.push(format!("{}{color}{mark} {part}{OFF}", " ".repeat(lead)));
            }
            if let Some(note) = question.notes.get(index).filter(|n| !n.is_empty()) {
                for part in wrap(note, cols.saturating_sub(left + 3), 0) {
                    rows.push(format!("{}{DIM}{part}{OFF}", " ".repeat(left + 3)));
                }
            }
        }
    }

    fn claude(&self) -> Block {
        let rule = |color: &str| format!("{color}{}{OFF}", "─".repeat(self.cols));
        let mut rows = Vec::new();
        if let Some(question) = self.question.filter(|q| !q.options.is_empty()) {
            rows.push(rule("\x1b[34m"));
            let mut inside = false;
            let command = |line: &String| plain(line) == "Bash command";
            let command = question.screen.first().is_some_and(command);
            let mut left = Vec::new();
            for line in &question.screen {
                if line == EDGE {
                    // Several rows get a line at their left.
                    let bar = if left.len() > 1 { "│ " } else { "" };
                    rows.extend(left.drain(..).map(|row| format!(" {DIM}{bar}{OFF}{row}")));
                    rows.push(format!("{DIM}{}{OFF}", EDGE.repeat(self.cols)));
                    inside = !inside;
                } else if inside && command {
                    left.extend(wrap(line, self.cols.saturating_sub(4), 1));
                } else {
                    let lead = 1 + line.chars().take_while(|c| *c == ' ').count();
                    rows.extend(wrap(&format!(" {line}"), self.cols, lead));
                }
            }
            let asks = question.kind == "question";
            self.options(&mut rows, "❯", 1 + usize::from(asks), self.cols);
            rows.push(String::new());
            let foot = if asks {
                "  ↑/↓ to navigate · enter to select · esc to cancel"
            } else {
                " tab to amend · esc to cancel"
            };
            rows.push(format!("{DIM}{foot}{OFF}"));
            // `wrap` leaves the space it hangs by.
            for row in rows.iter_mut().filter(|row| row.trim().is_empty()) {
                row.clear();
            }
            return Block {
                rows: fit(rows, self.rows),
                cursor: None,
            };
        }
        rows.push(String::new());
        if self.phase == Phase::Working {
            let verb = ["Cogitating", "Simmering", "Percolating", "Brewing"];
            let verb = verb[self.folder.len() % verb.len()];
            let seconds = time(self.seconds);
            rows.push(format!(
                "\x1b[38;5;173m* {verb}…{OFF} {DIM}(esc to interrupt · {seconds}){OFF}"
            ));
            rows.push(String::new());
        }
        rows.push(rule(DIM));
        let cursor = input(&mut rows, "❯", self.typed, "", self.cols);
        rows.push(rule(DIM));
        rows.push(format!("{DIM}  ? for shortcuts{OFF}"));
        Block {
            rows,
            cursor: Some(cursor),
        }
    }

    fn codex(&self) -> Block {
        let mut rows = vec![String::new()];
        if let Some(question) = self.question.filter(|q| !q.options.is_empty()) {
            for line in &question.screen {
                let lead = 2 + line.chars().take_while(|c| *c == ' ').count();
                rows.extend(wrap(&format!("  {line}"), self.cols, lead));
            }
            rows.push(String::new());
            self.options(&mut rows, "›", 0, self.cols);
            rows.push(String::new());
            rows.push(format!(
                "{DIM}  Press enter to confirm or esc to cancel{OFF}"
            ));
            // What it does in a low terminal is not known.
            if rows.len() > self.rows {
                rows.retain(|row| !row.trim().is_empty());
            }
            return Block { rows, cursor: None };
        }
        if self.phase == Phase::Working {
            let seconds = time(self.seconds);
            rows.push(format!(
                "{BOLD}• Working{OFF} {DIM}({seconds} • esc to interrupt){OFF}"
            ));
            rows.push(String::new());
        }
        let cursor = input(
            &mut rows,
            "›",
            self.typed,
            "Ask Codex to do anything",
            self.cols,
        );
        rows.push(String::new());
        rows.push(format!("{DIM}  {}{OFF}", self.folder));
        Block {
            rows,
            cursor: Some(cursor),
        }
    }

    fn gemini(&self) -> Block {
        let inner = self.cols.saturating_sub(4);
        let edge = |left: &str, right: &str| {
            format!(
                "\x1b[34m{left}{}{right}{OFF}",
                "─".repeat(self.cols.saturating_sub(2))
            )
        };
        let boxed = |rows: Vec<String>| {
            let side = format!("\x1b[34m│{OFF}");
            let mut framed = vec![edge("╭", "╮")];
            for row in rows {
                let room = " ".repeat(inner.saturating_sub(columns(&row)));
                framed.push(format!("{side} {row}{room} {side}"));
            }
            framed.push(edge("╰", "╯"));
            framed
        };
        if let Some(question) = self.question.filter(|q| !q.options.is_empty()) {
            // The first line is cut, never wrapped; a box of its own holds
            // the command or the change.
            let mut rows = Vec::new();
            let mut inside = false;
            for (index, line) in question.screen.iter().enumerate() {
                let edge = "─".repeat(inner.saturating_sub(2));
                if line == EDGE {
                    let (left, right) = if inside {
                        ('╰', '╯')
                    } else {
                        ('╭', '╮')
                    };
                    rows.push(format!("{DIM}{left}{edge}{right}{OFF}"));
                    inside = !inside;
                } else if inside {
                    for row in wrap(line, inner.saturating_sub(4), 0) {
                        let room = " ".repeat(inner.saturating_sub(4 + columns(&row)));
                        rows.push(format!("{DIM}│{OFF} {row}{room} {DIM}│{OFF}"));
                    }
                } else if index == 0 {
                    rows.push(cut(line, inner));
                } else {
                    rows.extend(wrap(line, inner, 0));
                }
            }
            self.options(&mut rows, "●", 0, inner);
            // In a low terminal the start of the box goes, never its head.
            let height = self.rows.saturating_sub(2);
            if rows.len() > height {
                rows.retain(|row| !row.trim().is_empty());
            }
            let over = rows.len().saturating_sub(height);
            let end = rows.iter().position(|row| plain(row).starts_with('╰'));
            if over > 0 && end.is_some_and(|end| end > over + 2) {
                rows.drain(2..3 + over);
                let hidden = format!("... {} hidden (Ctrl+O) ...", over + 1);
                let room = " ".repeat(inner.saturating_sub(4 + hidden.len()));
                rows.insert(2, format!("{DIM}│ {hidden}{room} │{OFF}"));
            }
            return Block {
                rows: boxed(rows),
                cursor: None,
            };
        }
        let mut rows = vec![String::new()];
        if self.phase == Phase::Working {
            let seconds = time(self.seconds);
            rows.push(format!(
                "\x1b[35m⠏{OFF} Working on it {DIM}(esc to cancel, {seconds}){OFF}"
            ));
        }
        let mut line = Vec::new();
        let (row, column) = input(
            &mut line,
            "\x1b[35m>\x1b[0m",
            self.typed,
            "  Type your message",
            inner,
        );
        let cursor = (rows.len() + 1 + row, column + 2);
        rows.extend(boxed(line));
        rows.push(format!("{DIM} {}{OFF}", self.folder));
        Block {
            rows,
            cursor: Some(cursor),
        }
    }

    /// A plain program that asks on a line of its own.
    fn line(&self) -> Block {
        let mut rows = Vec::new();
        let cursor = input(&mut rows, "›", self.typed, "", self.cols);
        Block {
            rows,
            cursor: Some(cursor),
        }
    }

    fn shell(&self) -> Block {
        let mut rows = Vec::new();
        let prompt = format!("\x1b[34m{}{OFF} \x1b[32m❯{OFF}", self.folder);
        let cursor = input(&mut rows, &prompt, self.typed, "", self.cols);
        Block {
            rows,
            cursor: Some(cursor),
        }
    }
}
