//! Resume an agent that a host restart ended (issues 288 and 1568,
//! `core/resume.rs`).
//!
//! The offer is the first row of the … menu while the focused pane has one,
//! with the whole line it types below it, and one line in the status bar says
//! so once per pane. Nothing is typed until the row is tapped, and then only
//! at an empty prompt (`prompt`), and only the line that was shown. The agent
//! keeps a row in AGENTS while it has an offer; a tap there opens its pane. An
//! agent that yebisu cannot start again is named there and in the status bar
//! alone.
mod prompt;

use crate::{
    app::Smoke,
    core::resume::{Offer, Offers},
    live::Live,
    shell::herdr2_frame::{CoreStatus, session::one_line},
    terminal::InputTarget,
    terminal_input::{self, Destination, GeneratedInput},
};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers};
use prompt::{Line, Prompts, Refused};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use sheprd_core_client::wire::{Status, StatusState};
use std::{collections::BTreeSet, time::Instant};

/// The panes of one connection whose offer the status bar has announced.
#[derive(Debug, Default)]
pub(crate) struct ResumeOfferState {
    generation: u64,
    announced: BTreeSet<String>,
    /// The panes with something typed or pasted here since their last Return:
    /// the command would be added to it.
    lines: BTreeSet<String>,
    prompts: Prompts,
    /// The pane the drawn row is for.
    pub(crate) row: Option<String>,
    /// The line drawn with it.
    shown: Option<&'static str>,
}

impl ResumeOfferState {
    /// The state of connection `generation`; another one's panes are others.
    fn of(&mut self, generation: u64) -> &mut Self {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Default::default()
            };
        }
        self
    }

    /// `input` went to its pane.
    pub(crate) fn sent(&mut self, input: &GeneratedInput) {
        let InputTarget::Pane(pane) = &input.destination.target else {
            return;
        };
        let begun = match &input.event {
            ClientPaneInputEvent::TextCommit(text) => !text.ends_with(['\r', '\n']),
            // A shell keeps even its line breaks on the line.
            ClientPaneInputEvent::Paste(_) => true,
            ClientPaneInputEvent::Key { kind, .. } if *kind == ClientKeyKind::Release => return,
            ClientPaneInputEvent::Key {
                code, modifiers, ..
            } => !ends_line(code, *modifiers),
            ClientPaneInputEvent::Mouse { .. } => return,
        };
        if begun {
            self.begun(&input.destination);
        } else {
            self.of(input.destination.generation).lines.remove(pane);
        }
    }

    #[cfg(test)]
    pub(crate) fn has_begun(&self, pane: &str) -> bool {
        self.lines.contains(pane)
    }

    /// Something is on the line of the pane `at`.
    pub(crate) fn begun(&mut self, at: &Destination) {
        if let InputTarget::Pane(pane) = &at.target {
            self.of(at.generation).lines.insert(pane.clone());
        }
    }
}

/// Return, or Ctrl-C, which gives a new prompt.
fn ends_line(code: &ClientKeyCode, modifiers: u8) -> bool {
    (*code == ClientKeyCode::Enter && modifiers == 0) || interrupts(code, modifiers)
}

/// Ctrl-C.
fn interrupts(code: &ClientKeyCode, modifiers: u8) -> bool {
    const CONTROL: u8 = 1 << 1;
    matches!(code, ClientKeyCode::Char(c) if c.eq_ignore_ascii_case(&'c')) && modifiers == CONTROL
}

fn announcement(offer: &Offer) -> String {
    let ended = format!("{} ended when the host restarted", offer.app);
    match (offer.command(), one_line(&offer.folder).as_str()) {
        (Some(_), _) => format!("{ended} · Resume is in the … menu"),
        (None, "") => ended,
        (None, folder) => format!("{ended} · it ran in {folder}"),
    }
}

/// The cursor's line in `pane`, from a frame of the terminal `at` names.
fn drawn_line(live: &Live, pane: &str, at: &Destination) -> Result<Line, Refused> {
    let same = terminal_input::destination(live, at.generation).as_ref() == Some(at);
    let surface = live.surface.as_ref().filter(|_| same);
    Line::read(surface.ok_or(Refused::Stale)?, pane)
}

/// `statuses` for the sidebar: a terminal with an offer reports nothing any
/// more, so its row would be gone. It is listed under Unknown, the last
/// group, in yebisu's own words. The inbox and the notifications read the
/// host's own statuses and never see it.
pub(crate) fn with_ended(mut statuses: Vec<CoreStatus>, offers: &Offers) -> Vec<CoreStatus> {
    let ended = offers.all();
    if ended.is_empty() {
        return statuses;
    }
    for entry in statuses.iter_mut().filter(|entry| entry.status.is_none()) {
        entry.status = ended.get(&entry.address).map(|offer| Status {
            app: offer.app.clone(),
            kind: None,
            msg: String::new(),
            progress: None,
            state: StatusState::Other,
            title: match offer.command() {
                Some(_) => format!("{} ended, open to resume", offer.app),
                None => format!("{} ended when the host restarted", offer.app),
            },
        });
    }
    statuses
}

impl Smoke {
    /// The focused pane of the drawn Herdr 2 tab and the agent that ran in it
    /// until the host restarted.
    pub(crate) fn resume_offer(&self) -> Option<(String, Offer)> {
        let core = self.terminal.core.as_ref()?;
        if !self.terminal.live.connected || core.resume_offers().is_empty() {
            return None;
        }
        let pane = self.terminal.live.snapshot.as_ref()?;
        let pane = pane.focused_pane_id.clone()?;
        let offer = core.resume_offers().get(&pane)?;
        Some((pane, offer))
    }

