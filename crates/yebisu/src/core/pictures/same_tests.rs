//! The rebuilt terminal against the pinned one: the same output has to give
//! the same screen, cursor, modes, history, titles, bells and typed bytes.
use super::{PictureTerminal, board::Board, marks, terminal};
use crate::{
    core::{observer::Observer, screen::Screen},
    core_mock::{Host, paste::Probe},
    live::cursor_hold::HOLD,
};
use sheprd_backend::{
    Backend as _, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, FrameData,
    KeyReporting, Role, ScrollPosition, Size, SurfaceUpdate, Terminal, TerminalId,
};
use sheprd_core_client::CoreBackend;
use sheprd_terminal::{Damage, Emulator, Event, Scroll};
use std::time::{Duration, Instant};

/// A fixed sequence of numbers for each seed.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap_or(0) % sides.max(1)
    }
}

const TEXT: &[&str] = &[
    "plain words ",
    "\r\n",
    "\n",
    "\t",
    "日本語の行",
    "e\u{301}a\u{308}",
    "👨\u{200d}👩\u{200d}👧 ",
    "ｶﾞ全角",
    "\u{8}",
    "x",
    "a line that is longer than the screen is wide, so that it wraps at the edge\r\n",
    "~/src $ ls -la\r\ntotal 8\r\n",
    "\x07",
];

/// What full-screen programs, pagers and shells send. No `CSI P`: with a wide
/// character in the first column a debug build of the emulator panics on it.
const CODES: &[&str] = &[
    "\x1b[H",
    "\x1b[2J",
    "\x1b[J",
    "\x1b[K",
    "\x1b[1K",
    "\x1b[3J",
    "\x1b[2L",
    "\x1b[3M",
    "\x1b[4@",
    "\x1b[5X",
    "\x1b[3S",
    "\x1b[2T",
    "\x1b[3b",
    "\x1b[2;8r",
    "\x1b[r",
    "\x1b[?6h",
    "\x1b[?6l",
    "\x1b[?7l",
    "\x1b[?7h",
    "\x1b[4h",
    "\x1b[4l",
    "\x1b[?1049h",
    "\x1b[?1049l",
    "\x1b[?47h",
    "\x1b[?47l",
    "\x1b[?25l",
    "\x1b[?25h",
    "\x1b[?1;25;2004h",
    "\x1b[?1l\x1b[?2004l",
    "\x1b[?1000h\x1b[?1006h",
    "\x1b[?1002;1006h",
    "\x1b[?1003l\x1b[?1002l\x1b[?1000l",
    "\x1b[>5u",
    "\x1b[>11u",
    "\x1b[<u",
    "\x1b[?9001h",
    "\x1b[?9001l",
    "\x1b[?1004h",
    "\x1b[4 q",
    "\x1b[0 q",
    "\x1bM",
    "\x1bD",
    "\x1bE",
    "\x1b7",
    "\x1b8",
    "\x1bc",
    "\x1b(0lqk\x1b(B",
    "\x1b=",
    "\x1b>",
    "\x1bH",
    "\x1b[3g",
    "\x1b[1;4;38;5;42mcolour\x1b[m",
    "\x1b[38;2;1;2;3;48;5;17mrgb",
    "\x1b[7m",
    "\x1b]0;a title\x07",
    "\x1b]2;another\x1b\\",
    "\x1b]0;cut off\x1b[1m",
    "\x1b]8;;https://example.com/a\x1b\\link\x1b]8;;\x1b\\",
    "\x1b]52;c;aGk=\x07",
    "\x1b]11;?\x07",
    "\x1bP+q544e\x1b\\",
    "\x1bPtmux;\x1b\x1b[1m\x1b\\",
    "\x1b[c\x1b[>c\x1b[6n\x1b[?2026$p",
    "\x1b_other APC\x1b\\",
    "\x1b_",
    "\x1b[",
    "\x1b",
    "\x18",
    "\x1a",
    "\u{9b}31m",
    "\u{9f}Ga=T\u{9c}",
    "\x1b[?2026l",
    "\x1b[!p",
];

