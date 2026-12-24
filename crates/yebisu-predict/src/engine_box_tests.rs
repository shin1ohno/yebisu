//! Hand-made boxes: they find bugs, they are never a score
//! (docs/typing-lab.md).
use crate::{Cell, Cursor, Engine, Hint, Key, Mods, Named, Screen, Style};
use std::time::Duration;
use unicode_width::UnicodeWidthChar;

const COLS: u16 = 40;
const ROWS: u16 = 30;

/// Rows from row `top` of the screen on; `«` and `»` switch faint text on
/// and off, `|` marks the caret, `=` alone stands for a rule.
struct Page {
    cells: Vec<(String, Style, bool)>,
    cursor: Cursor,
}

impl Page {
    /// `painted`: the program hides the cursor and draws its caret.
    fn new(top: usize, rows: &[&str], painted: bool) -> Self {
        let blank = || (" ".to_owned(), Style::default(), false);
        let (cols, all) = (usize::from(COLS), usize::from(ROWS));
        let mut cells: Vec<_> = (0..cols * all).map(|_| blank()).collect();
        let mut caret = (0, 0);
        for (y, row) in rows.iter().enumerate() {
            let y = top + y;
            let rule = "─".repeat(cols);
            let row = if *row == "=" { rule.as_str() } else { *row };
            let (mut x, mut style) = (0, Style::default());
            for c in row.chars() {
                match c {
                    '«' => style.modifier = Style::DIM,
                    '»' => style.modifier = 0,
                    '|' => caret = (x, y),
                    _ => {
                        // Claude Code puts a no-break space behind its mark.
                        let c = if painted && x == 1 && c == ' ' {
                            '\u{a0}'
                        } else {
                            c
                        };
                        if let Some(cell) = cells.get_mut(y * cols + x) {
                            *cell = (c.to_string(), style, false);
                        }
                        x += 1;
                        if c.width() == Some(2) {
                            if let Some(cell) = cells.get_mut(y * cols + x) {
                                *cell = (String::new(), style, true);
                            }
                            x += 1;
                        }
                    }
                }
            }
        }
        if painted && let Some(cell) = cells.get_mut(caret.1 * cols + caret.0) {
            cell.1 = Style {
                modifier: Style::REVERSED,
                ..Style::default()
            };
        }
        let small = |n: usize| u16::try_from(n).unwrap_or(0);
        Self {
            cells,
            cursor: Cursor {
                x: small(caret.0),
                y: small(caret.1),
                visible: !painted,
                shape: 0,
            },
        }
    }

    fn row(&self, y: u16) -> String {
        let cols = usize::from(COLS);
        let row = self.cells.iter().skip(usize::from(y) * cols).take(cols);
        let text: String = row.map(|cell| cell.0.as_str()).collect();
        text.replace('\u{a0}', " ").trim_end().to_owned()
    }
}

