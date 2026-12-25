//! A terminal this iPad only looks at, drawn at the size it has. A pane of
//! the tab in use has pictures too, by the same rules (`pictures/watch.rs`),
//! unless they are off in Settings.
//!
//! The client crate's `CoreTerminal` can observe too, but it lists the host's
//! terminals twice a second for each one, on the thread that reads them, and
//! gives alacritty every size as it is. alacritty_terminal 0.26 cannot hold a
//! wide character in one column: writing one panics, and shrinking a screen
//! that has one never ends and takes all memory. Here the size comes from a
//! list the caller has anyway, and the emulator keeps two columns at least.
use super::{
    pictures::{self, PictureTerminal},
    replay::Replay,
};
use crate::settings::pictures::Switch;
use sheprd_backend::{
    Backend as _, ClientMouseKind, ClientPaneInputEvent, Exit, KeyReporting, Role, ScrollPosition,
    Size, SurfaceUpdate, Terminal, TerminalId,
};
use sheprd_core_client::{
    Attachment, CoreBackend, CoreTerminal, End, Error, Result, WriteGate, wire,
};
use sheprd_terminal::{Emulator, Event, MouseReporting, Scroll};
use std::time::{Duration, Instant};

/// The fewest columns that hold a wide character.
pub(super) const LEAST: u16 = super::screen::LEAST_COLUMNS;
/// How long a synchronized update may hold the screen, as in `CoreTerminal`.
const SYNC: Duration = Duration::from_millis(150);
/// An attach with history that paints nothing for this long is made again
/// without it, as in `CoreTerminal`.
const SILENT: Duration = Duration::from_secs(5);
/// The most cells of history asked for, as in `CoreTerminal`.
const HISTORY_CELLS: u32 = 2_000_000;

/// One attachment and the screen it paints. It never types, resizes or takes
/// the focus.
pub(in crate::core) struct Observer {
    backend: CoreBackend,
    address: String,
    /// The lines of history an attach asks for.
    history: u32,
    attachment: Attachment,
    /// The size the terminal has on its host.
    size: Size,
    /// The listed size it was last painted anew for, while that is not
    /// `size`: a host that keeps listing another one is not asked again.
    asked: Option<Size>,
    emulator: Emulator,
    /// Leaves out what the attach brings of its own.
    replay: Replay,
    ended: Option<End>,
    /// Since when nothing was painted. Until the first bytes the emulator is
    /// blank, which is no screen.
    unpainted: Option<Instant>,
    sync: Option<Instant>,
    /// What was told last.
    keys: Option<KeyReporting>,
    reporting: Option<bool>,
    scroll: Option<ScrollPosition>,
}

fn attach(
    backend: &CoreBackend,
    address: &str,
    (history, size): (u32, Size),
) -> Result<(Attachment, Size)> {
    let attachment = backend.core().attach(&wire::Attach {
        cols: size.cols(),
        rows: size.rows(),
        history: history.min(HISTORY_CELLS / u32::from(size.cols())),
        observe: true,
        terminal: address,
        ..Default::default()
    })?;
    let own = &attachment.terminal;
    let size = Size::new(own.cols, own.rows).unwrap_or(size);
    Ok((attachment, size))
}

/// The size the emulator gets for a terminal of `size`.
fn held(size: Size) -> Size {
    Size::new(size.cols().max(LEAST), size.rows()).unwrap_or(size)
}

fn emulator(size: Size) -> Emulator {
    Emulator::new(held(size), super::history::CORE_SCROLLBACK_LINES)
}

impl Observer {
    /// Watches `address`, with up to `history` lines above its screen. `size`
    /// is only a guess: the host says the terminal's own.
    pub(super) fn attach(
        backend: &CoreBackend,
        address: &str,
        size: Size,
        history: u32,
    ) -> Result<Self> {
        let (attachment, size) = attach(backend, address, (history, size))?;
        Ok(Self {
            backend: backend.clone(),
            address: address.to_owned(),
            history,
            attachment,
            size,
            asked: None,
            emulator: emulator(size),
            replay: Replay::new(size),
            ended: None,
            unpainted: Some(Instant::now()),
            sync: None,
            keys: None,
            reporting: None,
            scroll: None,
        })
    }

    /// The host lists the terminal with `listed` cells. At another size the
    /// screen is painted anew: what the program drew for the new size was
    /// read at the old one.
    pub(super) fn follow(&mut self, listed: Size) -> Result<()> {
        if listed == self.size {
            self.asked = None;
        }
        if listed == self.size || self.asked == Some(listed) || self.ended.is_some() {
            return Ok(());
        }
        self.again(listed)?;
        self.asked = Some(listed);
        Ok(())
    }