/// Graphics commands that place nothing: the pinned terminal drops them all.
const SILENT: &[&str] = &[
    "\x1b_Ga=q,i=31,s=1,v=1,f=24;AAAA\x1b\\",
    "\x1b_Ga=t,i=5,s=1,v=1,f=24;AAAA\x1b\\",
    "\x1b_Ga=d\x1b\\",
    "\x1b_Ga=d,d=C\x1b\\",
    "\x1b_Ga=T,t=f,i=1;L2V0Yy9wYXNzd2Q=\x1b\\",
    "\x1b_Ga=T,f=24,s=1,v=1;%%%\r\nstill data\x1b\\",
    "\x1b_Ga=T,i=9,f=24,s=9,v=9,m=1;AAAA\x1b\\",
    "\x1b_Ga=T,i=9,f=24,s=9,v=9;AAAA",
    "\x1b_Gi=31;OK\x1b\\",
    "\x1b_Ga=p,i=77\x1b\\",
    "\x1b_G\x1b\\",
];

/// Output of a program that never was, the same for each seed.
pub(super) fn output(seed: u64, tokens: usize, updates: bool) -> Vec<u8> {
    let mut dice = Dice::new(seed);
    let mut output = Vec::new();
    for _ in 0..tokens {
        match dice.roll(24) {
            0..8 => output.extend_from_slice(TEXT[dice.roll(TEXT.len())].as_bytes()),
            8..16 => output.extend_from_slice(CODES[dice.roll(CODES.len())].as_bytes()),
            16..19 => {
                let (row, column) = (dice.roll(14), dice.roll(46));
                output.extend_from_slice(format!("\x1b[{row};{column}H").as_bytes());
            }
            19..21 => output.extend_from_slice(SILENT[dice.roll(SILENT.len())].as_bytes()),
            21 => output.extend((0..dice.roll(6)).map(|_| dice.roll(256) as u8)),
            22 if updates => output.extend_from_slice(b"\x1b[?2026h"),
            23 if updates => output.extend_from_slice(b"\x1b[?2026l"),
            _ => output.extend_from_slice(b"\r\n"),
        }
    }
    output
}

fn size(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"))
}

fn bells(emulator: &mut Emulator) -> Vec<Event> {
    let mut events = emulator.take_events();
    events.retain(|event| matches!(event, Event::Bell { .. }));
    events
}

/// Rows of text and the cursor, easier to read than cells when they differ.
fn picture(frame: &FrameData) -> String {
    let rows = frame.cells.chunks(usize::from(frame.width.max(1)));
    let rows: Vec<String> = rows
        .map(|row| row.iter().map(|cell| cell.symbol.as_str()).collect())
        .collect();
    format!("{rows:#?} {:?}", frame.cursor)
}

/// The pinned emulator alone, and the one that pictures run on.
struct Pair {
    pinned: Emulator,
    emulator: Emulator,
    board: Board,
}

impl Pair {
    fn new() -> Self {
        Self::sized((40, 12))
    }

