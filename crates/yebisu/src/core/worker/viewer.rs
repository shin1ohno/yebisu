//! One pane's attachment, and its return.
//!
//! herdr-core can end a stream while its terminal lives on: a kept terminal
//! whose shell was killed starts a new one, and a stream can close for
//! reasons of its own. Such a pane attaches again by itself once a terminal
//! list asked for after the end shows it live. A terminal that cannot be
//! attached at all (its machine is away) keeps its pane, which says so and
//! tries again the same way. Each attach runs on a thread of its own: it may
//! wait 10 s, and the other panes' input must not.
use super::Active;
use crate::{
    core::{
        observer::Attached,
        other_machine,
        pictures::{Item, PictureTerminal},
        screen,
        status::{Seen, StatusMailbox},
        store::Saved,
    },
    settings::pictures::Switch,
    shell::single_pane::ColumnMetrics,
};
use sheprd_backend::{ClientPaneInputEvent, Role, Size, SurfaceUpdate, Terminal, TerminalId};
use sheprd_core_client::{CoreBackend, Error, Result};
use std::{
    sync::{
        Arc,
        mpsc::{self, TryRecvError},
    },
    time::{Duration, Instant},
};

/// The longest wait between two attaches of one pane.
const MAX_WAIT: Duration = Duration::from_secs(60);
/// How long an ended pane of a split waits for a list that says whether its
/// terminal is gone; it closes after that, as it does with no list at all.
pub(super) const CONFIRM: Duration = Duration::from_secs(5);

type Attempt = mpsc::Receiver<Result<Attached>>;

pub(in crate::core) struct Viewer {
    /// `None` for a terminal that could not be attached.
    terminal: Option<Attached>,
    attached: Instant,
    /// When the stream ended, or the last attach failed.
    stopped: Option<Instant>,
    /// Attaches since the stream last lasted `MAX_WAIT`.
    tries: u32,
    attempt: Option<Attempt>,
}

impl Viewer {
    pub(super) fn new(terminal: Attached) -> Self {
        Self {
            terminal: Some(terminal),
            tries: 0,
            ..Self::absent()
        }
    }

    /// A pane whose terminal could not be attached.
    pub(super) fn absent() -> Self {
        Self {
            terminal: None,
            attached: Instant::now(),
            stopped: None,
            tries: 1,
            attempt: None,
        }
    }

    fn attached(&mut self) -> Option<&mut Attached> {
        self.terminal.as_mut()
    }

    /// The terminal when this iPad can type in it.
    pub(super) fn own(&mut self) -> Option<&mut Attached> {
        self.attached()?.own()
    }

    pub(super) fn watched(&mut self) -> Option<&mut Attached> {
        self.attached()?.watched()
    }

    /// The pictures on its screen, when they changed since the last call.
    pub(super) fn pictures(&mut self) -> Option<Arc<[Item]>> {
        self.attached()?.pictures()?.pictures()
    }

    /// Whether its program draws on the alternate screen. False as well when
    /// nobody can tell: with Settings › Display, Pictures: Off the client
    /// library reads the output, and it does not say.
    pub(super) fn alternate_screen(&mut self) -> bool {
        self.attached()
            .is_some_and(|terminal| terminal.alternate_screen())
    }

    /// Whether it was attached again and lacks pictures it showed before.
    pub(super) fn lacks_pictures(&mut self) -> bool {
        let terminal = self.attached().and_then(Attached::pictures);
        terminal.is_some_and(PictureTerminal::lacks_pictures)
    }

    pub(super) fn set_cell(&mut self, cell: (u32, u32)) -> Result<()> {
        let terminal = self.attached().and_then(Attached::pictures);
        terminal.map_or(Ok(()), |terminal| terminal.set_cell(cell))
    }

    pub(super) fn set_answering(&mut self, answering: bool) {
        if let Some(terminal) = self.attached().and_then(Attached::pictures) {
            terminal.set_answering(answering);
        }
    }

    /// When this ended pane's stream stopped: `now` when first asked.
    fn stopped_at(&mut self, now: Instant) -> Instant {
        if let Some(at) = self.stopped {
            return at;
        }
        if now.saturating_duration_since(self.attached) >= MAX_WAIT {
            self.tries = 0;
        }
        self.stopped = Some(now);
        now
    }

    fn failed(&mut self, now: Instant) {
        self.attempt = None;
        self.stopped = Some(now);
        self.tries = self.tries.saturating_add(1);
    }

