//! One attached Herdr 2 terminal, emulated here: its raw output becomes
//! cells, and semantic input becomes bytes for its program's modes.
//!
//! Modeled on the fork's `CoreTerminal` (`PROVENANCE.tsv`), which keeps its
//! emulator to itself. The worker needs two more things of it: when to look
//! again though no bytes come ([`CoreTerminal::deadline`]), and the modes the
//! screen it just read was drawn under ([`CoreTerminal::modes`]). The app
//! only ever attaches as the active viewer, so the observer's half is gone.
use super::backend::{Attachment, Backend};
use sheprd_backend::{
    ClientMouseKind, ClientPaneInputEvent, Exit, KeyReporting, ScrollPosition, Size, SurfaceUpdate,
    TerminalId,
};
use sheprd_core_client::{End, Error, Result, WriteGate, wire::Attach};
use sheprd_terminal::{
    Damage, Emulator, Event, MAX_SCROLLBACK_CELLS, MAX_SCROLLBACK_LINES, MouseReporting, Scroll,
};
use std::time::{Duration, Instant};

/// How long a synchronized update (DEC 2026) may hold the screen before it
/// is shown anyway, as terminals bound it.
const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
/// How long the first paint may take before the terminal is attached once
/// more, without history.
const FIRST_PAINT_TIMEOUT: Duration = Duration::from_secs(5);
/// The core's own bounds of a history replay.
const MAX_REPLAY_LINES: usize = 10_000;
const MAX_REPLAY_CELLS: usize = 2_000_000;

/// The modes that say whether typed text will be echoed (`live::TypingHint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Modes {
    pub(super) bracketed_paste: bool,
    pub(super) alternate_screen: bool,
}

/// The wait for the bytes an attach with history starts with.
struct FirstPaint {
    backend: Backend,
    id: TerminalId,
    deadline: Instant,
    /// The terminal was attached a second time already.
    retry: bool,
}

pub(crate) struct CoreTerminal {
    attachment: Attachment,
    emulator: Emulator,
    end: Option<End>,
    first_paint: Option<FirstPaint>,
    first_paint_timed_out: bool,
    /// Bytes came: the emulator shows the program, not an empty screen.
    painted: bool,
    /// The key events the program asked for when the view was last told.
    keys: Option<KeyReporting>,
    /// Whether the program read the mouse when the view was last told.
    reporting: Option<bool>,
    /// Where the view was in history when it was last told.
    scroll: Option<ScrollPosition>,
    scrollback: usize,
    /// When the synchronized update the emulator holds began.
    sync_since: Option<Instant>,
}

/// The rows of history to ask for, within what this side keeps and the core
/// replays.
fn history_rows(requested: u32, scrollback: usize, width: u16) -> u32 {
    let width = usize::from(width).max(1);
    let rows = usize::try_from(requested)
        .unwrap_or(usize::MAX)
        .min(scrollback)
        .min(MAX_SCROLLBACK_LINES)
        .min(MAX_SCROLLBACK_CELLS / width)
        .min(MAX_REPLAY_LINES)
        .min(MAX_REPLAY_CELLS / width);
    u32::try_from(rows).unwrap_or(requested)
}

impl Backend {
    /// Attaches to a terminal at `size`. Blocking: worker threads only.
    pub(crate) fn attach(&self, id: &TerminalId, size: Size) -> Result<CoreTerminal> {
        let history = history_rows(self.history(), self.scrollback(), size.cols());
        let attachment = open(self, id, size, history)?;
        Ok(CoreTerminal {
            attachment,
            emulator: Emulator::new(size, self.scrollback()),
            end: None,
            first_paint: (history > 0).then(|| FirstPaint {
                backend: self.clone(),
                id: id.clone(),
                deadline: Instant::now() + FIRST_PAINT_TIMEOUT,
                retry: false,
            }),
            first_paint_timed_out: false,
            painted: false,
            keys: None,
            reporting: None,
            scroll: None,
            scrollback: self.scrollback(),
            sync_since: None,
        })
    }
}

fn open(backend: &Backend, id: &TerminalId, size: Size, history: u32) -> Result<Attachment> {
    backend.open(&Attach {
        cols: size.cols(),
        history,
        rows: size.rows(),
        terminal: id.as_str(),
        ..Attach::default()
    })
}

impl CoreTerminal {
    /// The modes the screen of the last `next` was drawn under: a program's
    /// change of them inside a synchronized update waits with its cells.
    /// `None` until the first paint, which brings them.
    pub(super) fn modes(&self) -> Option<Modes> {
        let modes = self.emulator.modes();
        self.painted.then_some(Modes {
            bracketed_paste: modes.bracketed_paste,
            alternate_screen: modes.alt_screen,
        })
    }

    /// When `next` has something to do even if no bytes come: a held update
    /// to release, or a first paint that is overdue.
    pub(super) fn deadline(&self) -> Option<Instant> {
        if self.end.is_some() {
            return None;
        }
        let sync = self.sync_since.map(|since| since + SYNC_TIMEOUT);
        let paint = self.first_paint.as_ref().map(|paint| paint.deadline);
        sync.into_iter().chain(paint).min()
    }

    /// Encodes semantic input with the same mode and scroll behavior as `input`.
    pub(crate) fn input_gated(
        &mut self,
        input: &ClientPaneInputEvent,
    ) -> Result<Option<WriteGate>> {
        let bytes = self.input_bytes(input);
        if bytes.is_empty() {
            return Ok(None);
        }
        self.attachment.write_gated(&bytes).map(Some)
    }