    fn sized((cols, rows): (u16, u16)) -> Self {
        Self {
            pinned: Emulator::new(size(cols, rows), 60),
            emulator: Emulator::new(size(cols, rows), 60),
            board: Board::default(),
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.pinned.feed(bytes);
        self.board.feed(&mut self.emulator, bytes);
    }

    fn resize(&mut self, size: Size) {
        self.pinned.resize(size);
        self.emulator.resize(size);
    }

    fn holds(&self) -> bool {
        self.pinned.sync_pending() || self.board.held() || self.board.reading()
    }

    fn release(&mut self) {
        self.pinned.end_sync();
        self.board.release();
    }

    fn compare(&mut self, at: &str) {
        let metrics = (self.pinned.scroll_metrics(), self.emulator.scroll_metrics());
        assert_eq!(metrics.0, metrics.1, "{at}");
        // The pinned emulator can lose its place in history (after a resize,
        // for one); a debug build panics when it is drawn then.
        if metrics.0.offset > metrics.0.history {
            return;
        }
        let frames = (self.pinned.frame(), self.emulator.frame());
        if frames.0 != frames.1 {
            let texts = (picture(&frames.0), picture(&frames.1));
            panic!("{at}: pinned {} and ours {}", texts.0, texts.1);
        }
        assert_eq!(self.pinned.modes(), self.emulator.modes(), "{at}");
        assert_eq!(self.pinned.title(), self.emulator.title(), "{at}");
    }

    /// All of history, page by page.
    fn compare_history(&mut self, at: &str) {
        self.pinned.scroll(Scroll::Top);
        self.emulator.scroll(Scroll::Top);
        loop {
            self.compare(at);
            if self.pinned.scroll_metrics().offset == 0 {
                break;
            }
            self.pinned.scroll(Scroll::PageDown);
            self.emulator.scroll(Scroll::PageDown);
        }
    }
}

#[test]
fn f39_output_without_a_picture_gives_the_pinned_emulators_screen() {
    for seed in 0..400 {
        let output = output(seed, 250, seed % 2 == 1);
        let mut dice = Dice::new(seed + 1_000_000);
        let mut pair = Pair::new();
        let mut rest = &output[..];
        while !rest.is_empty() {
            // Not inside a character: there the parser of both can lose the
            // letter behind it, and in an update the pinned one joins reads.
            let mut cut = (1 + dice.roll(90)).min(rest.len());
            while rest
                .get(cut)
                .is_some_and(|byte| (0x80..0xc0).contains(byte))
            {
                cut += 1;
            }
            let (piece, after) = rest.split_at(cut);
            rest = after;
            pair.feed(piece);
            let start = output.len() - rest.len();
            let fed = &output[start.saturating_sub(200)..start];
            // While an update is held the pinned one has not run it yet, and
            // the start of a sequence is passed on with its next byte.
            if pair.holds() {
                continue;
            }
            let at = format!("seed {seed}, after {:?}", fed.escape_ascii().to_string());
            pair.compare(&at);
            // A title set twice in one piece can be told once more here; which
            // one it is was compared above.
            assert_eq!(bells(&mut pair.pinned), bells(&mut pair.emulator), "{at}");
            match dice.roll(12) {
                0 => {
                    let size = size(5 + dice.roll(60) as u16, 2 + dice.roll(20) as u16);
                    pair.pinned.resize(size);
                    pair.emulator.resize(size);
                    // A resize tells the title again, with the next output.
                    pair.feed(b"\x18x");
                }
                1 => {
                    let lines = Scroll::Lines(dice.roll(30) as i32 - 10);
                    pair.pinned.scroll(lines);
                    pair.emulator.scroll(lines);
                    // Lines printed meanwhile leave the view where it is.
                    pair.compare(&at);
                    pair.feed(b"meanwhile\r\n");
                    pair.compare(&at);
                    pair.pinned.scroll(Scroll::Bottom);
                    pair.emulator.scroll(Scroll::Bottom);
                }
                _ => {}
            }
        }
        pair.feed(b"\x18.");
        pair.release();
        pair.compare_history(&format!("seed {seed}, the end"));
    }
}

/// The sizes a watched tab goes through: the computer's, then this iPad's when
/// the first key takes it, and back. All 400 seeds agree too; they take a minute.
#[test]
fn f39_output_through_the_sizes_of_a_watched_tab_gives_the_pinned_screen() {
    for seed in 0..30 {
        let output = output(seed, 240, seed % 2 == 1);
        let (computer, ipad) = [((197, 53), (45, 60)), ((120, 40), (94, 61))][seed as usize % 2];
        let mut pair = Pair::sized(computer);
        for (step, piece) in output.chunks(output.len().div_ceil(4)).enumerate() {
            pair.feed(piece);
            pair.feed(b"\x18.");
            pair.release();
            let at = format!("seed {seed}, step {step}");
            pair.compare(&at);
            let (cols, rows) = if step % 2 == 0 { ipad } else { computer };
            pair.resize(size(cols, rows));
            pair.compare(&format!("{at}, resized"));
        }
        pair.compare_history(&format!("seed {seed}, the end"));
    }
}

#[test]
fn f39_the_screen_is_the_pinned_one_at_every_split() {
    let output = "vim\x1b[?1049h\x1b[2;8r\x1b[?25l\x1b[38;5;4m日本\x1b[m\x1b_Ga=q,i=1;\x1b\\\
        \x1b]2;title\x1b\\e\u{301}\x1b_x\x1b\\\x1b[?6h\x1b[3;3Habc\x1b[2D\x1b[P*\x1b[?6l\x1b[?2026hupdate\
        \x1b[?2026l\x1b[?1;2004h\x1b[?1049l\x1b_Ga=d\x1b\\end\x1b[3b\x1b_Gm=1;AA\x1b[1mbold"
        .as_bytes();
    for first in 0..=output.len() {
        for second in (first..=output.len()).step_by(3) {
            let mut pair = Pair::new();
            for piece in [&output[..first], &output[first..second], &output[second..]] {
                pair.feed(piece);
                if !pair.holds() {
                    pair.compare(&format!("cut at {first} and {second}"));
                }
            }
        }
    }
}

#[derive(Debug, PartialEq)]
struct State<'a> {
    frame: Option<&'a FrameData>,
    keys: KeyReporting,
    title: Option<&'a str>,
    view: (Option<ScrollPosition>, bool, bool),
}

