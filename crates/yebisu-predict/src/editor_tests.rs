//! Hand-made editor screens: they find bugs, they are never a score
//! (docs/typing-lab.md).
use super::{
    habits::{Habits, Kind},
    lay::{Wrap, slide, spans},
    text::Text,
};
use crate::{Cell, Cursor, Engine, Hint, Key, Mods, Named, Screen, Style, line::Glyph};
use std::time::Duration;
use unicode_width::UnicodeWidthChar;

pub(super) const COLS: u16 = 30;
const ROWS: u16 = 8;

/// A screen written as text rows; the last one is the row for commands.
pub(super) struct Page {
    cells: Vec<(String, bool)>,
    cursor: Cursor,
}

impl Page {
    pub(super) fn new(rows: &[&str], x: u16, y: u16) -> Self {
        let mut cells = Vec::new();
        for y in 0..usize::from(ROWS) {
            let mut row = Vec::new();
            for c in rows.get(y).copied().unwrap_or("").chars() {
                row.push((c.to_string(), false));
                if c.width() == Some(2) {
                    row.push((String::new(), true));
                }
            }
            row.resize(usize::from(COLS), (" ".to_owned(), false));
            cells.extend(row);
        }
        let cursor = Cursor {
            x,
            y,
            visible: true,
            shape: 0,
        };
        Self { cells, cursor }
    }
}

impl Screen for Page {
    fn size(&self) -> (u16, u16) {
        (COLS, ROWS)
    }
    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let at = usize::from(y) * usize::from(COLS) + usize::from(x);
        self.cells.get(at).map(|(symbol, spacer)| Cell {
            symbol,
            style: Style::default(),
            spacer: *spacer,
        })
    }
    fn cursor(&self) -> Option<Cursor> {
        Some(self.cursor)
    }
}

pub(super) struct Desk {
    pub(super) engine: Engine,
    pub(super) now: Duration,
    program: &'static str,
}

pub(super) const INSERT: &str = "-- INSERT --";

impl Desk {
    /// A shell, then the editor's first screen.
    pub(super) fn new(program: &'static str, rows: &[&str], x: u16, y: u16) -> Self {
        let mut desk = Self {
            engine: Engine::new(),
            now: Duration::ZERO,
            program: "bash",
        };
        let hint = Hint {
            program: Some("bash"),
            bracketed_paste: Some(true),
            alternate_screen: Some(false),
        };
        let shell = Page::new(&["$ "], 2, 0);
        assert!(desk.engine.frame(desk.now, &shell, hint).is_ok());
        desk.program = program;
        desk.wait(50).show(rows, x, y);
        desk
    }

    pub(super) fn wait(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        while let Some(due) = self.engine.deadline().filter(|due| *due <= self.now) {
            self.engine.tick(due);
            let next = self.engine.deadline();
            assert!(next.is_none_or(|next| next > due), "a tick must move on");
        }
        self
    }

    pub(super) fn show(&mut self, rows: &[&str], x: u16, y: u16) -> &mut Self {
        let hint = Hint {
            program: Some(self.program),
            bracketed_paste: Some(true),
            alternate_screen: Some(true),
        };
        let page = Page::new(rows, x, y);
        assert!(self.engine.frame(self.now, &page, hint).is_ok());
        self
    }

    pub(super) fn text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.engine.key(self.now, &Key::Text(c.to_string()));
        }
        self
    }

    pub(super) fn press(&mut self, named: Named) -> &mut Self {
        self.engine.key(self.now, &Key::Named(named, Mods::NONE));
        self
    }

    /// The guessed characters of one row, and the caret.
    pub(super) fn row(&self, y: u16) -> String {
        let mut row = vec![' '; usize::from(COLS)];
        for cell in self.engine.overlay().iter().flat_map(|guess| &guess.cells) {
            if cell.y == y
                && let Some(slot) = row.get_mut(usize::from(cell.x))
            {
                *slot = cell.symbol.chars().next().unwrap_or(' ');
            }
        }
        String::from_iter(row).trim_end().to_owned()
    }

    pub(super) fn caret(&self) -> Option<(u16, u16)> {
        self.engine.overlay().and_then(|overlay| overlay.caret)
    }

    pub(super) fn silent(&self) -> bool {
        self.engine.overlay().is_none_or(|overlay| {
            overlay
                .cells
                .iter()
                .all(|cell| cell.symbol.trim().is_empty())
        })
    }
}

pub(super) const FILE: [&str; 8] = ["one", "two", "three", "~", "~", "~", "~", ""];
const TYPING: [&str; 8] = ["one", "two", "three", "~", "~", "~", "~", INSERT];

pub(super) fn typing() -> Desk {
    let mut desk = Desk::new("vim", &FILE, 0, 0);
    desk.wait(300).text("i").wait(50).show(&TYPING, 0, 0);
    desk
}

