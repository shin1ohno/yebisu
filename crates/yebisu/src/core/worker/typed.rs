//! Input between the worker's queue and its terminals (docs/input-core.md).
//! Each names its terminal and goes to that one while it is attached,
//! focused or not; the order of the queue alone decides what came before a
//! switch. What cannot be delivered is counted, never dropped in silence.
use super::{Active, answers::Answered};
use crate::{
    core::{Command, Queued, screen, store::Saved},
    input_target::{Refusals, Target, typed},
    live::CoreLive,
    terminal::InputTarget,
};
use sheprd_backend::{ClientPaneInputEvent, SurfaceUpdate, Terminal as _};
use sheprd_core_client::{CoreBackend, CoreTerminal, Error, WriteGate};
use std::{
    collections::VecDeque,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};
use yebisu_input::Why;

/// How long the tab left last stays attached: what the input core gives back
/// when the place changes, a composition or a release, follows the switch.
const LINGER: Duration = Duration::from_secs(3);
/// Inputs the SDK may hold unwritten. Its queue has 1024 places for all
/// frames, and a size, a focus or a credit without one ends the connection.
const UNWRITTEN: usize = 512;
/// How long a worker told to stop waits for the last input to be written.
const LAST_WRITE: Duration = Duration::from_millis(500);

/// A terminal of the tab left last.
struct Left {
    id: String,
    terminal: CoreTerminal,
    until: Instant,
}

/// What became of an input.
pub(super) enum Delivery {
    Done,
    /// No room yet: it waits, and everything behind it.
    Full,
    /// Its terminal is not attached, or its program ended.
    Gone,
}

/// The drawn tab: its terminals and the layout that names them.
pub(in crate::core) type Drawn<'a> = (&'a mut Active, Option<&'a Saved>);

pub(in crate::core) struct Typed {
    generation: u64,
    commands: Receiver<Queued>,
    held: Option<Queued>,
    left: Vec<Left>,
    /// The gates of what the SDK took, and whether a person typed it.
    unwritten: VecDeque<(WriteGate, bool)>,
    refused: Arc<Refusals>,
}

impl Typed {
    pub(super) fn new(
        generation: u64,
        commands: Receiver<Queued>,
        refused: &Arc<Refusals>,
    ) -> Self {
        Self {
            generation,
            commands,
            held: None,
            left: Vec::new(),
            unwritten: VecDeque::new(),
            refused: Arc::clone(refused),
        }
    }

    /// The next command, in the order they were sent.
    pub(super) fn next(&mut self) -> Option<Queued> {
        self.held.take().or_else(|| self.commands.try_recv().ok())
    }