impl Screen for Page {
    fn size(&self) -> (u16, u16) {
        (COLS, ROWS)
    }
    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let at = usize::from(y) * usize::from(COLS) + usize::from(x);
        self.cells.get(at).map(|(symbol, style, spacer)| Cell {
            symbol,
            style: *style,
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
    page: Page,
    painted: bool,
}

impl Desk {
    fn new(painted: bool) -> Self {
        Self {
            engine: Engine::new(),
            now: Duration::from_secs(1),
            page: Page::new(0, &[], painted),
            painted,
        }
    }
    fn show(&mut self, top: usize, rows: &[&str]) -> &mut Self {
        self.show_in(50, top, rows)
    }
    fn show_in(&mut self, ms: u64, top: usize, rows: &[&str]) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self.page = Page::new(top, rows, self.painted);
        self.engine.tick(self.now);
        assert!(
            self.engine
                .frame(self.now, &self.page, Hint::default())
                .is_ok()
        );
        self
    }
    fn wait(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self.engine.tick(self.now);
        self
    }
    fn text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.engine.key(self.now, &Key::Text(c.to_string()));
        }
        self
    }
    fn press(&mut self, name: Named) -> &mut Self {
        self.with(name, Mods::NONE)
    }
    fn with(&mut self, name: Named, mods: Mods) -> &mut Self {
        self.engine.key(self.now, &Key::Named(name, mods));
        self
    }
    /// The rows from `top` on as the user sees them, and the caret.
    fn seen(&self, top: u16, count: u16) -> (Vec<String>, Option<(u16, u16)>) {
        let mut page = Page {
            cells: self.page.cells.clone(),
            cursor: self.page.cursor,
        };
        let overlay = self.engine.overlay();
        for cell in overlay.iter().flat_map(|overlay| &overlay.cells) {
            let at = usize::from(cell.y) * usize::from(COLS) + usize::from(cell.x);
            if let Some(slot) = page.cells.get_mut(at) {
                slot.0.clone_from(&cell.symbol);
            }
            if cell.width == 2
                && let Some(slot) = page.cells.get_mut(at + 1)
            {
                slot.0.clear();
            }
        }
        let rows = (top..top + count).map(|y| page.row(y)).collect();
        (rows, overlay.and_then(|overlay| overlay.caret))
    }
    fn silent(&self) -> bool {
        self.engine.overlay().is_none()
    }
}

fn rule() -> String {
    "─".repeat(usize::from(COLS))
}

const NOTE: &str = "  «⏸ manual mode on · ? for shortcuts»";

fn claude() -> Desk {
    let mut desk = Desk::new(true);
    desk.show(26, &["=", "❯ |", "=", NOTE]);
    desk
}

#[test]
fn the_first_letter_in_a_box_shows_without_a_proof() {
    let mut desk = claude();
    desk.text("he");
    assert_eq!(desk.seen(27, 1), (vec!["❯ he".into()], Some((4, 27))));
}

const WORDS: &str = "the quick brown fox jumps over the l";

#[test]
fn a_box_on_the_bottom_grows_up_with_its_rule() {
    let mut desk = claude();
    desk.text(WORDS).text("azy");
    let (rows, caret) = desk.seen(25, 4);
    assert_eq!(
        rows,
        [
            rule(),
            "❯ the quick brown fox jumps over the".into(),
            "  lazy".into(),
            rule()
        ]
    );
    assert_eq!(caret, Some((6, 27)));
    // The server draws the same: nothing is left to guess, nothing repaired.
    desk.show(
        25,
        &[
            "=",
            "❯ the quick brown fox jumps over the",
            "  lazy|",
            "=",
            NOTE,
        ],
    );
    assert!(desk.silent());
    assert_eq!(desk.engine.counters().repaired, 0);
}

#[test]
fn a_shrinking_box_is_drawn_only_when_what_it_uncovers_is_known() {
    let long = "❯ the quick brown fox jumps over the";
    // Found with two rows: what is above it was never seen to move.
    let mut desk = Desk::new(true);
    desk.show(24, &["note", "=", long, "  la|", "=", NOTE])
        .press(Named::Backspace);
    assert!(desk.silent());
    // Seen growing with the note above it moving along.
    let mut desk = Desk::new(true);
    desk.show(
        25,
        &[
            "note",
            "=",
            "❯ the quick brown fox jumps over the l|",
            "=",
            NOTE,
        ],
    );
    desk.text("a")
        .show(24, &["note", "=", long, "  la|", "=", NOTE]);
    desk.press(Named::Backspace);
    let (rows, caret) = desk.seen(25, 4);
    assert_eq!(rows, ["note".into(), rule(), format!("{long} l"), rule()]);
    assert_eq!(caret, Some((38, 27)));
}

