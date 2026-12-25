//! A recording run through the emulator once: every screen the server had
//! and every key, ready to replay behind any network.

use crate::{
    Result,
    recording::{Entry, Header, Note, Recording, Tty},
    screens::{ScreenModes, Timeline},
};
use sheprd_backend::{ClientPaneInputEvent, Size};
use sheprd_terminal::Emulator;
use yebisu_predict::Key;

/// How long the app lets a synchronized update (DEC 2026) hold the screen
/// (`SYNC_TIMEOUT` of sheprd-core-client).
pub const SYNC_TIMEOUT: u64 = 150_000;

/// Fewer characters than this can be on a screen by chance.
pub const SHORTEST_SECRET: usize = 3;
/// Rows of history the app keeps.
const SCROLLBACK: usize = 10_000;

#[derive(Clone, Debug)]
pub struct Typed {
    /// When the program was given the key.
    pub t: u64,
    pub event: ClientPaneInputEvent,
    /// The engine's key; `None` for events it is not told about.
    pub key: Option<Key>,
    pub note: Note,
    /// The terminal's flags as the key was written.
    pub tty: Option<Tty>,
}

impl Typed {
    /// Nothing typed here may be shown before the server shows it.
    pub fn is_secret(&self) -> bool {
        self.note.secret || self.tty.is_some_and(Tty::is_password_prompt)
    }
}

#[derive(Debug)]
pub struct Session {
    pub header: Header,
    pub timeline: Timeline,
    pub keys: Vec<Typed>,
    /// Foreground process names and when the server reported them.
    pub programs: Vec<(u64, String)>,
    /// The server's own final screen.
    pub last_screen: Option<Vec<String>>,
}

/// Feeds output and turns it into screens. The recorder and the replay use
/// the same rules, so both end on the same screen.
#[derive(Debug)]
pub struct Reader {
    pub emulator: Emulator,
    sync_since: Option<u64>,
}

impl Reader {
    pub fn new(size: Size) -> Self {
        Self {
            emulator: Emulator::new(size, SCROLLBACK),
            sync_since: None,
        }
    }

    /// When a held synchronized update must be shown.
    pub fn sync_deadline(&self) -> Option<u64> {
        self.sync_since.map(|since| since + SYNC_TIMEOUT)
    }

    /// Shows a synchronized update that was held too long by `t`. Returns
    /// when it was shown.
    pub fn release(&mut self, t: u64) -> Option<u64> {
        let due = self.sync_deadline().filter(|due| *due <= t)?;
        self.emulator.end_sync();
        self.sync_since = None;
        Some(due)
    }

    pub fn feed(&mut self, t: u64, bytes: &[u8]) {
        self.emulator.feed(bytes);
        if !self.emulator.sync_pending() {
            self.sync_since = None;
        } else if self.sync_since.is_none() {
            self.sync_since = Some(t);
        }
    }

    pub fn show(&mut self, t: u64, timeline: &mut Timeline) {
        let modes = self.emulator.modes();
        timeline.push(
            t,
            &self.emulator.take_damage(),
            ScreenModes {
                bracketed_paste: modes.bracketed_paste,
                alternate_screen: modes.alt_screen,
            },
        );
    }
}

impl Session {
    /// Runs of characters typed in steps marked secret, with their keys.
    pub fn secrets(&self) -> Vec<(usize, String)> {
        let mut runs: Vec<(usize, u32, String)> = Vec::new();
        for (index, key) in self.keys.iter().enumerate() {
            let Some(Key::Text(text)) = key.key.as_ref().filter(|_| key.note.secret) else {
                continue;
            };
            match runs.last_mut() {
                Some((last, step, run)) if *last + 1 == index && *step == key.note.step => {
                    *last = index;
                    run.push_str(text);
                }
                _ => runs.push((index, key.note.step, text.clone())),
            }
        }
        runs.into_iter()
            .map(|(last, _, run)| (last, run))
            .filter(|(_, run)| run.chars().count() >= SHORTEST_SECRET)
            .collect()
    }

    pub fn new(recording: &Recording) -> Result<Self> {
        let mut header = recording.header.clone();
        header.busy_ms = header.busy_ms.or_else(|| recording.lateness());
        let mut reader = Reader::new(Size::new(header.cols, header.rows)?);
        let mut timeline = Timeline::new(header.cols, header.rows);
        let (mut keys, mut programs) = (Vec::new(), Vec::new());
        let (mut tty, mut last_screen) = (None, None);
        for entry in &recording.entries {
            if let Some(due) = reader.release(entry.time()) {
                reader.show(due, &mut timeline);
            }
            match entry {
                Entry::Output { t, bytes } => {
                    reader.feed(*t, bytes);
                    reader.show(*t, &mut timeline);
                }
                Entry::Input { t, event, note } => keys.push(Typed {
                    t: *t,
                    event: event.clone(),
                    key: yebisu_predict::herdr::key(event),
                    note: *note,
                    tty,
                }),
                Entry::Size { t, cols, rows } => {
                    reader.emulator.resize(Size::new(*cols, *rows)?);
                    reader.show(*t, &mut timeline);
                }
                Entry::Tty { tty: now, .. } => tty = Some(*now),
                Entry::Foreground { t, name } => programs.push((*t, name.clone())),
                Entry::Screen { rows, .. } => last_screen = Some(rows.clone()),
            }
        }
        if let Some(due) = reader.release(u64::MAX) {
            reader.show(due, &mut timeline);
        }
        // A typed character that no screen shows still has to be itself.
        for key in &keys {
            if let Some(Key::Text(text)) = &key.key {
                for c in text.chars() {
                    timeline.symbols.intern(c.encode_utf8(&mut [0; 4]));
                }
            }
        }
        Ok(Self {
            header,
            timeline,
            keys,
            programs,
            last_screen,
        })
    }
}