    fn again(&mut self, size: Size) -> Result<()> {
        let (attachment, size) = attach(&self.backend, &self.address, (self.history, size))?;
        // Dropping the old one detaches it.
        self.attachment = attachment;
        self.size = size;
        self.emulator = emulator(size);
        self.replay = Replay::new(size);
        self.unpainted = Some(Instant::now());
        self.sync = None;
        (self.keys, self.reporting, self.scroll) = (None, None, None);
        Ok(())
    }

    /// Whether the program would get bytes for `event`: a mouse report, or
    /// the arrow keys a wheel turn is for a pager.
    pub(super) fn wants(&self, event: &ClientPaneInputEvent) -> bool {
        self.ended.is_none() && !self.emulator.encode(event).is_empty()
    }

    fn release_stale_sync(&mut self) {
        if !self.emulator.sync_pending() {
            self.sync = None;
        } else if self.sync.get_or_insert_with(Instant::now).elapsed() >= SYNC {
            self.emulator.end_sync();
            self.sync = None;
        }
    }

    fn updates(&mut self) -> Vec<SurfaceUpdate> {
        let events = self.emulator.take_events().into_iter();
        let mut updates: Vec<_> = events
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
        if self.keys.replace(keys) != Some(keys) {
            updates.push(SurfaceUpdate::KeyReporting(keys));
        }
        let reporting = modes.mouse != MouseReporting::Off;
        if self.reporting.replace(reporting) != Some(reporting) {
            updates.push(SurfaceUpdate::MouseReporting(reporting));
        }
        let metrics = self.emulator.scroll_metrics();
        let scroll = ScrollPosition {
            offset: metrics.offset,
            history: metrics.history,
            rows: metrics.rows,
        };
        if self.scroll.replace(scroll) != Some(scroll) {
            updates.push(SurfaceUpdate::Scroll(scroll));
        }
        match self.emulator.take_damage() {
            sheprd_terminal::Damage::Full(frame) => updates.push(SurfaceUpdate::Frame(frame)),
            damage if damage.is_empty() => {}
            sheprd_terminal::Damage::Rows { rows, cursor } => {
                updates.push(SurfaceUpdate::Rows { cursor, rows });
            }
        }
        updates
    }
}

impl Terminal for Observer {
    type Error = Error;

    /// Only the view moves: a wheel turn scrolls its history.
    fn input(&mut self, event: &ClientPaneInputEvent) -> Result<()> {
        if let ClientPaneInputEvent::Mouse { kind, lines, .. } = event
            && !self.wants(event)
        {
            let lines = i32::from((*lines).max(1));
            match kind {
                ClientMouseKind::ScrollUp => self.emulator.scroll(Scroll::Lines(lines)),
                ClientMouseKind::ScrollDown => self.emulator.scroll(Scroll::Lines(-lines)),
                _ => {}
            }
        }
        Ok(())
    }

    fn resize(&mut self, _: Size) -> Result<()> {
        Ok(())
    }

    fn focus(&mut self, _: bool) -> Result<()> {
        Ok(())
    }

    fn next(&mut self, timeout: Duration) -> Result<Vec<SurfaceUpdate>> {
        match &self.ended {
            Some(End::Lost) => return Err(Error::Lost),
            Some(End::Closed(_)) => return Ok(Vec::new()),
            None => {}
        }
        // A held update is released on time even when no bytes follow it.
        let timeout = self.sync.map_or(timeout, |since| {
            timeout.min(SYNC.saturating_sub(since.elapsed()))
        });
        let chunk = self.attachment.read(timeout)?;
        if let Some(since) = self.unpainted {
            if chunk.bytes.is_empty() && chunk.end.is_none() {
                if self.history > 0 && since.elapsed() >= SILENT {
                    self.history = 0;
                    // Refused, the attachment that is there says why.
                    if let Err(error) = self.again(self.size) {
                        tracing::debug!(%error, "Herdr 2 watched terminal");
                    }
                }
                return Ok(Vec::new());
            }
            self.unpainted = None;
        }
        let shown = if chunk.bytes.is_empty() {
            self.replay.rest()
        } else {
            self.replay.next(&chunk.bytes)
        };
        self.emulator.feed(&shown);
        self.release_stale_sync();
        let mut updates = self.updates();
        match &chunk.end {
            Some(End::Closed(closed)) => updates.push(SurfaceUpdate::Ended(Exit {
                code: closed.exit_code,
            })),
            // What arrived before the loss is still shown; the next call fails.
            Some(End::Lost) if updates.is_empty() => return Err(Error::Lost),
            Some(End::Lost) | None => {}
        }
        self.ended = chunk.end;
        Ok(updates)
    }
}

