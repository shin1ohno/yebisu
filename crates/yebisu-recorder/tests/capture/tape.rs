//! A sink that keeps each terminal in a file of its own, so that a recorder
//! can be killed and another one go on, and what the tests read from it.

use crate::host::ok;
use alacritty_terminal::{
    Term,
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, cell::Flags},
    vte::ansi::Processor,
};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
use yebisu_recall::{
    codec::Reader,
    event_code::Cursor,
    model::{Entry, Event, Gap, GapCause, Moment, PaintReason, Record, TerminalUid},
};
use yebisu_recorder::{
    Error, Result,
    capture::{Known, Sink},
};

/// What a test does to a sink while it works.
#[derive(Default)]
pub struct Trouble {
    /// Milliseconds the next event takes; used once.
    pub stall: AtomicU64,
    /// While this is not 0, events are refused.
    pub refuse: AtomicU64,
}

pub struct Tapes {
    folder: PathBuf,
    open: HashMap<TerminalUid, (File, Cursor)>,
    trouble: Arc<Trouble>,
}

impl Tapes {
    pub fn new(folder: &Path, trouble: Arc<Trouble>) -> Self {
        ok(fs::create_dir_all(folder));
        Self {
            folder: folder.to_owned(),
            open: HashMap::new(),
            trouble,
        }
    }

    fn path(&self, uid: TerminalUid, kind: &str) -> PathBuf {
        self.folder.join(format!("{uid}.{kind}"))
    }
}

impl Sink for Tapes {
    fn known(&mut self, uid: TerminalUid) -> Result<Option<Known>> {
        let path = self.path(uid, "tape");
        if !path.exists() {
            return Ok(None);
        }
        if self.path(uid, "ended").exists() {
            // A store knows this without reading the recording again.
            return Ok(Some(Known {
                ended: true,
                ..Known::default()
            }));
        }
        let tape = Tape::read(&path);
        let last = some_cursor(&tape);
        let known = Known {
            last,
            ..tape.known()
        };
        let heard = fs::read_to_string(self.path(uid, "heard")).unwrap_or_default();
        let known = Known {
            at: heard
                .parse()
                .map_or(Moment(last.at.0.saturating_sub(1000)), Moment),
            ..known
        };
        // Cut off what a kill left half written.
        let file = ok(OpenOptions::new().write(true).open(&path));
        ok(file.set_len(tape.length));
        let file = ok(OpenOptions::new().append(true).open(&path));
        self.open.insert(uid, (file, last));
        Ok(Some(known))
    }

    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> Result<()> {
        let stall = self.trouble.stall.swap(0, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(stall));
        if self.trouble.refuse.load(Ordering::Relaxed) != 0 {
            return Err(Error::Protocol("test"));
        }
        let path = self.path(uid, "tape");
        let (file, cursor) = self.open.entry(uid).or_insert_with(|| {
            let file = ok(OpenOptions::new().create(true).append(true).open(path));
            (file, Cursor::default())
        });
        assert!(at >= cursor.at, "a moment stepped back");
        let mut bytes = Vec::new();
        cursor.write(at, &event, &mut bytes)?;
        file.write_all(&bytes).map_err(Error::io("tape"))
    }

    fn heard(&mut self, uid: TerminalUid, until: Moment) {
        // Every event is in its file at once, so this holds after a kill.
        let new = self.path(uid, "heard.new");
        ok(fs::write(&new, until.0.to_string()));
        ok(fs::rename(new, self.path(uid, "heard")));
    }

    fn ended(&mut self, uid: TerminalUid) -> Result<()> {
        self.open.remove(&uid);
        fs::write(self.path(uid, "ended"), "").map_err(Error::io("tape"))
    }
}

fn some_cursor(tape: &Tape) -> Cursor {
    let last = tape.entries.last();
    last.map_or(Cursor::default(), |entry| Cursor {
        at: entry.at,
        seq: entry.seq + 1,
    })
}

/// One terminal's recording.
pub struct Tape {
    pub entries: Vec<Entry>,
    pub ended: bool,
    /// Until when nothing was missing for certain, by the recorder's last word.
    pub heard: u64,
    length: u64,
}

impl Tape {
    pub fn read(path: &Path) -> Self {
        let bytes = ok(fs::read(path));
        let (mut reader, mut cursor) = (Reader::new(&bytes), Cursor::default());
        let (mut entries, mut length) = (Vec::new(), 0);
        while !reader.is_empty()
            && let Ok(decoded) = cursor.read(&mut reader)
        {
            entries.extend(decoded.known());
            length = (bytes.len() - reader.remaining()) as u64;
        }
        let heard = fs::read_to_string(path.with_extension("heard")).unwrap_or_default();
        Self {
            entries,
            ended: path.with_extension("ended").exists(),
            heard: heard.parse().unwrap_or(0),
            length,
        }
    }

