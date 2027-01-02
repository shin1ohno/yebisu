//! The practice shell: enough of a shell, a pager's modes and an editor to
//! see on the screen what the app sent, and to answer as a real terminal
//! program does. It reads what the host recorded, never the bytes again, so
//! what the owner sees and what the session judges are the same.
use super::{
    arrange::Greeting,
    line::{Line, Place, shown, word_start},
    marks,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthChar;
use yebisu_check::{
    catalog::{Column, Row, Where},
    event::{KeyPhase, Received},
};

mod editor;
mod full;
pub(crate) mod print;
mod table;
use editor::Editor;
use full::Full;
use table::Table;

/// What `flood` prints at once and how long it rests between: about 6,000
/// lines a second, more than the app draws, without filling every queue.
const FLOOD_LINES: u64 = 64;
const FLOOD_REST: Duration = Duration::from_millis(10);
/// The seconds that `flood 30s` may have.
const FLOOD_LONGEST: u64 = 120;

/// Where a pasted image is stored, as far as the owner can see.
pub(super) const IMAGE_PATH: &str = "/practice/paste.png";

const HELP: &str =
    "使えるコマンド: echo printf cat edit keys returns glyphs links lines block count flood
                full clear exit help
  cat      打った行をそのまま返します（Ctrl-D か Ctrl-C で終わり）
  edit     小さなエディター（i で入力、Esc で戻る、q で終わり）
  keys     届いたキーを1つずつ表示します（q で終わり）
  returns  Return などの届いたバイトを表示します（Ctrl-C で終わり）
  lines    lines 300 のように行数を付けると番号の行を出します（links を足すとリンク入り）
  full     full 2 のように秒数を付けると画面全体を描き続けます（大きさが変わって2秒たつと止まる）
  count    count 60 のように秒数を付けると1秒に1行ずつ出します（Ctrl-C で終わり）
  flood    flood 10000 の行数か flood 30s の秒数だけ続けて出力します（Ctrl-C で終わり）
";

/// How often `count` prints.
const SECOND: Duration = Duration::from_secs(1);

/// Turns on and off the kitty flags 1, 2 and 8: every key, with releases.
pub(super) const REPORT_KEYS: &str = "\x1b[>11u";
pub(super) const REPORT_KEYS_OFF: &str = "\x1b[<u";
/// Turns them off however often they were turned on.
pub(super) const REPORT_NO_KEYS: &str = "\x1b[<255u";

enum Program {
    Prompt,
    Cat(Vec<char>),
    Edit(Editor),
    Keys,
    Returns(Table),
    Full(Full),
    Flood {
        next: u64,
        last: u64,
        at: Instant,
        /// It ends by itself then, whatever the app drew of it.
        until: Option<Instant>,
    },
    Count {
        next: u64,
        last: u64,
        at: Instant,
        /// Shown at the end, so only who watched the screen knows it.
        word: Option<String>,
    },
    /// The shell itself ended.
    Exited,
}

pub(super) struct Shell {
    prompt: String,
    /// How many spaces [`Shell::indent`] put behind the prompt.
    indent: usize,
    line: Line,
    /// Lines run before, and the one Up shows.
    past: Vec<String>,
    shown: usize,
    program: Program,
    /// Lines of a paste that still have to run.
    waiting: VecDeque<String>,
    cols: u16,
    rows: u16,
    out: String,
    /// The last program left its last line open, so the prompt starts below.
    open: bool,
    /// A text to be selected that was printed since [`Shell::take_block`], and the
    /// column its lines begin in.
    block: Option<(String, u16)>,
}

impl Shell {
    /// A shell for `pane`, with its first output waiting in `take`.
    pub(super) fn new(pane: &str, cols: u16, rows: u16, greeting: &Greeting) -> Self {
        let mut shell = Self {
            prompt: format!("{pane} $ "),
            indent: 0,
            line: Line::default(),
            past: Vec::new(),
            shown: 0,
            program: Program::Prompt,
            waiting: VecDeque::new(),
            cols,
            rows,
            out: String::new(),
            open: false,
            block: None,
        };
        // Bracketed paste stays on in every program, unlike in a real shell:
        // a paste must be recognizable in Herdr 2's bytes wherever it lands.
        shell.out.push_str("\x1b[?2004h");
        shell
            .out
            .push_str("練習用の端末です。help でコマンドの一覧を表示します。\r\n");
        if greeting.lines > 0 {
            shell.say(&print::numbered(greeting.lines, print::Linked::default()));
        }
        if !greeting.marks.is_empty() {
            shell.say(&format!("{}\n", greeting.marks));
        }
        shell.show_prompt();
        shell
    }

    /// What was printed since the last call.
    pub(super) fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out).into_bytes()
    }

    pub(super) fn take_block(&mut self) -> Option<(String, u16)> {
        self.block.take()
    }

    pub(super) fn exited(&self) -> bool {
        matches!(self.program, Program::Exited)
    }

    /// The running program's name, for Herdr 2's terminal records.
    pub(super) fn program(&self) -> &'static str {
        match self.program {
            Program::Prompt | Program::Exited => "zsh",
            Program::Cat(_) => "cat",
            Program::Edit(_) => "edit",
            Program::Keys => "keys",
            Program::Returns(_) => "returns",
            Program::Full(_) => "full",
            Program::Flood { .. } => "flood",
            Program::Count { .. } => "count",
        }
    }

    pub(super) fn resize(&mut self, cols: u16, rows: u16) {
        (self.cols, self.rows) = (cols, rows);
        match &mut self.program {
            Program::Edit(editor) => editor.draw(cols, rows, &mut self.out),
            Program::Full(full) => full.resized(Instant::now()),
            _ => {}
        }
    }

    /// When `step` has something to print.
    pub(super) fn due(&self) -> Option<Instant> {
        match &self.program {
            Program::Flood { at, .. } | Program::Count { at, .. } => Some(*at),
            Program::Full(full) => full.next,
            _ => None,
        }
    }

    pub(super) fn step(&mut self, now: Instant) {
        if self.due().is_none_or(|at| now < at) {
            return;
        }
        let done = match &mut self.program {
            Program::Flood {
                next,
                last,
                at,
                until,
            } => {
                let end = last.saturating_add(1).min(*next + FLOOD_LINES);
                for number in *next..end {
                    self.out
                        .push_str(&format!("{number:08} 続けて出力しています flood\r\n"));
                }
                (*next, *at) = (end, now + FLOOD_REST);
                *next > *last || until.is_some_and(|until| now >= until)
            }
            Program::Count {
                next,
                last,
                at,
                word,
            } => {
                self.out.push_str(&format!("{next:05} 秒\r\n"));
                // Counted from the start, so a late step delays no later one.
                (*next, *at) = (*next + 1, *at + SECOND);
                let done = *next > *last;
                if let Some(word) = word.as_ref().filter(|_| done) {
                    self.out.push_str(&format!("{}\r\n", marks::line(word)));
                }
                done
            }
            Program::Full(full) => {
                full.step(now, self.cols, self.rows, &mut self.out);
                false
            }
            _ => false,
        };
        if done {
            self.finish();
        }
    }

    /// Runs `line` as if it had been typed here, whatever runs now.
    pub(super) fn run_from_host(&mut self, line: &str) {
        if !matches!(self.program, Program::Prompt) {
            self.interrupt();
        }
        let row = self.cursor_row();
        self.line.set(line);
        self.draw_from(row);
        self.enter();
    }

    /// Moves what is typed next right until `left` columns remain before the
    /// edge. The next prompt is an ordinary one again.
    pub(super) fn indent(&mut self, left: u16) {
        if !matches!(self.program, Program::Prompt) {
            return;
        }
        let row = self.cursor_row();
        self.flush();
        let used: usize = self
            .prompt
            .chars()
            .filter_map(UnicodeWidthChar::width)
            .sum();
        self.indent = usize::from(self.cols.saturating_sub(left)).saturating_sub(used);
        self.prompt.push_str(&" ".repeat(self.indent));
        self.draw_from(row);
    }

    /// Takes the indent away.
    fn flush(&mut self) {
        let end = self.prompt.len() - std::mem::take(&mut self.indent);
        self.prompt.truncate(end);
    }

    /// Prints `text` as a job in the background would; a prompt moves below.
    /// The judge may be asked what was selected of it.
    pub(super) fn print(&mut self, text: &str) {
        self.block = (!text.contains('\u{1b}')).then(|| (text.to_owned(), 0));
        if !matches!(self.program, Program::Prompt) {
            return self.say(text);
        }
        let row = self.cursor_row();
        if row > 0 {
            self.out.push_str(&format!("\x1b[{row}A"));
        }
        self.out.push_str("\r\x1b[J");
        self.say(text);
        self.show_prompt();
    }

    /// Prints `text` at a place of its own. `over` is the row that
    /// [`Row::Over`] names.
    pub(super) fn print_at(&mut self, text: &str, at: &Where, over: Option<u16>) {
        self.place(text, at, over);
        if !at.keep && matches!(self.program, Program::Prompt) {
            self.show_prompt();
        }
    }

    fn place(&mut self, text: &str, at: &Where, over: Option<u16>) {
        let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
        let (mut rows, mut width) = (0, 0);
        for line in &lines {
            let end = Place::new(self.cols).after(line);
            rows += end.row + 1;
            width = width.max(if end.row > 0 {
                usize::from(self.cols)
            } else {
                end.column
            });
        }
        let rows = u16::try_from(rows).unwrap_or(u16::MAX);
        let free = self
            .cols
            .saturating_sub(u16::try_from(width).unwrap_or(u16::MAX));
        let column = match at.column {
            Column::Left => 0,
            Column::Centre => free / 2,
            Column::Right => free,
        };
        let first = match &at.row {
            Row::First => 0,
            // `practice` asks the app where its keyboard is.
            Row::Free | Row::BesideKeyboard => print::ROOM,
            Row::Middle => self.rows.saturating_sub(rows) / 2,
            Row::Last => self.rows.saturating_sub(rows.saturating_add(1)),
            Row::At(row) => *row,
            Row::Over(_) => over.unwrap_or(print::ROOM),
        };
        self.out.push_str(if at.keep {
            "\x1b7"
        } else {
            "\x1b[0m\x1b[H\x1b[2J"
        });
        let mut row = first + 1;
        for line in &lines {
            self.out.push_str(&format!("\x1b[{row}H"));
            if at.keep {
                self.out.push_str("\x1b[2K");
            }
            self.out
                .push_str(&format!("\x1b[{row};{}H{line}", column + 1));
            let taken = Place::new(self.cols).after(line).row + 1;
            row = row.saturating_add(u16::try_from(taken).unwrap_or(u16::MAX));
        }
        if at.keep {
            self.out.push_str("\x1b8");
            return;
        }
        self.block = (!text.contains('\u{1b}')).then(|| (text.to_owned(), column));
        self.open = true;
    }

    /// `bytes` is what `what` came as, where it came as bytes.
    pub(super) fn input(&mut self, what: &Received, bytes: Option<&[u8]>) {
        // Only `keys` cares about a release, and nothing reads the mouse.
        let release = matches!(
            what,
            Received::Key {
                phase: KeyPhase::Up,
                ..
            }
        );
        let old;
        let what = match what {
            Received::Key { chord, phase }
                if !matches!(self.program, Program::Keys | Program::Returns(_)) =>
            {
                old = Received::Key {
                    chord: legacy(chord),
                    phase: *phase,
                };
                &old
            }
            _ => what,
        };
        match &mut self.program {
            Program::Keys => self.report(what),
            _ if release => {}
            Program::Returns(table) => {
                if table.input(what, bytes, &mut self.out) {
                    self.finish();
                }
            }
            Program::Prompt => self.at_prompt(what),
            Program::Cat(_) => self.at_cat(what),
            Program::Edit(editor) => {
                if editor.input(what, self.cols, self.rows, &mut self.out) {
                    self.finish();
                }
            }
            Program::Flood { .. } | Program::Count { .. } | Program::Full(_) => {
                if matches!(what, Received::Key { chord, .. } if chord == "ctrl-c") {
                    self.interrupt();
                }
            }
            Program::Exited => {}
        }
    }

    fn at_prompt(&mut self, what: &Received) {
        let old = self.cursor_row();
        match what {
            Received::Text(text) | Received::Paste(text) => {
                let last = self.line.cursor == self.line.chars.len();
                self.line
                    .insert(&text.replace("\r\n", "\n").replace('\r', "\n"));
                if last {
                    // Typing at the end only adds to what is there.
                    let from = self.line.chars.len() - text_len(text);
                    let added: String =
                        self.line.chars[from..].iter().copied().map(shown).collect();
                    self.out.push_str(&added);
                    return;
                }
            }
            // Herdr 1 stores a pasted image on its host and types the path.
            Received::Image { .. } => self.line.insert(IMAGE_PATH),
            Received::Raw(_) => return,
            Received::Key { chord, .. } => match chord.as_str() {
                "enter" | "ctrl-j" => return self.enter(),
                "ctrl-c" => {
                    self.out.push_str("^C\r\n");
                    self.line = Line::default();
                    self.waiting.clear();
                    return self.show_prompt();
                }
                "ctrl-l" => {
                    self.out.push_str("\x1b[H\x1b[2J");
                    return self.draw_from(0);
                }
                "up" | "ctrl-p" => self.recall(self.shown.saturating_sub(1)),
                "down" | "ctrl-n" => self.recall(self.shown + 1),
                "space" => self.line.insert(" "),
                // Printable keys come as keys while a program reports all.
                chord if chord.chars().count() == 1 => self.line.insert(chord),
                chord => {
                    if !self.line.edit(chord) {
                        self.out.push('\u{7}');
                        return;
                    }
                }
            },
        }
        self.draw_from(old);
    }

    fn recall(&mut self, index: usize) {
        self.shown = index.min(self.past.len());
        let text = self.past.get(self.shown).cloned().unwrap_or_default();
        self.line.set(&text);
    }

    /// The rows between the prompt's first row and the cursor.
    fn cursor_row(&self) -> usize {
        self.cursor_place().row
    }

    fn cursor_place(&self) -> Place {
        let (before, after) = self.line.chars.split_at(self.line.cursor);
        let before: String = before.iter().copied().map(shown).collect();
        let place = Place::new(self.cols).after(&self.prompt).after(&before);
        match after.first() {
            Some(c) => place.before(UnicodeWidthChar::width(*c).unwrap_or(2)),
            None => place,
        }
    }

    /// Draws prompt and line again; the cursor is `row` rows below its start.
    fn draw_from(&mut self, row: usize) {
        if row > 0 {
            self.out.push_str(&format!("\x1b[{row}A"));
        }
        let text: String = self.line.chars.iter().copied().map(shown).collect();
        self.out.push_str(&format!("\r\x1b[J{}{text}", self.prompt));
        if self.line.cursor < self.line.chars.len() {
            let end = Place::new(self.cols).after(&self.prompt).after(&text);
            let cursor = self.cursor_place();
            if end.row > cursor.row {
                self.out
                    .push_str(&format!("\x1b[{}A", end.row - cursor.row));
            }
            self.out.push('\r');
            if cursor.column > 0 {
                self.out.push_str(&format!("\x1b[{}C", cursor.column));
            }
        }
    }

    fn show_prompt(&mut self) {
        if std::mem::take(&mut self.open) {
            self.out.push_str("\r\n");
        }
        self.draw_from(0);
    }

    /// Return at the prompt: every line of the text runs in turn.
    fn enter(&mut self) {
        // Below the whole line, wherever the cursor was in it.
        if self.line.cursor < self.line.chars.len() {
            let row = self.cursor_row();
            self.line.cursor = self.line.chars.len();
            self.draw_from(row);
        }
        self.out.push_str("\r\n");
        self.flush();
        let text = std::mem::take(&mut self.line).text();
        self.waiting.extend(text.split('\n').map(str::to_owned));
        self.run_waiting();
    }

    fn run_waiting(&mut self) {
        while matches!(self.program, Program::Prompt) {
            let Some(line) = self.waiting.pop_front() else {
                return self.show_prompt();
            };
            if !line.trim().is_empty() {
                self.past.push(line.clone());
                self.run(&line);
            }
            self.shown = self.past.len();
        }
    }

    /// A program ended: the next line runs, or the prompt comes back.
    fn finish(&mut self) {
        self.program = Program::Prompt;
        self.run_waiting();
    }

    fn interrupt(&mut self) {
        if let Program::Edit(_) | Program::Full(_) = self.program {
            self.out.push_str(editor::LEAVE);
        }
        if let Program::Keys | Program::Returns(_) = self.program {
            self.out.push_str(REPORT_KEYS_OFF);
        }
        self.out.push_str("^C\r\n");
        self.open = false;
        self.waiting.clear();
        self.finish();
    }

    fn say(&mut self, text: &str) {
        self.out.push_str(&text.replace('\n', "\r\n"));
        self.open = !text.is_empty() && !text.ends_with('\n');
    }

    fn run(&mut self, line: &str) {
        let words = print::words(line);
        let Some((name, arguments)) = words.split_first() else {
            return;
        };
        match name.as_str() {
            "echo" => self.say(&format!("{}\n", arguments.join(" "))),
            "printf" => match arguments.split_first() {
                Some((format, values)) => self.say(&print::printf(format, values)),
                None => self.say("printf: 書式を付けてください\n"),
            },
            "cat" => self.program = Program::Cat(Vec::new()),
            "edit" | "vi" | "vim" => {
                let mut editor = Editor::default();
                self.out.push_str(editor::ENTER);
                editor.draw(self.cols, self.rows, &mut self.out);
                self.program = Program::Edit(editor);
            }
            "keys" => {
                self.out.push_str(REPORT_KEYS);
                self.say("届いたキーを表示します。q で終わります。\n");
                self.program = Program::Keys;
            }
            "glyphs" => self.say(&print::glyphs()),
            "returns" => {
                self.out.push_str(table::ENTER);
                self.program = Program::Returns(Table::default());
            }
            "full" => {
                let seconds = arguments.first().and_then(|count| count.parse().ok());
                self.out.push_str(editor::ENTER);
                let after = Duration::from_secs(seconds.unwrap_or(2));
                self.program = Program::Full(Full::new(after));
            }
            "links" => {
                let length = arguments.get(1).map(|length| length.parse::<usize>());
                let links = match (arguments.first().map(String::as_str), length) {
                    (Some("long"), Some(Ok(length))) => {
                        print::long_of(length).map(|link| link + "\n")
                    }
                    (_, Some(_)) => None,
                    (kind, None) => print::links(kind),
                };
                match links {
                    Some(links) => self.say(&links),
                    None => self.say("links: plain kana osc8 wide mailto long のどれかです（long 150 は150字）\n"),
                }
            }
            "lines" => {
                let linked = match arguments.get(1).map(String::as_str) {
                    Some("links") => 1,
                    Some("links2") => 2,
                    _ => 0,
                };
                let linked = print::Linked {
                    links: linked,
                    cols: self.cols,
                };
                match arguments.first().and_then(|count| count.parse().ok()) {
                    Some(count) if count <= super::arrange::LINES => {
                        self.say(&print::numbered(count, linked));
                    }
                    _ => self.say("lines: 12000 までの行数を付けてください（例: lines 300）\n"),
                }
            }
            "block" => {
                let name = arguments.first().map_or("", String::as_str);
                let last = arguments.get(1).is_some_and(|word| word == "last");
                match print::block(name) {
                    Some(text) if last => {
                        let at = Where {
                            row: Row::Last,
                            ..Where::default()
                        };
                        self.place(&text, &at, None);
                    }
                    Some(text) => {
                        let row = print::ROOM + 1;
                        self.out.push_str(&format!("\x1b[H\x1b[2J\x1b[{row}H"));
                        self.say(&text);
                        self.block = Some((text, 0));
                    }
                    None => self.say("block: numbers wide path emoji mixed all のどれかです\n"),
                }
            }
            "count" => match arguments.first().map(|count| count.parse::<u64>()) {
                Some(Ok(count)) if count > 0 => {
                    self.program = Program::Count {
                        next: 1,
                        last: count,
                        at: Instant::now() + SECOND,
                        word: arguments.get(1).cloned(),
                    };
                }
                _ => self.say("count: 秒数を付けてください（例: count 60）\n"),
            },
            "flood" => {
                let amount = arguments.first().map_or("", String::as_str);
                let (number, timed) = match amount.strip_suffix('s') {
                    Some(seconds) => (seconds, true),
                    None => (amount, false),
                };
                let now = Instant::now();
                match number.parse::<u64>() {
                    Ok(number) if number > 0 && (!timed || number <= FLOOD_LONGEST) => {
                        self.program = Program::Flood {
                            next: 1,
                            last: if timed { u64::MAX } else { number },
                            at: now,
                            until: timed.then(|| now + Duration::from_secs(number)),
                        };
                    }
                    _ => self
                        .say("flood: 行数か秒数を付けてください（例: flood 10000、flood 30s）\n"),
                }
            }
            "clear" => {
                self.out.push_str("\x1b[H\x1b[2J\x1b[3J");
                self.open = false;
            }
            "exit" => {
                self.waiting.clear();
                self.program = Program::Exited;
            }
            "help" => self.say(HELP),
            name => {
                let name = name.to_owned();
                self.say(&format!("{name}: command not found\n"));
            }
        }
    }

    /// `cat` behind a terminal in its line mode: the terminal echoes and
    /// edits, and the program gets whole lines.
    fn at_cat(&mut self, what: &Received) {
        let Program::Cat(line) = &mut self.program else {
            return;
        };
        let mut done = false;
        let mut echo = String::new();
        let submit = |line: &mut Vec<char>, echo: &mut String| {
            let text: String = std::mem::take(line).into_iter().collect();
            echo.push_str(&format!("\r\n{text}\r\n"));
        };
        let erase = |line: &mut Vec<char>, from: usize, echo: &mut String| {
            for c in line.drain(from..) {
                let columns: usize = (shown(c).chars()).filter_map(UnicodeWidthChar::width).sum();
                echo.push_str(&"\u{8} \u{8}".repeat(columns));
            }
        };
        match what {
            Received::Text(text) | Received::Paste(text) => {
                for c in text.replace("\r\n", "\n").chars() {
                    if matches!(c, '\n' | '\r') {
                        submit(line, &mut echo);
                    } else {
                        line.push(c);
                        echo.push_str(&shown(c));
                    }
                }
            }
            Received::Image { .. } => {
                line.extend(IMAGE_PATH.chars());
                echo.push_str(IMAGE_PATH);
            }
            Received::Raw(_) => {}
            Received::Key { chord, .. } => match chord.as_str() {
                "enter" | "ctrl-j" => submit(line, &mut echo),
                "backspace" | "ctrl-h" => {
                    let from = line.len().saturating_sub(1);
                    erase(line, from, &mut echo);
                }
                "ctrl-w" => {
                    let from = word_start(line);
                    erase(line, from, &mut echo);
                }
                "ctrl-u" => erase(line, 0, &mut echo),
                "ctrl-d" if line.is_empty() => done = true,
                // End of input after some text only hands that text over.
                "ctrl-d" => echo.extend(line.drain(..)),
                "ctrl-c" => {
                    echo.push_str("^C\r\n");
                    done = true;
                }
                "space" => {
                    line.push(' ');
                    echo.push(' ');
                }
                chord if chord.chars().count() == 1 => {
                    line.extend(chord.chars());
                    echo.push_str(chord);
                }
                chord => echo.push_str(&print::caret(chord)),
            },
        }
        if !echo.is_empty() {
            self.open = !echo.ends_with('\n');
        }
        self.out.push_str(&echo);
        if done {
            self.finish();
        }
    }

    /// One line per input, as it arrived; `q` ends the program.
    fn report(&mut self, what: &Received) {
        let (line, quit) = match what {
            Received::Key { chord, phase } => {
                let phase = match phase {
                    KeyPhase::Down => "press  ",
                    KeyPhase::Repeat => "repeat ",
                    KeyPhase::Up => "release",
                };
                let quit = chord == "q" && phase == "press  ";
                (format!("{phase} {chord}"), quit)
            }
            Received::Text(text) => (format!("text    {text}"), text == "q"),
            Received::Paste(text) => {
                let text: String = text.chars().map(shown).collect();
                (format!("paste   {text}"), false)
            }
            Received::Image {
                bytes,
                width,
                height,
            } => (format!("image   {width}x{height}, {bytes} bytes"), false),
            Received::Raw(hex) => (format!("raw     {hex}"), false),
        };
        self.say(&format!("{line}\n"));
        if quit {
            self.out.push_str(REPORT_KEYS_OFF);
            self.finish();
        }
    }
}

/// The key a program reads for `chord` without key reports: the terminal's old
/// encoding has one byte for several keys. Herdr 1 tells them apart in the
/// record, and its programs still get the byte.
fn legacy(chord: &str) -> String {
    let key = match chord {
        "ctrl-i" => "tab",
        "ctrl-m" | "ctrl-enter" | "ctrl-shift-enter" | "shift-enter" => "enter",
        "ctrl-[" | "ctrl-escape" | "shift-escape" => "escape",
        "ctrl-backspace" => "ctrl-h",
        "shift-backspace" => "backspace",
        "shift-space" => "space",
        _ => match chord.strip_prefix("ctrl-shift-") {
            Some(letter) if letter.len() == 1 => return format!("ctrl-{letter}"),
            _ => chord,
        },
    };
    key.to_owned()
}

/// The characters `text` adds to a line once its line ends are one character.
fn text_len(text: &str) -> usize {
    text.replace("\r\n", "\n").chars().count()
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