#[test]
fn a_box_with_room_below_grows_down() {
    let mut desk = Desk::new(true);
    desk.show(4, &["text", "=", "❯ |", "=", "  «? for shortcuts»"]);
    desk.text(WORDS).text("a");
    let (rows, caret) = desk.seen(5, 4);
    assert_eq!(
        rows,
        [
            rule(),
            "❯ the quick brown fox jumps over the".into(),
            "  la".into(),
            rule()
        ]
    );
    assert_eq!(caret, Some((4, 7)));
}

const SESSION: &str = "  «model · ~/demo»";

fn codex() -> Desk {
    let mut desk = Desk::new(false);
    desk.show(
        24,
        &[
            "",
            "",
            "› |«Ask Codex to do anything»",
            "",
            SESSION,
            "  «? for shortcuts»",
        ],
    );
    desk
}

#[test]
fn a_placeholder_goes_with_the_first_letter() {
    let mut desk = codex();
    // Even with the placeholder's own first letter.
    desk.text("A");
    assert_eq!(desk.seen(26, 1), (vec!["› A".into()], Some((3, 26))));
    desk.show(24, &["", "", "› A|", "", SESSION]).text("b");
    assert_eq!(desk.seen(26, 1), (vec!["› Ab".into()], Some((4, 26))));
}

#[test]
fn a_codex_box_opens_a_row_when_one_is_full() {
    let mut desk = codex();
    let full = "aaaaaaaaaa bbbbbbbbbb cccccccccc dddd";
    desk.text(full);
    let (rows, caret) = desk.seen(24, 4);
    assert_eq!(
        rows,
        [
            String::new(),
            format!("› {full}"),
            String::new(),
            String::new()
        ]
    );
    assert_eq!(caret, Some((2, 26)));
    desk.text("e");
    let (rows, caret) = desk.seen(25, 3);
    assert_eq!(rows, ["› aaaaaaaaaa bbbbbbbbbb cccccccccc", "  dddde", ""]);
    assert_eq!(caret, Some((7, 26)));
}

#[test]
fn a_bang_in_an_empty_box_changes_only_its_mark() {
    let mut desk = claude();
    desk.text("!ls");
    assert_eq!(desk.seen(27, 1), (vec!["! ls".into()], Some((4, 27))));
    desk.show(26, &["=", "! |", "=", "  ! for shell mode"]);
    assert_eq!(desk.seen(27, 1), (vec!["! ls".into()], Some((4, 27))));
    desk.show(26, &["=", "! ls|", "=", "  ! for shell mode"]);
    for _ in 0..3 {
        desk.press(Named::Backspace);
    }
    assert_eq!(desk.seen(27, 1), (vec!["❯".into()], Some((2, 27))));
}

/// `?` opens a panel that moves the box: what follows has no known place.
#[test]
fn a_question_mark_in_an_empty_box_is_left_to_the_program() {
    let mut desk = claude();
    desk.text("?a");
    assert!(desk.silent());
}

#[test]
fn vim_commands_are_not_text() {
    let mut desk = Desk::new(true);
    desk.show(26, &["=", "❯ |", "=", "  -- INSERT --"])
        .text("a");
    assert_eq!(desk.seen(27, 1).0, ["❯ a"]);
    desk.show(26, &["=", "❯ a|", "=", "  -- INSERT --"])
        .press(Named::Esc);
    desk.show(26, &["=", "❯ |a", "=", NOTE]).text("x");
    assert!(desk.silent());
}

/// A frame may be any program's, one that asks for a secret too.
#[test]
fn a_frame_has_to_echo_first() {
    let side = |text: &str| {
        format!(
            "│ > {text}{}│",
            " ".repeat(36 - text.replace('|', "").len() - 1)
        )
    };
    let (top, bottom) = (
        format!("╭{}╮", "─".repeat(38)),
        format!("╰{}╯", "─".repeat(38)),
    );
    let mut desk = Desk::new(true);
    desk.show(10, &[&top, &side("|"), &bottom]).text("ab");
    assert!(desk.silent());
    desk.show(10, &[&top, &side("ab|"), &bottom]).text("c");
    assert_eq!(desk.seen(11, 1).0, [side("abc")]);
}