    /// Whether the ended pane `address` of a split may close: its program is
    /// known to have ended, or nothing says that it still runs.
    pub(super) fn may_close(
        &mut self,
        address: &str,
        exit_code: Option<i32>,
        statuses: Option<&StatusMailbox>,
        now: Instant,
    ) -> bool {
        let Some(statuses) = statuses else {
            return true;
        };
        // A program's own exit; a shell reports a signal as 128 and more.
        if exit_code.is_some_and(|code| (0..=128).contains(&code)) {
            return true;
        }
        let since = self.stopped_at(now);
        match statuses.seen_since(address, since) {
            // A machine that is away lists nothing: its terminal is never
            // judged absent, and the user can close the pane.
            Some(Seen::Gone) => other_machine(address).is_none(),
            Some(Seen::Live) => false,
            Some(Seen::Restarting) | None => {
                self.attempt.is_none() && now.saturating_duration_since(since) >= CONFIRM
            }
        }
    }
}

fn wait(tries: u32) -> Duration {
    match tries {
        0 => Duration::ZERO,
        tries => Duration::from_secs(1 << tries.min(6)).min(MAX_WAIT),
    }
}

fn attach_apart(
    backend: &CoreBackend,
    id: &TerminalId,
    (size, watching): (Size, bool),
    pictures: Switch,
) -> Option<Attempt> {
    let (backend, id) = (backend.clone(), id.clone());
    let (send, attempt) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("yebisu-core-attach".into())
        .spawn(move || {
            // A pane closed meanwhile drops the receiver: this detaches.
            let role = if watching {
                Role::Observer
            } else {
                Role::Active
            };
            let _ = send.send(Attached::attach(&backend, &id, (size, role), &pictures));
        })
        .inspect_err(|error| tracing::warn!(%error, "Herdr 2 attach thread"))
        .ok()
        .map(|_| attempt)
}

/// Attaches again each ended pane whose terminal runs. True when one is back:
/// the caller starts a new epoch and sends the sizes.
pub(super) fn rejoin(
    active: &mut Active,
    saved: &Saved,
    (backend, statuses): (&CoreBackend, &StatusMailbox),
    (size, column): (Size, Option<ColumnMetrics>),
    now: Instant,
) -> crate::Result<bool> {
    // A tab that keeps the computer's size is only watched, as when it was
    // attached: a pane that comes back must not size the terminal there.
    let watching = active.watching();
    let mut back = false;
    let panes = active.terminals.iter_mut().zip(&mut active.screens);
    for (index, ((viewer, screen), id)) in panes.zip(&saved.ids).enumerate() {
        if !screen.ended {
            continue;
        }
        let since = viewer.stopped_at(now);
        if let Some(attempt) = &viewer.attempt {
            match attempt.try_recv() {
                Ok(Ok(terminal)) => {
                    let tries = viewer.tries.saturating_add(1);
                    *viewer = Viewer {
                        tries,
                        ..Viewer::new(terminal)
                    };
                    screen.rejoined();
                    if watching && let Some(sent) = active.sent.get_mut(index) {
                        // One the mouse was in is only watched again.
                        *sent = None;
                    }
                    back = true;
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => viewer.failed(now),
                Err(TryRecvError::Empty) => {}
            }
        } else if now >= since + wait(viewer.tries)
            && statuses.seen_since(id.as_str(), since) == Some(Seen::Live)
        {
            let sizes = screen::sizes(size, saved, column)?;
            let initial = sizes.get(index).copied().flatten().unwrap_or(size);
            viewer.attempt =
                attach_apart(backend, id, (initial, watching), active.pictures.clone());
            if viewer.attempt.is_none() {
                viewer.failed(now);
            }
        }
    }
    Ok(back)
}

/// A pane without an attachment takes nothing and shows its last screen.
impl Terminal for Viewer {
    type Error = Error;

    fn input(&mut self, input: &ClientPaneInputEvent) -> Result<()> {
        self.attached()
            .map_or(Ok(()), |terminal| terminal.input(input))
    }

    fn resize(&mut self, size: Size) -> Result<()> {
        self.attached()
            .map_or(Ok(()), |terminal| terminal.resize(size))
    }

    fn focus(&mut self, focused: bool) -> Result<()> {
        self.attached()
            .map_or(Ok(()), |terminal| terminal.focus(focused))
    }

    fn next(&mut self, timeout: Duration) -> Result<Vec<SurfaceUpdate>> {
        self.attached()
            .map_or(Ok(Vec::new()), |terminal| terminal.next(timeout))
    }
}
