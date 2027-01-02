//! What the session has a Herdr 2 host do.
use super::{
    super::{
        arrange::Plan,
        shell::{REPORT_KEYS, REPORT_NO_KEYS},
        switched,
    },
    *,
};
use yebisu_check::catalog::FaultKind;

impl Herdr2 {
    /// Where the host's own typing goes: the terminal the app last used while
    /// it still shows it, else the first one it shows.
    fn shown(&self) -> String {
        if self.is_shown(&self.front) {
            return self.front.clone();
        }
        let mut open = (self.seats.iter())
            .flat_map(|seat| seat.channels.values())
            .filter(|channel| channel.open)
            .map(|channel| &channel.terminal);
        open.next().unwrap_or(&self.front).clone()
    }

    /// Does `act` to the terminal `pane`, or in front, or records that it has
    /// ended.
    fn on_pane(&mut self, pane: Option<&str>, did: &str, act: impl FnOnce(&mut Pane) -> Vec<u8>) {
        let (address, did) = match pane {
            Some(pane) => (pane.to_owned(), format!("{did} on {pane}")),
            None => (self.shown(), did.to_owned()),
        };
        if self.live(&address).is_err() {
            return self.orders.did(&format!("failed {did}"));
        }
        self.orders.did(&did);
        if let Ok(terminal) = self.live(&address) {
            let printed = act(&mut terminal.pane);
            self.output(&address, &printed);
        }
    }