    pub fn of_entries(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            ended: false,
            heard: 0,
            length: 0,
        }
    }

    pub fn all(folder: &Path) -> Vec<Self> {
        let mut tapes: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "tape"))
            .map(|entry| Self::read(&entry.path()))
            .collect();
        tapes.sort_by_key(|tape| tape.record().map(|record| record.created));
        tapes
    }

    /// The recording of the terminal at `address`, once it has begun.
    pub fn find(folder: &Path, address: &str) -> Option<Self> {
        let is_it = |tape: &Self| tape.record().is_some_and(|r| r.address == address);
        Self::all(folder).into_iter().find(is_it)
    }

    pub fn of(folder: &Path, address: &str) -> Self {
        Self::find(folder, address).unwrap_or_else(|| panic!("{address} is not recorded"))
    }

    /// Whether it shows `wanted` by now.
    pub fn shows(folder: &Path, address: &str, wanted: &str) -> bool {
        Self::find(folder, address).is_some_and(|tape| tape.text().contains(wanted))
    }

    pub fn record(&self) -> Option<&Record> {
        self.entries.iter().find_map(|entry| match &entry.event {
            Event::Record(record) => Some(&**record),
            _ => None,
        })
    }

    pub fn gaps(&self) -> Vec<Gap> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.event {
                Event::Gap(gap) => Some(*gap),
                _ => None,
            })
            .collect()
    }

    /// The gap of a terminal that was attached too late to say that nothing
    /// came before. On a busy host that happens to any of them.
    pub fn late(&self) -> Option<Gap> {
        let first = self.holes().first().copied();
        first.filter(|gap| gap.cause == GapCause::BeforeRecording)
    }

    /// Gaps that say something may be missing.
    pub fn holes(&self) -> Vec<Gap> {
        let mut gaps = self.gaps();
        gaps.retain(|gap| gap.lines != Some(0));
        gaps
    }

    pub fn paints(&self) -> Vec<PaintReason> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.event {
                Event::Paint { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect()
    }

    pub fn end(&self) -> Option<(Option<i32>, Option<i32>, &str)> {
        self.entries
            .iter()
            .rev()
            .find_map(|entry| match &entry.event {
                Event::Ended {
                    code,
                    signal,
                    reason,
                } => Some((*code, *signal, reason.as_str())),
                _ => None,
            })
    }

    /// Everything the program printed, as it came.
    pub fn output(&self) -> Vec<u8> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.event {
                Event::Output(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .concat()
    }

    /// The text of everything recorded, drawn and printed, in order.
    pub fn text(&self) -> String {
        let mut screen = Replay::new(200, 120);
        let mut text = String::new();
        for entry in &self.entries {
            screen.play(&entry.event);
            if matches!(entry.event, Event::Paint { .. } | Event::Output(_)) {
                text.extend(screen.lines().iter().map(|line| format!("{line}\n")));
            }
        }
        text
    }

    /// What a store would remember of it.
    fn known(&self) -> Known {
        let mut screen = Replay::new(200, 120);
        // From the last drawing on, or from a megabyte before the end: more than
        // that is not left on the screen, and takes seconds to draw.
        let mut bytes = 0;
        let start = self.entries.iter().rposition(|entry| match &entry.event {
            Event::Output(output) => {
                bytes += output.len();
                bytes > 1 << 20
            }
            event => matches!(event, Event::Paint { .. }),
        });
        for (at, entry) in self.entries.iter().enumerate() {
            if at >= start.unwrap_or(0) || matches!(entry.event, Event::Size { .. }) {
                screen.play(&entry.event);
            }
        }
        Known {
            tail: screen.lines(),
            cols: screen.size.0,
            rows: screen.size.1,
            ..Known::default()
        }
    }
}

/// An emulator that shows a recording, apart from the recorder's own.
pub struct Replay {
    term: Term<VoidListener>,
    parser: Processor,
    pub size: (u16, u16),
}

struct Size(u16, u16);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1.into()
    }
    fn screen_lines(&self) -> usize {
        self.1.into()
    }
    fn columns(&self) -> usize {
        self.0.into()
    }
}

impl Replay {
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: 3000,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &Size(cols, rows), VoidListener),
            parser: Processor::new(),
            size: (cols, rows),
        }
    }

    pub fn play(&mut self, event: &Event) {
        match event {
            Event::Output(bytes) => self.parser.advance(&mut self.term, bytes),
            Event::Paint { bytes, .. } => {
                *self = Self::new(self.size.0, self.size.1);
                self.parser.advance(&mut self.term, bytes);
            }
            Event::Size { cols, rows } => {
                self.size = (*cols, *rows);
                self.term.resize(Size(*cols, *rows));
            }
            _ => {}
        }
    }

    /// Logical lines from the history kept to the last one with text.
    pub fn lines(&self) -> Vec<String> {
        let grid = self.term.grid();
        let mut lines = vec![String::new()];
        let first = -i32::try_from(grid.history_size()).unwrap_or(0);
        for line in first..i32::from(self.size.1) {
            let row = &grid[Line(line)];
            for column in 0..grid.columns() {
                let cell = &row[Column(column)];
                let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
                if let Some(last) = lines.last_mut().filter(|_| !cell.flags.intersects(spacer)) {
                    last.push(cell.c);
                }
            }
            if !row[Column(grid.columns() - 1)]
                .flags
                .contains(Flags::WRAPLINE)
            {
                lines.push(String::new());
            }
        }
        for line in &mut lines {
            line.truncate(line.trim_end().len());
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }
}