#[test]
fn commands_are_never_drawn_as_letters() {
    let mut desk = Desk::new("vim", &FILE, 0, 0);
    desk.wait(300).text("jwyqz");
    assert!(desk.silent());
}

#[test]
fn typing_goes_on_before_the_mode_is_seen() {
    let mut desk = Desk::new("vim", &FILE, 0, 0);
    desk.wait(300).text("A").text("ly");
    assert_eq!(desk.row(0), "   ly");
    assert_eq!(desk.engine.waiting(), 3);
    assert_eq!(desk.caret(), Some((5, 0)));
}

#[test]
fn a_new_line_moves_the_rows_below() {
    let mut desk = typing();
    desk.wait(300).text("ab").press(Named::Enter).text("c");
    assert_eq!(desk.row(0), "ab");
    assert_eq!(desk.row(1), "cone");
    assert_eq!(desk.row(3), "three");
    assert_eq!(desk.caret(), Some((1, 1)));
    // The server's screens, one key each.
    desk.wait(20)
        .show(&["aone", "two", "three", "~", "~", "~", "~", INSERT], 1, 0);
    assert_eq!(desk.caret(), Some((1, 1)));
    desk.show(&["abone", "two", "three", "~", "~", "~", "~", INSERT], 2, 0);
    desk.show(&["ab", "one", "two", "three", "~", "~", "~", INSERT], 0, 1);
    assert_eq!(desk.row(1), "cone");
    desk.show(&["ab", "cone", "two", "three", "~", "~", "~", INSERT], 1, 1);
    assert!(
        desk.engine
            .overlay()
            .is_none_or(|guess| guess.cells.is_empty())
    );
    assert_eq!(desk.engine.counters().repaired, 0);
}

#[test]
fn escape_ends_typing_at_once() {
    let mut desk = typing();
    desk.wait(300).text("ab").press(Named::Esc).text("ux");
    assert_eq!(desk.row(0), "abone");
    assert_eq!(desk.caret(), Some((1, 0)));
}

#[test]
fn a_command_is_typed_on_the_last_row() {
    let mut desk = Desk::new("vim", &FILE, 0, 0);
    desk.wait(300).text("u:wq");
    assert_eq!(desk.row(ROWS - 1), ":wq");
    assert_eq!(desk.caret(), Some((3, ROWS - 1)));
}

#[test]
fn what_a_command_asks_for_stays_hidden() {
    // `:X` asks for a key on the last row and shows nothing.
    let mut desk = typing();
    desk.press(Named::Esc).wait(50).show(&FILE, 0, 0);
    desk.wait(300).text(":X").press(Named::Enter);
    let asking = [
        "one",
        "two",
        "three",
        "~",
        "~",
        "~",
        "~",
        "Enter encryption key: ",
    ];
    desk.text("ise").wait(50).show(&asking, 22, 7);
    desk.wait(300).text("cret").wait(400).text("ia");
    assert!(desk.silent());
}

#[test]
fn an_indent_is_learned_once() {
    let code = ["    a", "~", "~", "~", "~", "~", "~", INSERT];
    let mut desk = Desk::new("vim", &["    a", "~", "~", "~", "~", "~", "~", ""], 4, 0);
    desk.wait(300).text("A").wait(50).show(&code, 5, 0);
    desk.wait(300).press(Named::Enter);
    assert_eq!(desk.caret(), None, "not known yet");
    desk.wait(50)
        .show(&["    a", "", "~", "~", "~", "~", "~", INSERT], 4, 1);
    desk.wait(300).text("b").press(Named::Enter);
    assert_eq!(desk.row(1), "    b");
    assert_eq!(desk.caret(), Some((4, 2)));
}

#[test]
fn erased_text_that_stays_is_learned() {
    let mut desk = Desk::new("vim", &["", "~", "~", "~", "~", "~", "~", ""], 0, 0);
    let row = |text: &'static str| [text, "~", "~", "~", "~", "~", "~", ""];
    desk.wait(300).text("i").text("abc");
    desk.wait(50).show(&row("abc"), 3, 0);
    desk.wait(300).press(Named::Backspace);
    assert_eq!(desk.caret(), None, "not known yet");
    desk.wait(50).show(&row("abc"), 2, 0);
    desk.wait(300).press(Named::Backspace);
    assert_eq!(desk.caret(), Some((1, 0)));
    assert_eq!(desk.row(0), "");
    desk.text("x");
    assert_eq!(desk.row(0), " x");
}

#[test]
fn nano_types_at_once() {
    let rows = [
        "  GNU nano 7.2   a",
        "one",
        "",
        "",
        "",
        "",
        "^G Help",
        "^X Exit",
    ];
    let mut desk = Desk::new("nano", &rows, 0, 1);
    desk.wait(300).text("ab").press(Named::Enter);
    assert_eq!(desk.row(1), "ab");
    assert_eq!(desk.row(2), "one");
    assert_eq!(desk.caret(), Some((0, 2)));
}