    pub(super) fn perform(&mut self, act: &Act) {
        match act {
            Act::Shell { line, pane, .. } => {
                self.on_pane(pane.as_deref(), &format!("shell {line}"), |pane| {
                    pane.run_from_host(line)
                });
            }
            Act::Print {
                text,
                pane,
                at: Some(at),
                ..
            } => {
                let name = pane.clone().or_else(|| Some(self.shown()));
                let found =
                    name.and_then(|name| self.live(&name).ok().map(|terminal| &terminal.pane));
                if found.is_some_and(|pane| !pane.has_room(at)) {
                    return self.orders.did("failed print: no such row");
                }
                self.on_pane(pane.as_deref(), "print", |pane| pane.print_at(text, at));
            }
            Act::Print { text, pane, .. } => {
                self.on_pane(pane.as_deref(), "print", |pane| pane.print(text));
            }
            Act::Indent { left, .. } => {
                self.on_pane(None, &format!("indent {left}"), |pane| pane.indent(*left));
            }
            Act::Open { away, .. } => {
                self.anew();
                self.orders.up = !away;
                self.shared.started((String::new(), self.docs.version()));
            }
            Act::Arrange { .. } => {
                self.arrange(act);
                self.shared.started((String::new(), self.docs.version()));
            }
            Act::Agent { pane, state, .. } => self.agent(pane, state),
            Act::ReportKeys { on, .. } => {
                self.on_pane(None, &switched("report_keys", *on), |pane| {
                    pane.set_mode(if *on { REPORT_KEYS } else { REPORT_NO_KEYS })
                });
            }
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
                FaultKind::HoldUpload(ms) => self.orders.hold_upload(*ms),
                FaultKind::LoseUpload => self.orders.lose_upload(),
                FaultKind::Silent => {
                    self.orders.did("fault silent");
                    for seat in &mut self.seats {
                        seat.link.silence();
                    }
                }
                // `practice::unable` refuses them.
                FaultKind::SnapshotFirst | FaultKind::Burst | FaultKind::AckOnly => {}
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
                self.orders.restarted();
                self.restart();
            }
            Act::Incompatible { on, .. } => {
                self.orders.did(&switched("incompatible", *on));
                self.orders.incompatible = *on;
                if *on {
                    // A core changes its version by starting again.
                    self.hang_up();
                }
            }
            // `practice::unable` refuses what a herdr-core cannot do.
            Act::FocusPane { .. }
            | Act::Popup { .. }
            | Act::Fill { .. }
            | Act::Select { .. }
            | Act::CallBack { .. }
            | Act::StayHere
            | Act::Run { .. }
            | Act::Set { .. }
            | Act::CopyText { .. }
            | Act::CopyImage { .. }
            | Act::Auto { .. } => {}
        }
    }

    /// The gesture's start: nothing is left of the one before. The connection
    /// stays, unless the app changed which terminals there are or what the
    /// document says: then the core starts again, and the app finds the first
    /// ones.
    fn anew(&mut self) {
        self.orders.did("open");
        self.orders.reset();
        if self.shared.changed() {
            return self.restart();
        }
        // A view that still waits for its terminal.
        while let Some(Command { link, request }) = self.orders.next_early() {
            self.answer(link, &request, true);
        }
        let host = self.orders.host;
        for address in FIRST {
            if let Ok(terminal) = self.live(address) {
                let name = format!("{host}/{address}");
                let printed = terminal.pane.anew(&name, &Greeting::default());
                self.output(address, &printed);
            }
        }
    }

    /// The first terminals and the first document again. What the session
    /// ordered stays in force: an arrangement starts the core too.
    fn restart(&mut self) {
        self.hang_up();
        let host = self.orders.host;
        let orders = std::mem::replace(&mut self.orders, Orders::new(host));
        let seats = std::mem::take(&mut self.seats);
        // No version comes twice: by it the session knows that the app shows
        // this document and not one of the gesture before.
        let version = self.docs.version() + 1;
        *self = Self::new(host, self.shared.clone());
        (self.orders, self.seats) = (orders, seats);
        self.docs = Docs::new(&FIRST, version);
    }

    /// Breaks every connection, with the commands that wait on them.
    fn hang_up(&mut self) {
        self.seats.iter_mut().for_each(Seat::hang_up);
        self.orders.forget(|_| false);
    }

    /// Writes the plan into the document, as the official app on another
    /// machine would, after the terminals it names have started.
    fn arrange(&mut self, act: &Act) {
        // `practice::unable` refused every other plan.
        let Some(Ok(plan)) = Plan::of(act) else {
            return self.orders.did("failed arrange");
        };
        if self.shared.changed() {
            self.restart();
        }
        self.orders.did("arrange");
        self.shared.set_changed(true);
        let host = self.orders.host;
        for (address, greeting) in plan.greetings(host) {
            if let Ok(terminal) = self.live(&address) {
                let printed = terminal.pane.anew(&format!("{host}/{address}"), &greeting);
                self.output(&address, &printed);
                continue;
            }
            let opened = self.open_terminal(&json!({}), &greeting);
            if let Ok(terminal) = self.live(&opened) {
                let created = record(terminal);
                self.tell("created", Some(&opened), &created);
            }
        }
        for agent in &plan.agents {
            self.report(agent.clone(), State::Idle);
        }
        let (name, version) = self.docs.arrange(&plan);
        self.tell("doc", None, &json!({"name": name, "version": version}));
        // A plan of one pane does not show the second terminal.
        let named: Vec<&String> = (plan.spaces.iter())
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| &tab.panes)
            .collect();
        for address in FIRST {
            if !named.iter().any(|pane| *pane == address) {
                self.end(address, "killed");
            }
        }
    }

    fn agent(&mut self, pane: &str, state: &str) {
        let did = format!("agent {pane} {state}");
        let known = self.terminals.iter().filter(|t| t.agent.is_some()).count();
        let (Some(state), Ok(terminal)) = (State::parse(state), self.live(pane)) else {
            return self.orders.did(&format!("failed {did}"));
        };
        let agent = (terminal.agent.as_ref())
            .map_or_else(|| Agent::new(pane, known + 1), |(agent, _)| agent.clone());
        self.orders.did(&did);
        self.shared.set_changed(true);
        self.report(agent, state);
    }

    /// The agent's report, which every subscriber hears of.
    fn report(&mut self, agent: Agent, state: State) {
        let address = agent.pane.clone();
        let status = status(&agent, state);
        if let Ok(terminal) = self.live(&address) {
            terminal.agent = Some((agent, state));
            let data = json!({"reported": true, "status": status});
            self.tell("status", Some(&address), &data);
        }
    }
}

#[cfg(test)]
#[path = "acts_tests.rs"]
mod tests;
