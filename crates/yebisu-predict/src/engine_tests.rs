//! Hand-made screens: they find bugs, they are never a score
//! (docs/typing-lab.md).
use super::*;
use crate::{Cell, Cursor, Mods, Named};
use unicode_width::UnicodeWidthChar;

const COLS: u16 = 40;
const ROWS: u16 = 6;

/// A screen written as text rows; `|` marks nothing, the cursor is given.
#[derive(Clone)]
struct Page {
    cells: Vec<(String, bool)>,
    cursor: Cursor,
}

impl Page {
    fn new(rows: &[&str], x: u16, y: u16) -> Self {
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
        Self {
            cells,
            cursor: Cursor {
                x,
                y,
                visible: true,
                shape: 0,
            },
        }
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

struct Desk {
    engine: Engine,
    now: Duration,
}

impl Desk {
    fn new() -> Self {
        Self {
            engine: Engine::new(),
            now: Duration::ZERO,
        }
    }
    fn wait(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self.engine.tick(self.now);
        self
    }
    fn show(&mut self, rows: &[&str], x: u16, y: u16) -> &mut Self {
        let page = Page::new(rows, x, y);
        let shown = self.engine.frame(self.now, &page, Hint::default());
        assert!(shown.is_ok());
        self
    }
    fn text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.engine.key(self.now, &Key::Text(c.to_string()));
        }
        self
    }
    fn press(&mut self, named: Named) -> &mut Self {
        self.engine.key(self.now, &Key::Named(named, Mods::NONE));
        self
    }
    /// The guessed characters in order, and the caret.
    fn guess(&self) -> (String, Option<(u16, u16)>) {
        self.engine.overlay().map_or_else(
            || (String::new(), None),
            |overlay| {
                let text = overlay.cells.iter().map(|cell| cell.symbol.as_str());
                (text.collect(), overlay.caret)
            },
        )
    }
    fn drawn(&self) -> String {
        self.guess().0
    }
}

/// A desk whose shell prompt `$ ` was seen echoing once.
fn at_known_prompt() -> Desk {
    let mut desk = Desk::new();
    desk.show(&["$ "], 2, 0).wait(100).text("x");
    assert_eq!(desk.drawn(), "", "nothing before the first echo");
    desk.wait(50).show(&["$ x"], 3, 0);
    desk.press(Named::Enter).wait(50);
    desk.show(&["$ x", "$ "], 2, 1);
    desk.wait(300);
    // `x` is one of those that never ask.
    desk.engine.front.asked = false;
    desk.engine.rejudge();
    desk
}

#[test]
fn typing_shows_at_once_at_a_known_prompt() {
    let mut desk = at_known_prompt();
    desk.text("ls");
    assert_eq!(desk.guess(), ("ls".into(), Some((4, 1))));
    desk.wait(50).show(&["$ x", "$ l"], 3, 1);
    assert_eq!(desk.guess(), ("s".into(), Some((4, 1))));
    desk.wait(5).show(&["$ x", "$ ls"], 4, 1);
    assert_eq!(desk.guess(), (String::new(), None));
    assert_eq!(desk.engine.counters().repaired, 0);
}

#[test]
fn backspace_blanks_the_cell_before_the_answer() {
    let mut desk = at_known_prompt();
    desk.text("ab").wait(50).show(&["$ x", "$ ab"], 4, 1);
    desk.press(Named::Backspace);
    assert_eq!(desk.guess(), (" ".into(), Some((3, 1))));
    desk.wait(50).show(&["$ x", "$ a"], 3, 1);
    assert_eq!(desk.guess(), (String::new(), None));
}

#[test]
fn a_backspace_never_eats_the_prompt() {
    let mut desk = at_known_prompt();
    desk.press(Named::Backspace);
    assert_eq!(desk.guess(), (String::new(), None));
}

#[test]
fn a_commit_of_wide_characters_takes_two_columns_each() {
    let mut desk = at_known_prompt();
    desk.engine.key(desk.now, &Key::Text("日本語".to_owned()));
    assert_eq!(desk.guess(), ("日本語".into(), Some((8, 1))));
    desk.wait(50).show(&["$ x", "$ 日本語"], 8, 1);
    assert_eq!(desk.guess(), (String::new(), None));
}