/// The updates of one attached terminal, as the app takes them.
struct Shown<T> {
    terminal: T,
    screen: Screen,
    bells: usize,
}

impl<T: Terminal<Error = sheprd_core_client::Error>> Shown<T> {
    fn new(terminal: T) -> Self {
        Self {
            terminal,
            screen: Screen::default(),
            bells: 0,
        }
    }

    fn read(&mut self) {
        let updates = self.terminal.next(Duration::from_millis(1));
        for update in updates.unwrap_or_else(|e| panic!("next: {e}")) {
            self.bells += usize::from(matches!(update, SurfaceUpdate::Bell));
            self.screen.apply(update);
        }
    }

    /// Draws the program's own cursor: one just hidden is drawn on for a
    /// moment, which counts from when each of the two read it.
    fn settle(&mut self) {
        self.screen.hide_held_cursor(Instant::now() + HOLD);
    }

    fn picture(&self) -> String {
        self.screen.frame.as_ref().map(picture).unwrap_or_default()
    }

    fn state(&self) -> State<'_> {
        let screen = &self.screen;
        State {
            frame: screen.frame.as_ref(),
            keys: screen.keys,
            title: screen.title.as_deref(),
            view: (screen.scroll, screen.mouse_reporting, screen.ended),
        }
    }
}

fn wheel(kind: ClientMouseKind, lines: u16) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Mouse {
        kind,
        position: ClientMousePosition::Cell { column: 2, row: 3 },
        geometry: None,
        modifiers: 0,
        lines,
    }
}

fn typed(probe: &Probe) -> Vec<Vec<u8>> {
    let inputs = probe.lock().inputs.clone();
    inputs.into_iter().map(|(_, bytes)| bytes).collect()
}

type Fallible = sheprd_core_client::Result<()>;

/// A host with `t1`, and two connections to it with what is typed on each.
fn peers() -> (Host, [Probe; 2], [CoreBackend; 2]) {
    let host = Host::default();
    host.viewers().alone();
    // What an observer is told, now and then.
    host.viewers().size_elsewhere("t1", (40, 12));
    let probes = [Probe::default(), Probe::default()];
    let backends = [&probes[0], &probes[1]].map(|probe| {
        let peer = host.with_paste(false, probe.clone());
        peer.unwrap_or_else(|e| panic!("peer: {e}")).0
    });
    (host, probes, backends)
}

