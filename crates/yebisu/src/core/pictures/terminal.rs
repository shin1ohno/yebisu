// Modified from shin1ohno/herdr-gpui crates/sheprd-core-client/src/backend/terminal.rs at 23a1c60596547623b9cd06d712ae5790bb50fd8a
//! An attached herdr-core terminal with the pictures its program prints: the
//! pinned `CoreTerminal`, whose emulator is closed to others, put together
//! again from the same public parts. Input, first paint and the bound of a
//! synchronized update are the pinned one's; a terminal that is only looked
//! at follows the rules of `core/observer.rs` (`watch.rs`).
use super::{board::Board, missing, scanner, scene::Item};
use crate::core::{
    history::{CORE_ATTACH_HISTORY_LINES, CORE_SCROLLBACK_LINES},
    replay::Replay,
};
use sheprd_backend::{
    ClientMouseKind, ClientPaneInputEvent, Exit, KeyReporting, Role, ScrollPosition, Size,
    SurfaceUpdate, TerminalId,
};
use sheprd_core_client::{
    Attachment, Chunk, CoreBackend, End, Error, Result, WriteGate,
    wire::{Attach, Display},
};
use sheprd_terminal::{
    Damage, Emulator, Event, MAX_SCROLLBACK_CELLS, MAX_SCROLLBACK_LINES, MouseReporting, Scroll,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a synchronized update (DEC 2026) may hold the screen before it
/// is shown anyway, as terminals bound it.
const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
const FIRST_PAINT_TIMEOUT: Duration = Duration::from_secs(5);
/// The caps of a replay, as the pinned client asks for one.
const MAX_REPLAY_LINES: usize = 10_000;
const MAX_REPLAY_CELLS: usize = 2_000_000;
/// The first paint, and with it the silence of the graphics answers, is over
/// once nothing came for this long.
const PAINT_QUIET: Duration = Duration::from_millis(250);
/// ... or after this long in a terminal that is never quiet.
const PAINT_MOST: Duration = Duration::from_secs(10);
/// How long one read may carry out graphics commands: each can look at the
/// whole screen, and the other terminals wait meanwhile. What is left goes
/// first in the next read, before more is taken from the host.
const COMMANDS_MOST: Duration = Duration::from_millis(30);
/// Output fed at a time while it has commands in it.
const COMMANDS_STEP: usize = 64;

/// How the first paint of an attachment goes on.
#[derive(Clone, Copy)]
enum Paint {
    /// Nothing came yet; until the deadline, on the second try or not.
    Waiting {
        deadline: Instant,
        retry: bool,
    },
    /// Since when it comes, and when the last of it came.
    Coming {
        since: Instant,
        last: Instant,
    },
    Done,
}

impl Paint {
    fn waiting(retry: bool) -> Self {
        Self::Waiting {
            deadline: Instant::now() + FIRST_PAINT_TIMEOUT,
            retry,
        }
    }

    /// The state after a read that found bytes, or none.
    fn after(self, found: bool, now: Instant) -> Self {
        match self {
            Self::Waiting { .. } if found => Self::Coming {
                since: now,
                last: now,
            },
            Self::Coming { since, last }
                if now.duration_since(if found { since } else { last })
                    >= if found { PAINT_MOST } else { PAINT_QUIET } =>
            {
                Self::Done
            }
            Self::Coming { since, .. } if found => Self::Coming { since, last: now },
            other => other,
        }
    }
}

pub(in crate::core) struct PictureTerminal {
    address: String,
    /// The listed size an observer attached for last, while the host paints
    /// another one (`watch.rs`).
    asked: Option<Size>,
    /// Whether the terminal is one somebody has open.
    answering: bool,
    /// `None` once a second attach failed.
    attachment: Option<Attachment>,
    backend: CoreBackend,
    board: Board,
    /// The cell size in pixels the core was told.
    cell: Option<(u32, u32)>,
    emulator: Emulator,
    end: Option<End>,
    /// Read, but not carried out yet.
    left: Chunk,
    /// The attach asked for history, so it is tried again without.
    replays: bool,
    /// Leaves out what the attach brings of its own.
    replay: Replay,
    /// The key events the program asked for when the view was last told.
    keys: Option<KeyReporting>,
    /// Pictures shown before this attach are missing on its screen.
    lacks: bool,
    paint: Paint,
    pictures: Option<Arc<[Item]>>,
    /// Whether the program read the mouse when the view was last told.
    reporting: Option<bool>,
    role: Role,
    /// Where the view was in history when it was last told.
    scroll: Option<ScrollPosition>,
    shown: Arc<[Item]>,
    /// The size the terminal has on its host, as an observer knows it.
    size: Size,
    /// When the synchronized update held now began.
    sync_since: Option<Instant>,
    timed_out: bool,
}

/// The rows of history to ask for at `width` columns.
fn replay(width: u16) -> u32 {
    let width = usize::from(width).max(1);
    let rows = (CORE_ATTACH_HISTORY_LINES as usize)
        .min(CORE_SCROLLBACK_LINES)
        .min(MAX_SCROLLBACK_LINES)
        .min(MAX_SCROLLBACK_CELLS / width)
        .min(MAX_REPLAY_LINES)
        .min(MAX_REPLAY_CELLS / width);
    u32::try_from(rows).unwrap_or(0)
}

/// `Backend::attach` with pictures, under this app's history policy.
pub(in crate::core) fn attach(
    backend: &CoreBackend,
    id: &TerminalId,
    size: Size,
    role: Role,
) -> Result<PictureTerminal> {
    let history = replay(size.cols());
    let (attachment, emulator, size) = open(backend, id.as_str(), size, role, history)?;
    let mut board = Board::default();
    board.silent = true;
    Ok(PictureTerminal {
        // Not the one in the reply: another machine names its own there.
        address: id.as_str().to_owned(),
        answering: true,
        asked: None,
        attachment: Some(attachment),
        backend: backend.clone(),
        board,
        cell: None,
        emulator,
        end: None,
        left: Chunk::default(),
        replays: history > 0,
        replay: Replay::new(size),
        keys: None,
        lacks: false,
        paint: Paint::waiting(false),
        pictures: Some(Arc::default()),
        reporting: None,
        role,
        scroll: None,
        shown: Arc::default(),
        size,
        sync_since: None,
        timed_out: false,
    })
}

fn open(
    backend: &CoreBackend,
    terminal: &str,
    size: Size,
    role: Role,
    history: u32,
) -> Result<(Attachment, Emulator, Size)> {
    let attachment = backend.core().attach(&Attach {
        cols: size.cols(),
        history,
        observe: role == Role::Observer,
        rows: size.rows(),
        terminal,
        ..Attach::default()
    })?;
    let size = match role {
        Role::Active => size,
        // An observer sees the screen at the size its active viewer set.
        Role::Observer => {
            Size::new(attachment.terminal.cols, attachment.terminal.rows).unwrap_or(size)
        }
    };
    let emulator = Emulator::new(watch::held(size), CORE_SCROLLBACK_LINES);
    Ok((attachment, emulator, size))
}

impl PictureTerminal {
    fn link(&self) -> Result<&Attachment> {
        self.attachment.as_ref().ok_or(Error::Lost)
    }

    /// Encodes semantic input with the same mode and scroll behavior as input().
    pub(in crate::core) fn input_gated(
        &mut self,
        input: &ClientPaneInputEvent,
    ) -> Result<Option<WriteGate>> {
        let bytes = self.input_bytes(input);
        if bytes.is_empty() {
            return Ok(None);
        }
        self.link()?.write_gated(&bytes).map(Some)
    }

    /// The pictures on the screen, when they changed since the last call. The
    /// first paint of an attach always tells them, if only that there are
    /// none: a view that kept the old screen until then has the old ones.
    pub(in crate::core) fn pictures(&mut self) -> Option<Arc<[Item]>> {
        if matches!(self.paint, Paint::Waiting { .. }) {
            return None;
        }
        self.pictures.take()
    }

    /// Whether this attach found that pictures shown before are missing; said
    /// once.
    pub(in crate::core) fn lacks_pictures(&mut self) -> bool {
        std::mem::take(&mut self.lacks)
    }

    /// The size of a cell in pixels: what a picture without a size in cells
    /// takes, and what the core tells programs that ask for it.
    pub(in crate::core) fn set_cell(&mut self, cell: (u32, u32)) -> Result<()> {
        if self.cell == Some(cell) || self.end.is_some() {
            return Ok(());
        }
        self.board.set_cell(cell);
        if self.drives() {
            let display = Display {
                cell: Some([cell.0, cell.1]),
                ..Display::default()
            };
            match self.link()?.facts(&display) {
                Ok(()) => {}
                // Told at the next pass; the next read reports a loss, after
                // what came before it.
                Err(Error::Busy | Error::Lost) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        self.cell = Some(cell);
        Ok(())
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
        if !self.drives() {
            return Vec::new();
        }
        if !matches!(input, ClientPaneInputEvent::Mouse { .. })
            && self.emulator.scroll_metrics().offset > 0
        {
            self.emulator.scroll(Scroll::Bottom);
        }
        self.replay.over();
        bytes
    }

    fn drives(&self) -> bool {
        self.role == Role::Active
    }

    /// Attaches again without history: the paint with it never came.
    fn retry(&mut self) -> Result<()> {
        let size = self.emulator.size();
        // The old one detaches first, as it is dropped.
        self.attachment = None;
        self.replays = false;
        let opened = open(&self.backend, &self.address, size, self.role, 0)?;
        self.begin(opened);
        self.paint = Paint::waiting(true);
        Ok(())
    }

    /// Starts anew with another attachment: a blank screen, not painted yet.
    /// The view keeps what it shows until then.
    fn begin(&mut self, (attachment, emulator, size): (Attachment, Emulator, Size)) {
        self.attachment = Some(attachment);
        self.emulator = emulator;
        self.size = size;
        self.board = Board::default();
        self.board.silent = true;
        self.cell = None;
        self.keys = None;
        self.left = Chunk::default();
        self.replay = Replay::new(size);
        self.pictures = Some(Arc::default());
        self.reporting = None;
        self.scroll = None;
        self.shown = Arc::default();
        self.sync_since = None;
        self.paint = Paint::waiting(false);
    }

    /// Whether a synchronized update still holds the screen back.
    fn holds(&mut self) -> bool {
        if !self.board.held() {
            self.sync_since = None;
            return false;
        }
        let since = *self.sync_since.get_or_insert_with(Instant::now);
        if since.elapsed() < SYNC_TIMEOUT {
            return true;
        }
        self.board.release();
        self.sync_since = None;
        false
    }

    /// Follows the first paint after a read. Once it is over, graphics
    /// commands are answered and missing pictures are known.
    fn painted(&mut self, found: bool) {
        if matches!(self.paint, Paint::Done) {
            return;
        }
        self.paint = self.paint.after(found, Instant::now());
        if matches!(self.paint, Paint::Done) {
            self.hush();
            self.lacks =
                missing::missing(&self.name(), &self.emulator.frame()) && !self.board.shows();
        }
    }

    /// Whether programs that ask about pictures get an answer: what a hidden
    /// terminal is asked stays without one, later too.
    pub(in crate::core) fn set_answering(&mut self, answering: bool) {
        if self.answering != answering {
            self.answering = answering;
            self.hush();
        }
    }

    /// An observer never answers, nor anyone during the first paint.
    fn hush(&mut self) {
        let painted = matches!(self.paint, Paint::Done);
        self.board
            .set_silent(!(painted && self.answering && self.drives()));
    }

    fn name(&self) -> (String, String) {
        (
            self.backend.core().hello().core.id.clone(),
            self.address.clone(),
        )
    }

    /// Sends the answers that are due, behind the input before them.
    fn answer(&mut self) {
        while let Some(answer) = self.board.answer() {
            // An answer that cannot go is no reason to end the session, or to
            // lose what is read already: a program goes on without one, and
            // the next read reports a lost connection.
            if let Err(error) = self.link().and_then(|link| link.write(&answer)) {
                tracing::debug!(%error, "graphics answer not sent");
            }
        }
    }

    /// Runs what was read, as far as its commands leave time for.
    fn feed(&mut self) {
        let since = Instant::now();
        let mut done = 0;
        while done < self.left.bytes.len() {
            let rest = &self.left.bytes[done..];
            let step = if memchr::memmem::find(rest, b"\x1b_G").is_none() {
                rest.len()
            } else if since.elapsed() >= COMMANDS_MOST {
                break;
            } else {
                rest.len().min(COMMANDS_STEP)
            };
            self.board.feed(&mut self.emulator, &rest[..step]);
            done += step;
        }
        self.left.bytes.drain(..done);
    }

    /// Adds what may be drawn now to `updates`.
    fn show(&mut self, updates: &mut Vec<SurfaceUpdate>) {
        if !self.holds() {
            updates.extend(self.updates());
        }
        if let Some(pictures) = self.board.changed() {
            self.shown = pictures.clone();
            self.pictures = Some(pictures);
        }
    }

    /// What changed on the screen since the last call.
    fn updates(&mut self) -> Vec<SurfaceUpdate> {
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
        let mut drawn = match self.emulator.take_damage() {
            Damage::Full(frame) => SurfaceUpdate::Frame(frame),
            damage if damage.is_empty() => return updates,
            Damage::Rows { rows, cursor } => SurfaceUpdate::Rows { cursor, rows },
        };
        self.board.strip(&mut drawn);
        updates.push(drawn);
        updates
    }
}

impl PictureTerminal {
    /// Remembers what is shown, for the attachment after this one: also when
    /// the stream ended, as the terminal may live on (`worker/viewer.rs`).
    fn leave(&self) {
        if !self.shown.is_empty() {
            missing::leave(self.name(), &self.emulator.frame(), &self.shown);
        }
    }
}

impl Drop for PictureTerminal {
    fn drop(&mut self) {
        self.leave();
    }
}

impl sheprd_backend::Terminal for PictureTerminal {
    type Error = Error;

    /// A wheel turn the program does not read scrolls this view's history,
    /// an observer's too. Typing returns the view to the live screen.
    fn input(&mut self, input: &ClientPaneInputEvent) -> Result<()> {
        let bytes = self.input_bytes(input);
        self.link()?.write(&bytes)
    }

    /// An active view sizes the program's terminal. An observer keeps the
    /// size the program draws at.
    fn resize(&mut self, size: Size) -> Result<()> {
        if !self.drives() {
            return Ok(());
        }
        self.emulator.resize(size);
        self.link()?.resize(size.cols(), size.rows())
    }

    /// The core reports focus to programs that asked for it.
    fn focus(&mut self, focused: bool) -> Result<()> {
        if !self.drives() {
            return Ok(());
        }
        self.link()?.focus(focused)
    }

    fn next(&mut self, timeout: Duration) -> Result<Vec<SurfaceUpdate>> {
        if self.timed_out {
            return Err(Error::FirstPaintTimeout);
        }
        match &self.end {
            Some(End::Lost) => return Err(Error::Lost),
            Some(End::Closed(_)) => return Ok(Vec::new()),
            None => {}
        }
        let left = |deadline: Instant| deadline.saturating_duration_since(Instant::now());
        // A held update is released on time even when no bytes follow it.
        let mut timeout = match self.sync_since {
            Some(since) => timeout.min(left(since + SYNC_TIMEOUT)),
            None => timeout,
        };
        if let Paint::Waiting { deadline, retry } = self.paint
            && (self.replays || retry)
        {
            timeout = timeout.min(left(deadline));
        }
        let mut found = !self.left.bytes.is_empty();
        if !found {
            self.left = self.link()?.read(timeout)?;
            found = !self.left.bytes.is_empty();
            self.left.bytes = if found {
                self.replay.next(&self.left.bytes)
            } else {
                self.replay.rest()
            };
        }
        if !found
            && self.left.end.is_none()
            && let Paint::Waiting { deadline, retry } = self.paint
        {
            let late = Instant::now() >= deadline;
            if !self.drives() {
                if late {
                    self.silent();
                }
                // The blank screen before the first paint is none.
                return Ok(Vec::new());
            }
            if late && retry {
                self.timed_out = true;
                return Err(Error::FirstPaintTimeout);
            }
            if late && self.replays {
                self.retry()?;
                return Ok(Vec::new());
            }
        }
        let mut updates = Vec::new();
        // An update that begins here and ends in a later read holds back
        // itself only, not the whole one before it.
        if let Some(at) = scanner::open_update(&self.left.bytes) {
            let mut open = self.left.bytes.split_off(at);
            self.feed();
            if self.left.bytes.is_empty() {
                self.show(&mut updates);
            }
            self.left.bytes.append(&mut open);
        }
        self.feed();
        let end = if self.left.bytes.is_empty() {
            self.left.end.take()
        } else {
            None
        };
        self.painted(found);
        self.board.poll();
        if end.is_none() {
            self.answer();
        } else {
            self.board.release();
        }
        self.show(&mut updates);
        match end {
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

#[path = "watch.rs"]
mod watch;

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