    fn input_bytes(&mut self, input: &ClientPaneInputEvent) -> Vec<u8> {
        let bytes = self.emulator.encode(input);
        if bytes.is_empty() {
            if let ClientPaneInputEvent::Mouse { kind, lines, .. } = input {
                let lines = i32::from((*lines).max(1));
                match kind {
                    ClientMouseKind::ScrollUp => self.emulator.scroll(Scroll::Lines(lines)),
                    ClientMouseKind::ScrollDown => self.emulator.scroll(Scroll::Lines(-lines)),
                    _ => {}
                }
            }
            return Vec::new();
        }
        if !matches!(input, ClientPaneInputEvent::Mouse { .. })
            && self.emulator.scroll_metrics().offset > 0
        {
            self.emulator.scroll(Scroll::Bottom);
        }
        bytes
    }

    fn release_stale_sync(&mut self) {
        if !self.emulator.sync_pending() {
            self.sync_since = None;
            return;
        }
        let since = *self.sync_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= SYNC_TIMEOUT {
            self.emulator.end_sync();
            self.sync_since = None;
        }
    }

    /// Nothing was painted in time: attaches again without history, once.
    fn attach_again(&mut self, paint: FirstPaint) -> Result<()> {
        if paint.retry {
            self.first_paint_timed_out = true;
            return Err(Error::FirstPaintTimeout);
        }
        self.attachment.close();
        let size = self.emulator.size();
        self.attachment = open(&paint.backend, &paint.id, size, 0)?;
        self.emulator = Emulator::new(size, self.scrollback);
        self.painted = false;
        self.keys = None;
        self.reporting = None;
        self.scroll = None;
        self.sync_since = None;
        self.first_paint = Some(FirstPaint {
            deadline: Instant::now() + FIRST_PAINT_TIMEOUT,
            retry: true,
            ..paint
        });
        Ok(())
    }
}

impl sheprd_backend::Terminal for CoreTerminal {
    type Error = Error;

    /// A wheel turn the program does not read scrolls this view's history.
    /// Typing returns the view to the live screen.
    fn input(&mut self, input: &ClientPaneInputEvent) -> Result<()> {
        let bytes = self.input_bytes(input);
        self.attachment.write(&bytes)
    }

    fn resize(&mut self, size: Size) -> Result<()> {
        self.emulator.resize(size);
        self.attachment.resize(size.cols(), size.rows())
    }

    /// The core reports focus to programs that asked for it.
    fn focus(&mut self, focused: bool) -> Result<()> {
        self.attachment.focus(focused)
    }

    fn next(&mut self, timeout: Duration) -> Result<Vec<SurfaceUpdate>> {
        if self.first_paint_timed_out {
            return Err(Error::FirstPaintTimeout);
        }
        match &self.end {
            Some(End::Lost) => return Err(Error::Lost),
            Some(End::Closed(_)) => return Ok(Vec::new()),
            None => {}
        }
        // A held update is released on time even when no bytes follow it.
        let timeout = self.deadline().map_or(timeout, |at| {
            timeout.min(at.saturating_duration_since(Instant::now()))
        });
        let chunk = self.attachment.read(timeout)?;
        if !chunk.bytes.is_empty() || chunk.end.is_some() {
            self.first_paint = None;
        } else if let Some(paint) = self
            .first_paint
            .take_if(|paint| Instant::now() >= paint.deadline)
        {
            self.attach_again(paint)?;
            return Ok(Vec::new());
        }
        self.painted |= !chunk.bytes.is_empty();
        self.emulator.feed(&chunk.bytes);
        self.release_stale_sync();
        let mut updates: Vec<SurfaceUpdate> = self
            .emulator
            .take_events()
            .into_iter()
            .map(|event| match event {
                Event::Bell { .. } => SurfaceUpdate::Bell,
                Event::Title(title) => SurfaceUpdate::Title(title.unwrap_or_default()),
            })
            .collect();
        let modes = self.emulator.modes();
        let keys = KeyReporting {
            every_key: modes.reports_every_key(),
            releases: modes.reports_key_releases(),
        };
        if self.keys != Some(keys) {
            self.keys = Some(keys);
            updates.push(SurfaceUpdate::KeyReporting(keys));
        }
        let reporting = modes.mouse != MouseReporting::Off;
        if self.reporting != Some(reporting) {
            self.reporting = Some(reporting);
            updates.push(SurfaceUpdate::MouseReporting(reporting));
        }
        let metrics = self.emulator.scroll_metrics();
        let scroll = ScrollPosition {
            offset: metrics.offset,
            history: metrics.history,
            rows: metrics.rows,
        };
        if self.scroll != Some(scroll) {
            self.scroll = Some(scroll);
            updates.push(SurfaceUpdate::Scroll(scroll));
        }
        match self.emulator.take_damage() {
            Damage::Full(frame) => updates.push(SurfaceUpdate::Frame(frame)),
            damage if damage.is_empty() => {}
            Damage::Rows { rows, cursor } => updates.push(SurfaceUpdate::Rows { cursor, rows }),
        }
        match chunk.end {
            Some(End::Closed(closed)) => {
                updates.push(SurfaceUpdate::Ended(Exit {
                    code: closed.exit_code,
                }));
                self.end = Some(End::Closed(closed));
            }
            // What arrived before the loss is still shown; the next call fails.
            Some(End::Lost) if updates.is_empty() => return Err(Error::Lost),
            Some(End::Lost) => self.end = Some(End::Lost),
            None => {}
        }
        Ok(updates)
    }
}

#[cfg(test)]
impl CoreTerminal {
    fn expire_first_paint(&mut self) {
        if let Some(paint) = &mut self.first_paint {
            paint.deadline = Instant::now();
        }
    }
}

#[cfg(all(test, unix))]
#[path = "terminal_tests.rs"]
mod tests;