#[test]
fn a_shell_after_the_editor_is_not_typed_into() {
    let mut desk = typing();
    desk.press(Named::Esc).wait(50).show(&FILE, 0, 0);
    desk.text(":q").press(Named::Enter).text("ils");
    assert!(desk.row(ROWS - 1).is_empty() || desk.row(ROWS - 1).starts_with(":q"));
    for y in 0..ROWS - 1 {
        assert_eq!(desk.row(y), "");
    }
}

#[test]
fn a_caret_that_shows_the_partner_is_no_new_place() {
    // vim's `showmatch`: the caret stands on the opening bracket for half a
    // second, then it comes back; escape leaves it on the closing one.
    let row = |text: &'static str| [text, "~", "~", "~", "~", "~", "~", INSERT];
    let mut desk = Desk::new("vim", &["", "~", "~", "~", "~", "~", "~", ""], 0, 0);
    desk.wait(300).text("if(a");
    desk.wait(50).show(&row("f(a"), 3, 0);
    desk.wait(300).text(")");
    desk.wait(50).show(&row("f(a)"), 1, 0);
    assert!(desk.silent());
    desk.wait(500).show(&row("f(a)"), 4, 0);
    desk.press(Named::Esc).wait(50);
    desk.show(&["f(a)", "~", "~", "~", "~", "~", "~", ""], 3, 0);
    desk.wait(300);
    assert!(desk.silent());
    assert_eq!(desk.engine.counters().repaired, 0);
}

#[test]
fn an_o_behind_an_escape_waits_for_the_next_key() {
    let mut desk = typing();
    desk.wait(300).text("a").wait(50);
    let row = |text: &'static str| [text, "two", "three", "~", "~", "~", "~", INSERT];
    desk.show(&row("aone"), 1, 0);
    desk.wait(300).press(Named::Esc).text("O");
    assert!(desk.silent(), "it may be the start of an arrow key");
    desk.text("b");
    assert_eq!(desk.row(0), "b");
    assert_eq!(desk.row(1), "aone");
    // vim shows it as a letter until it knows better.
    desk.wait(50).show(&row("aOone"), 2, 0);
    assert_eq!(desk.row(0), "b");
}

#[test]
fn brackets_that_come_in_pairs_are_learned() {
    let row = |text: &'static str| [text, "~", "~", "~", "~", "~", "~", INSERT];
    let mut desk = Desk::new("vim", &["", "~", "~", "~", "~", "~", "~", ""], 0, 0);
    desk.wait(300).text("i(").wait(50).show(&row("()"), 1, 0);
    desk.wait(300).text("[");
    assert_eq!(desk.row(0), " [])");
    assert_eq!(desk.caret(), Some((2, 0)));
}

#[test]
fn a_window_that_does_not_wrap_slides() {
    let full = "123456789012345678901234567890";
    let rows = [full, "", "~", "~", "~", "~", "~", INSERT];
    let mut desk = Desk::new("vim", &[full, "", "~", "~", "~", "~", "~", ""], 0, 1);
    // Nothing goes on in the empty line, so the long one does not wrap.
    desk.wait(300).text("i").wait(50).show(&rows, 0, 1);
    desk.wait(300).text("x").press(Named::Enter);
    assert_eq!(desk.row(1), "x");
    assert_eq!(desk.caret(), Some((0, 2)));
}

fn line(text: &str) -> Text {
    Text::of(
        text.chars()
            .map(|c| Glyph::new(&c.to_string(), Style::default(), false))
            .collect(),
    )
}

fn rows(text: &str, width: u16, wrap: Wrap) -> Vec<String> {
    let line = line(text);
    spans(&line, width, wrap)
        .iter()
        .map(|span| line.as_string(span.to).chars().skip(span.from).collect())
        .collect()
}

#[test]
fn long_lines_go_on_by_letter_or_by_word() {
    assert_eq!(rows("abc defg", 6, Wrap::Char), ["abc de", "fg"]);
    let word = Wrap::Word { indent: false };
    assert_eq!(rows("abc defg", 6, word), ["abc ", "defg"]);
    // The blank after a word has to fit too.
    assert_eq!(rows("ab cde f", 6, word), ["ab ", "cde f"]);
    assert_eq!(rows("ab cd f", 6, word), ["ab cd ", "f"]);
    assert_eq!(rows("日本語", 5, Wrap::Char), ["日本", "語"]);
}

#[test]
fn a_row_slides_by_pages() {
    assert_eq!(slide(77, 80), 0);
    assert_eq!(slide(78, 80), 72);
    assert_eq!(slide(70, 72), 64);
}

#[test]
fn a_margin_is_narrowed_from_both_sides() {
    let mut habits = Habits::new(Kind::Vim);
    habits.moved(4, true);
    habits.moved(9, false);
    assert_eq!(habits.margin, (5, 9));
}