    /// `input` left for its terminal.
    pub(crate) fn note_resume_input(&mut self, input: &GeneratedInput) {
        self.shell.resume_offer.sent(input);
        let at = &input.destination;
        let (
            InputTarget::Pane(pane),
            ClientPaneInputEvent::Key {
                code,
                modifiers,
                kind,
                ..
            },
        ) = (&at.target, &input.event)
        else {
            return;
        };
        if *kind == ClientKeyKind::Release || !interrupts(code, *modifiers) {
            return;
        }
        if let Ok(line) = drawn_line(&self.terminal.live, pane, at) {
            let prompts = &mut self.shell.resume_offer.of(at.generation).prompts;
            prompts.cleared(pane, line, Instant::now());
        }
    }

    /// The prompt the shell shows after a Ctrl-C from here.
    fn observe_resume_prompt(&mut self) {
        let Some(at) = &self.terminal.input.destination else {
            return;
        };
        let InputTarget::Pane(pane) = &at.target else {
            return;
        };
        let line = || drawn_line(&self.terminal.live, pane, at).ok();
        let prompts = &mut self.shell.resume_offer.of(at.generation).prompts;
        prompts.observe(pane, line, Instant::now());
    }

    /// Whether `pane` waits at an empty prompt, in the frame on the screen
    /// and in the newest one, when that is not being written just now.
    fn at_empty_prompt(&self, pane: &str, at: &Destination) -> Result<(), Refused> {
        let state = &self.shell.resume_offer;
        let check = |live: &Live| {
            let line = drawn_line(live, pane, at)?;
            state.prompts.check(pane, &line)
        };
        check(&self.terminal.live)?;
        match self.terminal.link.inbox.try_lock() {
            Ok(newest) => check(&newest),
            Err(_) => Ok(()),
        }
    }

    /// Says once per pane that it has an offer.
    pub(crate) fn poll_resume_offer(&mut self, cx: &mut Context<Self>) {
        self.observe_resume_prompt();
        let Some((pane, offer)) = self.resume_offer() else {
            return;
        };
        let state = self.shell.resume_offer.of(self.terminal.link.generation);
        if state.announced.insert(pane) {
            self.notifications.set_status(announcement(&offer));
            cx.notify();
        }
    }

    /// The offer the menu draws now: the row's label and the line it types. A
    /// tap accepts this pane's and no other's.
    pub(crate) fn resume_row(&mut self) -> Option<(&'static str, &'static str)> {
        let offer = self.resume_offer();
        let offer = offer.and_then(|(pane, o)| Some((pane, (o.label()?, o.command()?))));
        let state = self.shell.resume_offer.of(self.terminal.link.generation);
        let (pane, row) = offer.unzip();
        state.row = pane;
        state.shown = row.map(|(_, command)| command);
        row
    }

    /// The menu's row: types the agent's command into the pane it was
    /// offered for, then Return. The offer is spent only when the terminal
    /// takes typing now and waits at an empty prompt, so a refused tap can be
    /// repeated. Text typed elsewhere after the newest frame is not seen.
    pub(crate) fn accept_resume_offer(&mut self) {
        let Some((pane, offer)) = self.resume_offer() else {
            return;
        };
        self.handoff.resume_typing();
        self.refresh_terminal_input();
        let generation = self.terminal.link.generation;
        let state = self.shell.resume_offer.of(generation);
        if state.row.as_ref() != Some(&pane) {
            // The focus moved after the row was drawn.
            self.terminal.live.status = "Not resumed: another pane has the focus".into();
            return;
        }
        if state.shown.is_none() || state.shown != offer.command() {
            // Another agent ended there after the row was drawn.
            self.terminal.live.status = "Not resumed: open the menu again".into();
            return;
        }
        if state.lines.contains(&pane) || self.handoff.preparing {
            self.terminal.live.status = "Not resumed: clear the terminal's line first".into();
            return;
        }
        let input = &self.terminal.input;
        let here = input.destination.as_ref().is_some_and(
            |destination| matches!(&destination.target, InputTarget::Pane(id) if *id == pane),
        );
        if !here
            || !input.ready
            || !input.composition.text.is_empty()
            || input.requires_gesture()
            || input.held_until_tap().is_some()
            || input.holds_size()
        {
            self.terminal.live.status = "Not resumed: tap the terminal first".into();
            return;
        }
        let core = self.terminal.core.as_ref();
        if let Some(folder) = core.and_then(|core| core.resume_offers().away(&pane)) {
            // The command continues the last conversation of the shell's folder.
            self.terminal.live.status = format!(
                "Not resumed: go to its folder first · {}",
                one_line(&folder)
            );
            return;
        }
        let destination = input.destination.as_ref().ok_or(Refused::Stale);
        if let Err(refused) = destination.and_then(|at| self.at_empty_prompt(&pane, at)) {
            self.terminal.live.status = refused.to_string();
            return;
        }
        let core = self.terminal.core.as_ref();
        let taken = core.and_then(|core| core.resume_offers().take(&pane));
        let Some(command) = taken.and_then(|offer| offer.command()) else {
            return;
        };
        if let Some(command) = self.terminal.input.commit(command) {
            self.send_terminal(command);
        }
        let enter = KeyDownEvent {
            keystroke: Keystroke {
                key: "enter".into(),
                modifiers: Modifiers::none(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        let report_all = self.terminal.input.report_all;
        if let Some(press) = self.terminal.input.key_down(&enter, report_all) {
            self.send_terminal(press);
            if let Some(release) = self.terminal.input.key_up("enter") {
                self.send_terminal(release);
            }
        }
    }
}

#[cfg(test)]
#[path = "resume_offer_tests.rs"]
mod tests;