/// Both get the same output, input and sizes, and tell and type the same.
fn compare<T: Terminal<Error = sheprd_core_client::Error>>(
    seed: u64,
    (host, probes): (&Host, &[Probe; 2]),
    (pinned, ours): (&mut Shown<T>, &mut Shown<PictureTerminal>),
    resize: impl Fn(&mut T, &mut PictureTerminal, Size) -> Fallible,
) {
    let output = output(seed, 900, true);
    let mut dice = Dice::new(seed + 7);
    for (step, piece) in output.chunks(300).enumerate() {
        let at = format!("seed {seed}, step {step}");
        // An end for what the piece left open, and a line to wait for.
        let line = format!("step {step}.");
        let tail = format!("\x18\x1b[?2026l\x1b[m\x1b(B\x0f\x1b[4l\x1b[r\x1b[?6l\x1b[H{line}");
        host.history()
            .deliver_fixture("t1", &[piece, tail.as_bytes()].concat());
        let deadline = Instant::now() + Duration::from_secs(20);
        let has = |screen: &Screen| {
            let cells = screen.frame.iter().flat_map(|frame| &frame.cells);
            let text: String = cells.map(|cell| cell.symbol.as_str()).collect();
            text.starts_with(&line)
        };
        while !(has(&pinned.screen) && has(&ours.screen)) {
            assert!(Instant::now() < deadline, "{at}");
            pinned.read();
            ours.read();
        }
        pinned.settle();
        ours.settle();
        assert_eq!(pinned.state(), ours.state(), "{at}");
        assert_eq!(pinned.bells > 0, ours.bells > 0, "{at}");
        let sized =
            (dice.roll(3) == 0).then(|| size(20 + dice.roll(40) as u16, 5 + dice.roll(20) as u16));
        let inputs = match dice.roll(4) {
            0 => vec![ClientPaneInputEvent::TextCommit("\u{8a9e}a".into())],
            1 => vec![ClientPaneInputEvent::Paste("two\nlines".into())],
            2 => vec![wheel(ClientMouseKind::ScrollUp, 3)],
            // Out of history again by typing.
            _ => vec![
                wheel(ClientMouseKind::ScrollUp, 2),
                ClientPaneInputEvent::TextCommit("b".into()),
            ],
        };
        for input in &inputs {
            act(pinned, ours, |terminal| terminal.input(input));
        }
        act(pinned, ours, |terminal| terminal.focus(true));
        if let Some(size) = sized {
            resize(&mut pinned.terminal, &mut ours.terminal, size)
                .unwrap_or_else(|e| panic!("resize: {e}"));
        }
        // What was typed comes back, before any later output.
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(60)
            || (Instant::now() < deadline
                && (typed(&probes[0]).len() != typed(&probes[1]).len()
                    || pinned.picture() != ours.picture()))
        {
            pinned.read();
            ours.read();
        }
        assert_eq!(typed(&probes[0]), typed(&probes[1]), "{at}");
        assert_eq!(pinned.picture(), ours.picture(), "{at}, typed");
        pinned.settle();
        ours.settle();
        assert_eq!(pinned.state(), ours.state(), "{at}, typed");
        let down = wheel(ClientMouseKind::ScrollDown, u16::MAX);
        if pinned.screen.scroll.is_some_and(|scroll| scroll.offset > 0) {
            act(pinned, ours, |terminal| terminal.input(&down));
        }
    }
}

/// Attached to one host, each over its own connection.
#[test]
fn f39_an_attached_terminal_is_the_pinned_one_in_all_it_tells_and_types() {
    let id = TerminalId::new("t1").unwrap_or_else(|e| panic!("id: {e}"));
    for seed in [1, 2, 4, 5, 6] {
        let (host, probes, [one, two]) = peers();
        let pinned = one.attach(&id, size(40, 12), Role::Active);
        let ours = terminal::attach(&two, &id, size(40, 12), Role::Active);
        let mut pinned = Shown::new(pinned.unwrap_or_else(|e| panic!("attach: {e}")));
        let mut ours = Shown::new(ours.unwrap_or_else(|e| panic!("attach: {e}")));
        let both = (&mut pinned, &mut ours);
        compare(seed, (&host, &probes), both, |pinned, ours, size| {
            pinned.resize(size)?;
            ours.resize(size)
        });
        assert!(!typed(&probes[0]).is_empty());
        let attaches = host.viewers().attaches();
        assert_eq!(attaches[0].history, attaches[1].history);
        assert!(!host.viewers().resizes().is_empty());
    }
}

/// A watched pane of the tab in use against `core/observer.rs`: the size is
/// the computer's, and another one is painted anew.
#[test]
fn f39_a_watched_terminal_is_the_observer_in_all_it_tells() {
    let id = TerminalId::new("t1").unwrap_or_else(|e| panic!("id: {e}"));
    for seed in [3, 7, 8] {
        let (host, probes, [one, two]) = peers();
        let lines = crate::core::history::CORE_ATTACH_HISTORY_LINES;
        let observer = Observer::attach(&one, "t1", size(80, 24), lines);
        let ours = terminal::attach(&two, &id, size(80, 24), Role::Observer);
        let mut observer = Shown::new(observer.unwrap_or_else(|e| panic!("attach: {e}")));
        let mut ours = Shown::new(ours.unwrap_or_else(|e| panic!("attach: {e}")));
        let both = (&mut observer, &mut ours);
        compare(seed, (&host, &probes), both, |observer, ours, size| {
            host.viewers()
                .size_elsewhere("t1", (size.cols(), size.rows()));
            observer.follow(size)?;
            ours.follow(size)
        });
        assert!(typed(&probes[1]).is_empty(), "an observer typed");
        let attaches = host.viewers().attaches();
        assert!(attaches.len() > 2, "it never got another size");
        assert!(attaches.iter().all(|viewer| viewer.observe));
        let asked = |connection| {
            let of = attaches.iter().filter(|v| v.connection == connection);
            of.map(|v| (v.size, v.history)).collect::<Vec<_>>()
        };
        assert_eq!(asked(1), asked(2));
        assert!(host.viewers().resizes().is_empty());
    }
}