/// After a submit the box is empty but for what was typed since.
#[test]
fn text_typed_behind_a_submit_shows_once_the_box_is_empty() {
    let mut desk = claude();
    desk.text("hi").show(26, &["=", "❯ hi|", "=", NOTE]);
    desk.press(Named::Enter).text("ok");
    desk.show(24, &["❯ hi", "", "=", "❯ |", "=", NOTE]);
    assert_eq!(desk.seen(27, 1), (vec!["❯ ok".into()], Some((4, 27))));
}

/// Home at a row's start brings no new screen: no guess failed.
#[test]
fn a_key_without_an_effect_is_not_a_failure() {
    let mut desk = claude();
    desk.text("a").show(26, &["=", "❯ a|", "=", NOTE]);
    desk.press(Named::Home).show(26, &["=", "❯ |a", "=", NOTE]);
    desk.press(Named::Home)
        .wait(3000)
        .show(26, &["=", "❯ |a", "=", NOTE]);
    desk.wait(3000).press(Named::End);
    assert_eq!(
        desk.engine.overlay().and_then(|overlay| overlay.caret),
        Some((3, 27))
    );
    assert_eq!(desk.engine.counters().repaired, 0);
}

/// A shell whose prompt looks like Codex's mark has no lines below it.
#[test]
fn a_shell_prompt_is_no_box() {
    let mut desk = Desk::new(false);
    desk.show(4, &["", "› |"]).text("ls");
    assert!(desk.silent());
}

/// Typed at a shell before the agent's box came up: it could have been meant
/// for a question that shows nothing.
#[test]
fn keys_sent_before_the_box_was_in_sight_stay_hidden() {
    let mut desk = Desk::new(true);
    desk.show(4, &["$ claude"]).text("hunter2");
    assert!(desk.silent());
    desk.show(26, &["=", "❯ |", "=", NOTE]);
    assert!(desk.silent());
    desk.show(26, &["=", "❯ hun|", "=", NOTE]);
    assert!(desk.silent());
    desk.show(26, &["=", "❯ hunter2|", "=", NOTE]).text("x");
    assert_eq!(desk.seen(27, 1).0, ["❯ hunter2x"]);
}

/// The same when a dialog without the box stood in between.
#[test]
fn keys_sent_while_the_box_was_covered_stay_hidden() {
    let mut desk = claude();
    desk.text("a").show(26, &["=", "❯ a|", "=", NOTE]);
    desk.show(
        20,
        &["=", " Enter the token", "", " |", "", " esc to cancel"],
    )
    .text("secret");
    assert!(desk.silent());
    desk.show(26, &["=", "❯ a|", "=", NOTE]);
    assert!(desk.silent());
}

/// A key from the history is not guessed, but its text is taken up at once.
#[test]
fn a_recalled_message_can_be_typed_on() {
    let mut desk = claude();
    desk.text("a").show(26, &["=", "❯ a|", "=", NOTE]);
    desk.press(Named::Up).wait(40).text("b");
    assert!(desk.silent());
    // Too early for the letter to have come back: only the first key has.
    desk.show_in(10, 26, &["=", "❯ an older message|", "=", NOTE]);
    assert_eq!(desk.seen(27, 1).0, ["❯ an older messageb"]);
}

#[test]
fn esc_leaves_the_text_and_a_second_one_is_not_guessed() {
    let mut desk = claude();
    desk.text("/mo").press(Named::Esc).text("d");
    assert_eq!(desk.seen(27, 1).0, ["❯ /mod"]);
    desk.show(26, &["=", "❯ /mod|", "=", NOTE]);
    desk.press(Named::Esc).press(Named::Esc).text("x");
    assert_eq!(desk.seen(27, 1).0, ["❯ /mod"]);
}