#[test]
fn a_password_prompt_shows_nothing() {
    let mut desk = at_known_prompt();
    desk.text("sudo ls").press(Named::Enter).wait(50);
    desk.show(&["$ x", "$ sudo ls", "Password: "], 10, 2);
    for c in "hunter2".chars() {
        desk.text(&c.to_string());
        assert_eq!(desk.drawn(), "");
        desk.wait(120);
        assert_eq!(desk.drawn(), "");
    }
    assert_eq!(desk.engine.counters().repaired, 0);
}

/// goatty-dev/goatty#203: the late echo of the command's own letters must
/// not prove that the password typed ahead is echoed.
#[test]
fn a_password_typed_ahead_of_its_prompt_shows_nothing() {
    let mut desk = at_known_prompt();
    desk.text("sudo ls").press(Named::Enter).text("sudols");
    let command = desk.drawn();
    assert_eq!(command, "sudo ls", "the command itself is a safe guess");
    desk.wait(45);
    for (count, line) in ["$ s", "$ su", "$ sud", "$ sudo", "$ sudo ls"]
        .iter()
        .enumerate()
    {
        desk.wait(8);
        let x = u16::try_from(line.len()).unwrap_or(0);
        desk.show(&["$ x", line], x, 1);
        let rest = "sudo ls".get(line.len() - 2..).unwrap_or("");
        assert_eq!(desk.drawn(), rest, "after {count}");
    }
    desk.wait(20);
    desk.show(&["$ x", "$ sudo ls", "[sudo] password for me: "], 24, 2);
    assert_eq!(desk.drawn(), "");
    desk.wait(400).text("s");
    assert_eq!(desk.drawn(), "");
}

#[test]
fn a_prompt_like_a_shell_is_not_trusted_while_its_program_reads() {
    let mut desk = at_known_prompt();
    desk.text("read -s a").press(Named::Enter).wait(50);
    let page = Page::new(&["$ x", "$ read -s a", "$ "], 2, 2);
    let hint = Hint {
        bracketed_paste: Some(false),
        ..Hint::default()
    };
    assert!(desk.engine.frame(desk.now, &page, hint).is_ok());
    desk.text("q");
    assert_eq!(desk.drawn(), "");
}

#[test]
fn a_wrong_guess_goes_with_the_screen_that_disproves_it() {
    let mut desk = at_known_prompt();
    desk.text("a").wait(50).show(&["$ x", "$ b"], 3, 1);
    assert_eq!(desk.drawn(), "");
}

#[test]
fn a_stalled_network_keeps_what_was_typed() {
    let mut desk = at_known_prompt();
    desk.text("echo").wait(3000);
    assert_eq!(desk.drawn(), "echo");
    assert_eq!(
        desk.engine.waiting_since(),
        Some(desk.now - Duration::from_millis(3000))
    );
    desk.show(&["$ x", "$ echo"], 6, 1);
    assert_eq!(desk.drawn(), "");
}

#[test]
fn a_received_key_that_shows_nothing_is_withdrawn() {
    let mut desk = at_known_prompt();
    desk.text("a");
    let keys = desk.engine.counters().keys;
    desk.wait(50);
    desk.engine.received(desk.now, keys);
    desk.wait(400);
    assert_eq!(desk.drawn(), "");
}

#[test]
fn an_edit_inside_the_line_moves_its_tail() {
    let mut desk = at_known_prompt();
    desk.text("ac").wait(50).show(&["$ x", "$ ac"], 4, 1);
    desk.press(Named::Left)
        .wait(50)
        .show(&["$ x", "$ ac"], 3, 1);
    desk.text("b");
    assert_eq!(desk.guess(), ("bc".into(), Some((4, 1))));
}

#[test]
fn debug_output_never_contains_text() {
    let mut desk = at_known_prompt();
    desk.text("secretword");
    assert!(!desk.drawn().is_empty());
    let key = Key::Text("secretword".into());
    let paste = Key::Paste("secretword".into());
    let engine = &desk.engine;
    let all = format!(
        "{:?} {:?} {engine:?} {:#?} {:?}",
        engine.grid,
        engine.overlay(),
        engine.lock,
        (key, paste),
    );
    let chord = format!("{:?}", Key::Chord('\u{e9}', Mods::NONE));
    assert!(
        !all.contains("secret") && !chord.contains('\u{e9}'),
        "{all}"
    );
    let letters = |text: &str| text.matches("\"s\"").count() + text.matches("'s'").count();
    assert_eq!(letters(&all), 0, "{all}");
}