/// Does the same to both.
fn act<A, B>(
    pinned: &mut Shown<A>,
    ours: &mut Shown<B>,
    does: impl Fn(
        &mut dyn Terminal<Error = sheprd_core_client::Error>,
    ) -> sheprd_core_client::Result<()>,
) where
    A: Terminal<Error = sheprd_core_client::Error>,
    B: Terminal<Error = sheprd_core_client::Error>,
{
    does(&mut pinned.terminal).unwrap_or_else(|e| panic!("pinned: {e}"));
    does(&mut ours.terminal).unwrap_or_else(|e| panic!("ours: {e}"));
}

/// Prints how long both take. Run it alone, optimized:
/// `cargo test ... f39_measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn f39_measure_plain_output() {
    let line = "2026-12-25 12:00:00 INFO  request handled in 12 ms status=200 path=/a/b\r\n";
    let colour =
        "\x1b[32m2026-12-25\x1b[m \x1b[1;34mINFO\x1b[m request \x1b[38;5;208m200\x1b[m 日本\r\n";
    for (name, line) in [("plain", line), ("coloured", colour)] {
        let output = line.repeat(20_000_000 / line.len());
        for piece in [262_144, 4096, 64] {
            for round in 0..2 {
                let mut emulator = Emulator::new(size(120, 40), 50_000);
                let since = Instant::now();
                for piece in output.as_bytes().chunks(piece) {
                    emulator.feed(piece);
                    if piece.len() > 64 {
                        std::hint::black_box(emulator.take_damage());
                    }
                }
                let pinned = since.elapsed();
                let mut emulator = Emulator::new(size(120, 40), 50_000);
                let mut board = Board::default();
                let since = Instant::now();
                for piece in output.as_bytes().chunks(piece) {
                    board.feed(&mut emulator, piece);
                    if piece.len() > 64 {
                        let mut drawn = match emulator.take_damage() {
                            Damage::Full(frame) => SurfaceUpdate::Frame(frame),
                            Damage::Rows { rows, cursor } => SurfaceUpdate::Rows { cursor, rows },
                        };
                        board.strip(&mut drawn);
                        std::hint::black_box(board.changed());
                    }
                }
                let ours = since.elapsed();
                println!("{name} 20 MB in {piece}: pinned {pinned:?}, ours {ours:?} ({round})");
            }
        }
    }
}

/// Marks stay in the emulator: no text the app takes from a screen has one.
#[test]
fn f39_no_mark_leaves_the_terminal() {
    let host = Host::default();
    host.viewers().alone();
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let id = TerminalId::new("t1").unwrap_or_else(|e| panic!("id: {e}"));
    let terminal = terminal::attach(&backend, &id, size(40, 12), Role::Active);
    let mut shown = Shown::new(terminal.unwrap_or_else(|e| panic!("attach: {e}")));
    for step in 0..30 {
        let output = format!(
            "\x1b_Ga=T,f=24,s=1,v=1,c=3,r=2;AAAA\x1b\\日本{step}\r\n\x1b[3;1Hword\x1b[3;2H\
             \x1b_Ga=T,f=24,s=1,v=1,c=3,r=5,C=1;AAAA\x1b\\\x1b[12;1H\n"
        );
        // Every third changes a few rows only.
        let few = "\x1b[5;7H\x1b_Ga=T,f=24,s=1,v=1,c=3,r=2,C=1;AAAA\x1b\\";
        let output = if step % 3 == 2 { few } else { &output };
        host.history().deliver_fixture("t1", output.as_bytes());
        let until = Instant::now() + Duration::from_millis(20);
        while Instant::now() < until {
            shown.read();
            let frame = shown.screen.frame.iter();
            for cell in frame.flat_map(|frame| &frame.cells) {
                let mut cell = [cell.clone()];
                assert_eq!(marks::take(&mut cell), marks::Row::default());
                assert!(
                    cell[0]
                        .symbol
                        .chars()
                        .all(|c| !('\u{e0200}'..'\u{e0f00}').contains(&c))
                );
            }
        }
    }
    let metrics = shown.screen.scroll.map(|scroll| scroll.history);
    assert!(metrics.is_some_and(|history| history > 20), "{metrics:?}");
}