/// A pane of the tab in use.
pub(in crate::core) enum Attached {
    /// The pinned client's own: this iPad types in it and it has this iPad's
    /// size.
    Own(Box<CoreTerminal>),
    /// It keeps the size it has on the computer.
    Watched(Box<Observer>),
    /// Either of the two, with the pictures its program prints.
    Pictures(Box<PictureTerminal>),
}

impl Attached {
    /// Attaches `id` to type in it, or as an observer to watch it: with
    /// pictures as the setting says, else as if there were none.
    pub(super) fn attach(
        backend: &CoreBackend,
        id: &TerminalId,
        (size, role): (Size, Role),
        pictures: &Switch,
    ) -> Result<Self> {
        if pictures.on() {
            let terminal = pictures::attach(backend, id, size, role)?;
            return Ok(Self::Pictures(Box::new(terminal)));
        }
        Ok(match role {
            Role::Active => Self::Own(Box::new(backend.attach(id, size, role)?)),
            Role::Observer => {
                let lines = super::history::CORE_ATTACH_HISTORY_LINES;
                let observer = Observer::attach(backend, id.as_str(), size, lines)?;
                Self::Watched(Box::new(observer))
            }
        })
    }

    fn watches(&self) -> bool {
        match self {
            Self::Own(_) => false,
            Self::Watched(_) => true,
            Self::Pictures(terminal) => terminal.watches(),
        }
    }

    /// The terminal when this iPad can type in it.
    pub(super) fn own(&mut self) -> Option<&mut Self> {
        (!self.watches()).then_some(self)
    }

    pub(super) fn watched(&mut self) -> Option<&mut Self> {
        self.watches().then_some(self)
    }

    /// Whether the program is known to draw on the alternate screen. The
    /// client library's terminal does not say.
    pub(super) fn alternate_screen(&self) -> bool {
        match self {
            Self::Own(_) => false,
            Self::Watched(observer) => observer.emulator.modes().alt_screen,
            Self::Pictures(terminal) => terminal.alternate_screen(),
        }
    }

    pub(super) fn pictures(&mut self) -> Option<&mut PictureTerminal> {
        match self {
            Self::Own(_) | Self::Watched(_) => None,
            Self::Pictures(terminal) => Some(terminal),
        }
    }

    pub(super) fn input_gated(
        &mut self,
        event: &ClientPaneInputEvent,
    ) -> Result<Option<WriteGate>> {
        match self {
            Self::Own(terminal) => terminal.input_gated(event),
            Self::Watched(_) => Ok(None),
            Self::Pictures(terminal) => terminal.input_gated(event),
        }
    }

    /// `Observer::follow` of a watched terminal.
    pub(super) fn follow(&mut self, listed: Size) -> Result<()> {
        match self {
            Self::Own(_) => Ok(()),
            Self::Watched(observer) => observer.follow(listed),
            Self::Pictures(terminal) => terminal.follow(listed),
        }
    }

    /// `Observer::wants` of a watched terminal.
    pub(super) fn wants(&self, event: &ClientPaneInputEvent) -> bool {
        match self {
            Self::Own(_) => false,
            Self::Watched(observer) => observer.wants(event),
            Self::Pictures(terminal) => terminal.wants(event),
        }
    }
}

impl Terminal for Attached {
    type Error = Error;

    fn input(&mut self, event: &ClientPaneInputEvent) -> Result<()> {
        match self {
            Self::Own(terminal) => terminal.input(event),
            Self::Watched(observer) => observer.input(event),
            Self::Pictures(terminal) => terminal.input(event),
        }
    }

    fn resize(&mut self, size: Size) -> Result<()> {
        match self {
            Self::Own(terminal) => terminal.resize(size),
            Self::Watched(observer) => observer.resize(size),
            Self::Pictures(terminal) => terminal.resize(size),
        }
    }

    fn focus(&mut self, focused: bool) -> Result<()> {
        match self {
            Self::Own(terminal) => terminal.focus(focused),
            Self::Watched(observer) => observer.focus(focused),
            Self::Pictures(terminal) => terminal.focus(focused),
        }
    }

    fn next(&mut self, timeout: Duration) -> Result<Vec<SurfaceUpdate>> {
        match self {
            Self::Own(terminal) => terminal.next(timeout),
            Self::Watched(observer) => observer.next(timeout),
            Self::Pictures(terminal) => terminal.next(timeout),
        }
    }
}

#[cfg(test)]
#[path = "observer_tests.rs"]
mod tests;