    /// Hands `command`'s input to its terminal. False when there is no room:
    /// the caller takes no other command in this pass.
    pub(super) fn input(
        &mut self,
        drawn: Drawn<'_>,
        (target, event): (Target, ClientPaneInputEvent),
        serial: u64,
    ) -> crate::Result<bool> {
        match self.deliver(drawn, &target, &event)? {
            Delivery::Done => {}
            Delivery::Gone => {
                if typed(&event) {
                    self.refused.note(Why::TerminalGone);
                }
            }
            Delivery::Full => {
                self.held = Some(Queued {
                    command: Command::Input(target, event),
                    serial,
                });
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn deliver(
        &mut self,
        drawn: Drawn<'_>,
        target: &Target,
        event: &ClientPaneInputEvent,
    ) -> crate::Result<Delivery> {
        self.forget_written();
        if self.unwritten.len() >= UNWRITTEN {
            return Ok(Delivery::Full);
        }
        let Some(terminal) = self.terminal(drawn, target) else {
            return Ok(Delivery::Gone);
        };
        // A gate covers the whole event: it is queued once or not at all.
        match terminal.input_gated(event) {
            Ok(gate) => {
                self.unwritten.extend(gate.map(|gate| (gate, typed(event))));
                Ok(Delivery::Done)
            }
            Err(Error::Busy) => Ok(Delivery::Full),
            Err(error) => Err(error.into()),
        }
    }

    /// Types a paste's path. `None`: its terminal is gone, or its program
    /// takes nothing. The caller tells the person.
    pub(in crate::core) fn paste(
        &mut self,
        drawn: Drawn<'_>,
        target: &Target,
        path: String,
    ) -> Result<Option<WriteGate>, Error> {
        let Some(terminal) = self.terminal(drawn, target) else {
            return Ok(None);
        };
        let gate = terminal.input_gated(&ClientPaneInputEvent::Paste(path))?;
        self.unwritten
            .extend(gate.clone().map(|gate| (gate, false)));
        Ok(gate)
    }

    /// The attached terminal `target` names.
    pub(in crate::core) fn terminal<'a>(
        &'a mut self,
        (active, saved): Drawn<'a>,
        target: &Target,
    ) -> Option<&'a mut CoreTerminal> {
        let InputTarget::Pane(id) = &target.target else {
            return None;
        };
        if target.generation != self.generation || target.boot != screen::boot(self.generation) {
            return None;
        }
        let shown = saved.and_then(|saved| saved.ids.iter().position(|pane| pane.as_str() == id));
        match shown {
            Some(index) => active
                .screens
                .get(index)
                .is_some_and(|screen| !screen.ended)
                .then(|| active.terminals.get_mut(index))
                .flatten(),
            None => self
                .left
                .iter_mut()
                .find(|left| left.id == *id)
                .map(|left| &mut left.terminal),
        }
    }

    /// Before a switch attaches: only the tab left last stays, and none of
    /// its terminals is attached twice.
    pub(super) fn before_switch(&mut self) {
        self.left.clear();
    }

    /// `next` takes the place of `active`, which showed the panes `ids`;
    /// `shown` is its layout. The panes that are gone from it linger.
    pub(super) fn switch(
        &mut self,
        (active, ids): (&mut Active, &[String]),
        next: Active,
        shown: Option<&Saved>,
    ) -> crate::Result<()> {
        let old = std::mem::replace(active, next);
        let until = Instant::now() + LINGER;
        for ((mut terminal, screen), id) in old.terminals.into_iter().zip(old.screens).zip(ids) {
            let again = shown.is_some_and(|shown| shown.ids.iter().any(|pane| pane.as_str() == id));
            if screen.ended || again {
                continue;
            }
            // Its program is told now that the person left, not when it is
            // let go.
            terminal.focus(false)?;
            self.left.push(Left {
                id: id.clone(),
                terminal,
                until,
            });
        }
        Ok(())
    }

    /// Lets go of terminals left long enough ago, or whose program ended.
    /// `needed` keeps one longer. True when one went.
    pub(super) fn release(
        &mut self,
        now: Instant,
        needed: impl Fn(&str) -> bool,
    ) -> crate::Result<bool> {
        let before = self.left.len();
        for mut left in std::mem::take(&mut self.left) {
            let ended = match left.terminal.next(Duration::ZERO) {
                Ok(updates) => updates
                    .iter()
                    .any(|update| matches!(update, SurfaceUpdate::Ended(_))),
                Err(Error::Lost) => return Err(Error::Lost.into()),
                // A first paint that never came matters to nobody here.
                Err(_) => true,
            };
            if !ended && (now < left.until || needed(&left.id)) {
                self.left.push(left);
            }
        }
        Ok(self.left.len() != before)
    }

    /// The part of a publication the input core reads.
    pub(super) fn live(
        &self,
        active: &Active,
        saved: Option<&Saved>,
        answers: Answered,
    ) -> CoreLive {
        let ids = saved.map_or(&[][..], |saved| &saved.ids);
        let shown = ids
            .iter()
            .zip(&active.screens)
            .filter(|(_, screen)| !screen.ended)
            .map(|(id, _)| id.as_str().to_owned());
        let focused = saved.and_then(|saved| active.screens.get(saved.active));
        CoreLive {
            published: true,
            answered: answers.answered,
            led: answers.led,
            attached: Some(Arc::new(
                shown
                    .chain(self.left.iter().map(|left| left.id.clone()))
                    .collect(),
            )),
            first_frame: focused.is_some_and(|screen| !screen.ended && screen.frame.is_none()),
        }
    }

    /// The connection is given up. What was typed before still goes out: the
    /// input that waits here, then what the SDK has not written. Closing
    /// drops what is written and not read, so the core is asked something
    /// behind it: its answer says that it has read the rest.
    pub(super) fn last(&mut self, backend: &CoreBackend, (active, saved): Drawn<'_>) {
        let deadline = Instant::now() + LAST_WRITE;
        let mut sent = false;
        while Instant::now() < deadline {
            self.forget_written();
            sent |= !self.unwritten.is_empty();
            let Some(next) = self.next() else {
                if self.unwritten.is_empty() {
                    if sent && let Err(error) = backend.core().list(false) {
                        tracing::debug!(%error, "Herdr 2 last input unconfirmed");
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let (Command::Input(target, event), serial) = (next.command, next.serial) else {
                continue;
            };
            sent = true;
            match self.input((&mut *active, saved), (target, event), serial) {
                Ok(true) => {}
                Ok(false) => std::thread::sleep(Duration::from_millis(1)),
                Err(_) => return,
            }
        }
    }

    fn forget_written(&mut self) {
        while self
            .unwritten
            .front()
            .is_some_and(|(gate, _)| gate.is_finished())
        {
            self.count_lost();
        }
    }
    /// Takes the oldest gate, and counts its input when it was not written.
    fn count_lost(&mut self) {
        if let Some((gate, typed)) = self.unwritten.pop_front()
            && typed
            && gate.state() != sheprd_core_client::Delivery::Written
        {
            self.refused.note(Why::TerminalGone);
        }
    }
}

/// The worker ends: what it still had goes nowhere.
impl Drop for Typed {
    fn drop(&mut self) {
        while !self.unwritten.is_empty() {
            self.count_lost();
        }
        while let Some(queued) = self.next() {
            if let Command::Input(_, event) = &queued.command
                && typed(event)
            {
                self.refused.note(Why::TerminalGone);
            }
        }
    }
}