/// On the last row a submit scrolls the screen: the next prompt stands where
/// the submitted line stood.
#[test]
fn a_submit_on_the_last_row_is_not_drawn_on_the_next_prompt() {
    let mut desk = at_known_prompt();
    let last = ["a", "b", "c", "d", "e", "$ "];
    desk.press(Named::Enter)
        .wait(50)
        .show(&last, 2, 5)
        .wait(300);
    desk.text("ls").press(Named::Enter).wait(50);
    assert_eq!(desk.drawn(), "ls");
    desk.show(&["c", "d", "e", "$ ls", "out", "$ "], 2, 5);
    assert_eq!(desk.drawn(), "");
    desk.text("p");
    assert_eq!(desk.drawn(), "p");
}

/// Codex shows a commit one character at a time.
#[test]
fn a_commit_shown_piece_by_piece_stays_drawn() {
    let mut desk = at_known_prompt();
    desk.engine.key(desk.now, &Key::Text("今日は".to_owned()));
    desk.wait(50);
    for (line, x, rest) in [
        ("$ 今", 4, "日は"),
        ("$ 今日", 6, "は"),
        ("$ 今日は", 8, ""),
    ] {
        desk.show(&["$ x", line], x, 1);
        assert_eq!(desk.drawn(), rest);
    }
    let counters = desk.engine.counters();
    assert_eq!((counters.repaired, counters.keys), (0, 3));
}

/// Claude Code hides the cursor and paints the caret as a reversed cell.
#[test]
fn a_painted_caret_moves_with_the_guess() {
    const REVERSED: u16 = Style::REVERSED;
    #[derive(Clone)]
    struct Painted(Page);
    impl Screen for Painted {
        fn size(&self) -> (u16, u16) {
            self.0.size()
        }
        fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
            let mut cell = self.0.cell(x, y)?;
            if (x, y) == (self.0.cursor.x, self.0.cursor.y) {
                cell.style.modifier |= REVERSED;
            }
            Some(cell)
        }
        fn cursor(&self) -> Option<Cursor> {
            Some(Cursor {
                visible: false,
                ..self.0.cursor
            })
        }
    }
    let mut desk = Desk::new();
    let show = |desk: &mut Desk, text: &str, x: u16| {
        desk.now += Duration::from_millis(50);
        let page = Painted(Page::new(&["----", text, "----"], x, 1));
        assert!(desk.engine.frame(desk.now, &page, Hint::default()).is_ok());
    };
    show(&mut desk, "❯ ", 2);
    desk.text("a");
    show(&mut desk, "❯ a", 3);
    desk.text("b");
    let cells: Vec<_> = desk
        .engine
        .overlay()
        .into_iter()
        .flat_map(|overlay| &overlay.cells)
        .map(|cell| (cell.x, cell.symbol.clone(), cell.style.reversed()))
        .collect();
    assert_eq!(
        cells,
        [(3, "b".to_owned(), false), (4, " ".to_owned(), true)]
    );
}

/// The app sleeps until `deadline`: one that stays in the past would spin.
#[test]
fn a_tick_always_moves_the_deadline() {
    let hidden = |rows: &[&str]| {
        let mut page = Page::new(rows, 0, 0);
        page.cursor.visible = false;
        page
    };
    for lost_caret in [false, true] {
        let mut desk = at_known_prompt();
        desk.text("abc");
        if lost_caret {
            let page = hidden(&["menu", "one", "two"]);
            assert!(desk.engine.frame(desk.now, &page, Hint::default()).is_ok());
        }
        desk.engine.received(desk.now, desk.engine.counters().keys);
        for _ in 0..8 {
            let Some(due) = desk.engine.deadline() else {
                break;
            };
            desk.now = due.max(desk.now);
            desk.engine.tick(desk.now);
            assert!(desk.engine.deadline().is_none_or(|next| next > desk.now));
        }
        assert_eq!(desk.engine.deadline(), None);
        assert_eq!(desk.drawn(), "");
    }
}
