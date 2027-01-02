//! What the session has a Herdr 1 host do.
use super::{
    super::{
        arrange::{Agent, Plan},
        shell::{REPORT_KEYS, REPORT_NO_KEYS},
        switched,
    },
    *,
};
use sheprd_client::protocol::{
    SemanticNotification, SemanticNotificationKind as Kind, SemanticNotificationSound as Sound,
};

impl Herdr1 {
    /// Where the host's own typing goes.
    pub(super) fn front(&self) -> Option<String> {
        let popup = self.popup.as_ref().map(|(id, _)| *id);
        popup.or(self.board.focused()).map(str::to_owned)
    }

    /// Does `act` to the program in `pane`, or in front, or records that none
    /// was there.
    fn on_pane(&mut self, pane: Option<&str>, did: &str, act: impl FnOnce(&mut Pane)) {
        let (pane, did) = match pane {
            Some(pane) => (Some(pane.to_owned()), format!("{did} on {pane}")),
            None => (self.front(), did.to_owned()),
        };
        let Some(pane) = pane.filter(|pane| self.program(pane).is_some()) else {
            return self.orders.did(&format!("failed {did}"));
        };
        self.orders.did(&did);
        if let Some(pane) = self.program(&pane) {
            act(pane);
        }
    }

    pub(super) fn perform(&mut self, act: &Act) {
        match act {
            Act::Shell { line, pane, .. } => {
                self.on_pane(pane.as_deref(), &format!("shell {line}"), |pane| {
                    pane.run_from_host(line);
                });
            }
            Act::Print {
                text,
                pane,
                at: Some(at),
                ..
            } => {
                let name = pane.clone().or_else(|| self.front());
                let found = name.and_then(|name| self.program(&name));
                if found.is_some_and(|pane| !pane.has_room(at)) {
                    return self.orders.did("failed print: no such row");
                }
                self.on_pane(pane.as_deref(), "print", |pane| {
                    pane.print_at(text, at);
                });
            }
            Act::Print { text, pane, .. } => {
                self.on_pane(pane.as_deref(), "print", |pane| {
                    pane.print(text);
                });
            }
            Act::Indent { left, .. } => {
                self.on_pane(None, &format!("indent {left}"), |pane| {
                    pane.indent(*left);
                });
            }
            Act::ReportKeys { on, .. } => {
                self.on_pane(None, &switched("report_keys", *on), |pane| {
                    pane.set_mode(if *on { REPORT_KEYS } else { REPORT_NO_KEYS });
                });
            }
            Act::FocusPane { pane, .. } => {
                if self.board.focus_pane(pane).is_err() {
                    return self.orders.did(&format!("failed focus_pane {pane}"));
                }
                self.orders.did(&format!("focus_pane {pane}"));
                return self.publish();
            }
            Act::Popup { show, .. } => self.show_popup(*show),
            Act::Delay { ms, .. } => {
                self.orders.did(&format!("delay {ms}"));
                self.orders.set_delay(*ms);
            }
            Act::Refuse { .. } => {
                self.orders.did("refuse");
                self.orders.refuse_next();
            }
            // Recorded once it takes effect.
            Act::Fault { kind, .. } => match kind {
                FaultKind::SlowDial(ms) => self.orders.set_slow_dial(*ms),
                FaultKind::Silent => {
                    self.orders.did("fault silent");
                    for seat in &mut self.seats {
                        seat.link.silence();
                    }
                }
                kind => self.fault = Some(*kind),
            },
            Act::LetGo { .. } => self.orders.let_go(),
            Act::Drop { .. } => {
                self.orders.did("drop");
                self.orders.up = false;
                self.hang_up();
            }
            Act::Restore { .. } => {
                self.orders.did("restore");
                self.orders.up = true;
            }
            Act::Restart { .. } => {
                self.orders.did("restart");
                self.hang_up();
                self.orders.restarted();
                self.boot += 1;
                self.revision = 1;
                self.begin(Board::new());
            }
            Act::Incompatible { on, .. } => {
                self.orders.did(&switched("incompatible", *on));
                self.orders.incompatible = *on;
                if *on {
                    // A daemon changes its version by starting again.
                    self.hang_up();
                }
            }
            Act::Open { away, .. } => {
                // The gesture's start: nothing is left of the one before, and
                // the connection stays. A command that still waits is done and
                // answered first: later it would change this gesture's board,
                // and without an answer the client sends nothing more.
                self.fault = None;
                while let Some(command) = self.orders.next_early() {
                    self.answer(command);
                }
                self.orders.did("open");
                self.orders.reset();
                self.orders.up = !away;
                self.begin(Board::new());
                self.publish();
                return self.shared.started((self.boot_id(), self.revision));
            }
            Act::Arrange { .. } => {
                self.arrange(act);
                return self.shared.started((self.boot_id(), self.revision));
            }
            Act::Agent { pane, state, .. } => return self.agent(pane, state),
            // The app's own.
            Act::Set { .. }
            | Act::CopyText { .. }
            | Act::CopyImage { .. }
            | Act::Auto { .. }
            | Act::Run { .. }
            | Act::Fill { .. }
            | Act::Select { .. }
            | Act::CallBack { .. }
            | Act::StayHere => {}
        }
        self.dirty = true;
    }

    /// The same programs as on a host that just started, on this board.
    fn begin(&mut self, board: Board) {
        self.board = board;
        self.popup = None;
        self.fault = None;
        self.start_programs();
    }

    fn show_popup(&mut self, show: bool) {
        self.orders.did(&switched("popup", show));
        // A popup that replaces another is another terminal.
        let name = match &self.popup {
            Some(("popup", _)) => "popup2",
            _ => "popup",
        };
        let size = frame::popup_size(self.size);
        self.popup = show.then(|| {
            let prompt = format!("{}/{name}", self.orders.host);
            let pane = Pane::new(&prompt, size.cols, size.rows, &Greeting::default());
            (name, pane)
        });
    }

    fn arrange(&mut self, act: &Act) {
        // `practice::unable` refused every other plan.
        let Some(Ok(plan)) = Plan::of(act) else {
            return self.orders.did("failed arrange");
        };
        self.orders.did("arrange");
        self.board = Board::arranged(&plan);
        self.popup = None;
        self.panes.clear();
        for (pane, greeting) in plan.greetings(self.orders.host) {
            self.open_pane(pane, &greeting);
        }
        self.publish();
    }

    fn agent(&mut self, pane: &str, state: &str) {
        let did = format!("agent {pane} {state}");
        let new = State::parse(state);
        let old = new.map(|new| self.board.set_agent(pane, new));
        let (Some(new), Some(Ok(old))) = (new, old) else {
            return self.orders.did(&format!("failed {did}"));
        };
        self.orders.did(&did);
        self.publish();
        if old != Some(new) {
            self.notify(pane, old, new);
        }
    }

    /// Herdr tells its viewers when an agent waits or has finished, unless
    /// somebody looks at its tab.
    fn notify(&mut self, pane: &str, old: Option<State>, new: State) {
        let (kind, sound, what) = match (old, new) {
            (_, State::Blocked) => (Kind::NeedsAttention, Sound::Request, "needs_attention"),
            (Some(State::Working | State::Blocked), State::Done | State::Idle) => {
                (Kind::Finished, Sound::Done, "finished")
            }
            _ => return,
        };
        let in_front = self.board.tab().is_some_and(|tab| tab.holds(pane));
        let watched = |seat: &Seat| seat.active && seat.focused;
        if in_front && self.seats.iter().any(watched) {
            return self.orders.did(&format!("withheld {what}"));
        }
        if !self.has_viewer() {
            return;
        }
        self.orders.did(&format!("notified {what}"));
        let place = self.board.place_of(pane);
        let message = ServerMessage::SemanticNotification(SemanticNotification {
            kind,
            title: "practice".to_owned(),
            body: None,
            sound: Some(sound),
            agent: self.board.agent_name(pane),
            workspace_id: place.as_ref().map(|(space, _)| space.clone()),
            tab_id: place.map(|(_, tab)| tab),
            pane_id: Some(pane.to_owned()),
            position: None,
        });
        for seat in self.seats.iter_mut().filter(|seat| seat.size.is_some()) {
            Self::send(seat, &message);
        }
    }

    /// Breaks every connection, with the commands that wait on them. The
    /// client takes a socket that closes before the welcome for a daemon too
    /// old to know the protocol, and the app never dials that one again, so a
    /// connection that has not said hello gets its welcome first.
    fn hang_up(&mut self) {
        self.seats.retain(|seat| seat.size.is_none());
        for seat in &mut self.seats {
            seat.dropped = true;
        }
        self.orders.forget(|_| false);
    }
}

/// A new agent's name and kind, by the number of those that were there.
pub(super) fn another(pane: &str, before: usize) -> Agent {
    Agent::new(pane, before + 1)
}

#[cfg(test)]
#[path = "acts_tests.rs"]
mod tests;
