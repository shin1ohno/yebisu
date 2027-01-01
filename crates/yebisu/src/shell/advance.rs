//! Whose terminal is shown, whose was shown before, and who comes next.
//!
//! An answer to the shown agent can open the next one that waits. Nothing
//! typed for one agent may reach another: a key typed before the change
//! belongs to the old destination and is refused by the connection
//! (`Link::send_verified`, the Herdr 2 worker), and keys typed from the
//! change until the next screen has been in view for a while are dropped here.
use super::{
    HerdrKind,
    answer_pad::Shown,
    attention::Waiting,
    design,
    herdr2_frame::{session, sidebar::CoreRow},
    key_band::bar::Placement,
    sidebar::{
        AgentIdentity,
        model::{AgentLine, HostEntry},
        view::SidebarTap,
    },
};
use crate::{app::Smoke, core::ask::Sent};
use gpui::{Context, Window};
use history::History;
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use std::time::{Duration, Instant};

pub(crate) mod history;
pub(crate) mod keys;
mod title;
pub(crate) use title::HEIGHT as TITLE_HEIGHT;

/// Return after an answer, as after `y`, leaves at least this much of the
/// pause: it was typed for the agent still in view.
const TAIL: Duration = Duration::from_millis(400);
/// An answer that changed nothing for this long is forgotten: the agent was
/// answered elsewhere, and nobody expects the screen to change any more.
const FORGET: Duration = Duration::from_secs(30);
/// An agent that was asked for and did not appear.
const LOST: Duration = Duration::from_secs(6);
/// An answered agent may still be listed as waiting: the list is this old.
const LISTED: Duration = Duration::from_secs(2);
/// The title marks an agent that opened by itself this long.
const MARKED: Duration = Duration::from_millis(1500);

/// What was typed into the shown terminal, as far as advancing cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typed {
    /// The digit of a choice on the screen.
    Choice,
    /// Another digit, `y` or `n`: a whole answer to many programs.
    Letter,
    /// Text that is not sent yet.
    Text,
    /// Return or Escape: whatever was typed is with the agent now.
    Submit,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Step {
    #[default]
    Rest,
    /// The shown agent was answered while it waited.
    Answered {
        agent: AgentIdentity,
        /// Text stands in its prompt that nobody has sent.
        unsent: bool,
        /// A choice the screen named was taken.
        chosen: bool,
        last: Instant,
    },
    /// It works again; `next` opens at `due`.
    Leaving {
        agent: AgentIdentity,
        next: Box<Waiting>,
        due: Instant,
        /// The screen said so before the host did.
        early: bool,
    },
    /// `agent` was asked for. Keys are dropped until it has been in view
    /// since `shown` for the hold.
    Arriving {
        agent: AgentIdentity,
        since: Instant,
        shown: Option<Instant>,
    },
}

/// What a frame knows of the shown terminal.
#[derive(Debug, Default)]
struct Now {
    /// The agent on the terminal; `None` for a shell or no screen.
    agent: Option<AgentIdentity>,
    waits: bool,
    /// Its screen names no choices any more, `None` when nobody looked.
    choices_gone: Option<bool>,
    /// The agents that wait elsewhere, longest first.
    others: Vec<Waiting>,
}

#[derive(Debug, Default)]
pub(crate) struct AdvanceState {
    step: Step,
    /// The shown agent as the sidebar lists it.
    line: Option<AgentLine>,
    waits: bool,
    /// Every agent that waits, longest first, and those the user can go to.
    everyone: Vec<Waiting>,
    waiting: Vec<AgentIdentity>,
    /// Those of them whose question is clear of the software keyboard.
    quiet: Vec<AgentIdentity>,
    others: Vec<Waiting>,
    history: History,
    /// The agent a tap or key asked for, until it is shown.
    asked: Option<(AgentIdentity, Instant)>,
    /// The same agent as the sidebar lists it.
    coming: Option<AgentLine>,
    /// The agent left last, answered.
    left: Option<(AgentIdentity, Instant)>,
    /// When an agent that opened by itself came into view.
    arrived: Option<Instant>,
    /// The last frame drew the title marked.
    highlighted: bool,
    /// Keys dropped during the last change.
    dropped: usize,
    /// The list under the title is open.
    list: bool,
    /// The list's rows as drawn, and when one last moved.
    rows: (Vec<AgentIdentity>, Option<Instant>),
}

impl AdvanceState {
    /// From the change until the next agent has been in view for a while.
    pub(crate) fn holds(&self) -> bool {
        matches!(self.step, Step::Arriving { .. })
    }

    /// The next agent opens soon, or is on its way.
    pub(crate) fn changes(&self) -> bool {
        matches!(self.step, Step::Leaving { .. } | Step::Arriving { .. })
    }

    /// The shown agent waits for the user.
    pub(crate) fn waits(&self) -> bool {
        self.waits
    }

    pub(crate) fn shown_name(&self) -> Option<String> {
        self.line.as_ref().map(|line| line.shown.clone())
    }

    /// Another terminal was asked for: `agent`'s, or a space with `None`.
    pub(crate) fn asks_for(&mut self, agent: Option<AgentIdentity>) {
        self.step = Step::Rest;
        self.list = false;
        self.asked = agent.map(|agent| (agent, Instant::now()));
    }

    /// Stays with what is shown, or with what the user opens now.
    pub(crate) fn stay(&mut self) {
        self.step = Step::Rest;
    }

    /// Keys went to the shown `agent`; `choices` were on its screen.
    fn typed(&mut self, agent: &AgentIdentity, choices: bool, typed: Typed, now: Instant) {
        let takes = choices && matches!(typed, Typed::Choice | Typed::Submit);
        self.step = match std::mem::take(&mut self.step) {
            // Whoever writes on is not done here.
            Step::Leaving { .. } if typed != Typed::Submit => Step::Rest,
            Step::Leaving {
                agent,
                next,
                due,
                early,
            } => Step::Leaving {
                agent,
                next,
                due: due.max(now + TAIL),
                early,
            },
            Step::Answered {
                agent: before,
                unsent,
                chosen,
                ..
            } if before == *agent => Step::Answered {
                agent: before,
                unsent: match typed {
                    Typed::Choice | Typed::Letter => unsent,
                    Typed::Text => true,
                    Typed::Submit => false,
                },
                chosen: chosen || takes,
                last: now,
            },
            step @ Step::Arriving { .. } => step,
            _ if self.waits => Step::Answered {
                agent: agent.clone(),
                unsent: typed == Typed::Text,
                chosen: takes,
                last: now,
            },
            _ => Step::Rest,
        };
    }

    /// Moves on with the time and the screen; returns the agent to open now.
    fn tick(&mut self, seen: &Now, now: Instant) -> Option<Waiting> {
        let design = design::current();
        let pause = Duration::from_millis(design.advance_pause_ms);
        let hold = Duration::from_millis(design.advance_hold_ms);
        let mut open = None;
        // No screen for a moment says nothing about the agent.
        if seen.agent.is_none() && !self.holds() {
            return None;
        }
        self.step = match std::mem::take(&mut self.step) {
            Step::Answered {
                agent,
                unsent,
                chosen,
                last,
            } => {
                let quiet = now.saturating_duration_since(last);
                let gone = design.advance_on_screen && chosen && seen.choices_gone == Some(true);
                if seen.agent.as_ref() != Some(&agent) || quiet >= FORGET {
                    Step::Rest
                } else if seen.waits && !gone {
                    Step::Answered {
                        agent,
                        unsent,
                        chosen,
                        last,
                    }
                } else if let Some(next) = seen.others.first().filter(|_| !unsent) {
                    self.left = Some((agent.clone(), now));
                    Step::Leaving {
                        agent,
                        next: Box::new(next.clone()),
                        due: now + pause,
                        early: seen.waits,
                    }
                } else {
                    Step::Rest
                }
            }
            Step::Leaving {
                agent,
                next,
                due,
                early,
            } => {
                let again = seen.choices_gone == Some(false) || (seen.waits && !early);
                let id = |waiting: &Waiting| waiting.line.row.identity.clone();
                let still = seen.others.iter().find(|other| id(other) == id(&next));
                let pick = still.or(seen.others.first());
                match pick {
                    // It asks something else already, or somebody opened
                    // another agent.
                    _ if again || seen.agent.as_ref() != Some(&agent) => Step::Rest,
                    None => Step::Rest,
                    // The name in the title must have been there to read.
                    Some(other) if still.is_none() => Step::Leaving {
                        agent,
                        next: Box::new(other.clone()),
                        due: now + pause,
                        early,
                    },
                    Some(other) if now >= due => {
                        open = Some(other.clone());
                        Step::Rest
                    }
                    Some(other) => Step::Leaving {
                        agent,
                        next: Box::new(other.clone()),
                        due,
                        early,
                    },
                }
            }
            Step::Arriving {
                agent,
                since,
                shown,
            } => {
                let here = seen.agent.as_ref() == Some(&agent);
                let shown = shown.filter(|_| here).or(here.then_some(now));
                if shown.is_some() && self.arrived.is_none() {
                    self.arrived = shown;
                }
                let done = shown.is_some_and(|at| now.saturating_duration_since(at) >= hold);
                if done || now.saturating_duration_since(since) >= LOST {
                    Step::Rest
                } else {
                    Step::Arriving {
                        agent,
                        since,
                        shown,
                    }
                }
            }
            Step::Rest => Step::Rest,
        };
        open
    }

    fn arriving(&mut self, agent: AgentIdentity, now: Instant) {
        self.arrived = None;
        self.dropped = 0;
        self.step = Step::Arriving {
            agent,
            since: now,
            shown: None,
        };
    }

    /// The shown agent opened by itself a moment ago.
    fn marked(&self, now: Instant) -> bool {
        self.arrived
            .is_some_and(|at| now.saturating_duration_since(at) < MARKED)
    }

    /// Something here changes with time alone, so frames must follow.
    fn moves(&self) -> bool {
        self.step != Step::Rest || self.highlighted || self.history.settles()
    }
}

/// What an input event means for an answer; `None` for releases and the
/// pointer.
fn typed(event: &ClientPaneInputEvent, choices: Option<&Shown>) -> Option<Typed> {
    match event {
        ClientPaneInputEvent::TextCommit(text) => {
            let named = |shown: &Shown| {
                let choices = &shown.question.choices;
                choices.iter().any(|choice| choice.key == *text)
            };
            let mut letters = text.chars();
            Some(match (letters.next(), letters.next()) {
                _ if choices.is_some_and(named) => Typed::Choice,
                (Some('1'..='9' | 'y' | 'n' | 'Y' | 'N'), None) => Typed::Letter,
                _ => Typed::Text,
            })
        }
        ClientPaneInputEvent::Paste(_) => Some(Typed::Text),
        ClientPaneInputEvent::Key { kind, .. } if *kind == ClientKeyKind::Release => None,
        ClientPaneInputEvent::Key { code, .. } => Some(match code {
            ClientKeyCode::Enter | ClientKeyCode::Esc => Typed::Submit,
            _ => Typed::Text,
        }),
        ClientPaneInputEvent::Mouse { .. } => None,
    }
}

impl Smoke {
    /// The agent whose terminal is on the screen, as the sidebar names it.
    pub(crate) fn shown_agent(&self) -> Option<AgentIdentity> {
        let view = &self.terminal;
        if view.navigating.is_some() {
            return None;
        }
        let destination = crate::terminal_input::destination(&view.live, view.link.generation)?;
        let crate::terminal::InputTarget::Pane(address) = destination.target else {
            return None;
        };
        Some(AgentIdentity {
            host: view.reconnect.target.clone(),
            kind: view.herdr_kind(),
            pane: match &view.core {
                Some(core) => session::pane_identity(core.name(), &address),
                None => address,
            },
        })
    }

    /// Follows the shown terminal, once in every frame before it is drawn.
    pub(crate) fn follow_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let design = design::current();
        if !design.follows_shown() {
            return;
        }
        let now = Instant::now();
        let shown = self.shown_agent();
        let waiting = self.waiting_agents();
        let agents = self.sidebar_rows("").agents;
        let find = |id: Option<&AgentIdentity>| {
            let listed = agents.iter().find(|line| Some(&line.row.identity) == id);
            listed.cloned()
        };
        let line = find(shown.as_ref());
        let agent = line.as_ref().map(|line| line.row.identity.clone());
        let state = &mut self.shell.advance;
        let lost = |at: Instant| now.saturating_duration_since(at) >= LOST;
        let opened = state
            .asked
            .take_if(|(id, at)| agent.as_ref() == Some(id) || lost(*at));
        state.coming = find(state.asked.as_ref().map(|(id, _)| id));
        let of = |to: &Waiting| to.line.row.identity.clone();
        state.waiting = waiting.iter().map(of).collect();
        state.quiet = waiting
            .iter()
            .filter(|to| !to.wants_keys())
            .map(of)
            .collect();
        state.left = state
            .left
            .take()
            .filter(|(_, at)| now.saturating_duration_since(*at) < LISTED);
        let left = state.left.as_ref().map(|(id, _)| id.clone());
        let waits = agent.as_ref().is_some_and(|id| state.waiting.contains(id));
        // Another screen on the way to the agent asked for says nothing.
        let passing = state.asked.is_some();
        let elsewhere = |to: &&Waiting| {
            let id = Some(&to.line.row.identity);
            let answered = matches!(to.sent, Some(Sent::Sending | Sent::Delivered));
            id != agent.as_ref() && id != left.as_ref() && !answered
        };
        let others: Vec<_> = waiting.iter().filter(elsewhere).cloned().collect();
        // The pad reads the screen; advancing on it reads the same way.
        let reads = design.answer_pad || design.auto_advance;
        let pad = agent.as_ref().filter(|_| reads && waits && !passing);
        let pad = pad.and_then(|id| self.pad_shows(id));
        let choices_gone = pad.as_ref().map(|pad| pad.question.choices.is_empty());
        let covered = self.covers_cards();
        self.shell.pad.lies_under(covered, now);
        self.shell.pad.shows(pad, now);

        let state = &mut self.shell.advance;
        let changed = state.line.as_ref().map(|line| &line.row.identity) != agent.as_ref();
        if !passing {
            state.history.shows(agent.as_ref(), opened.is_some(), now);
        }
        state.line = line;
        state.waits = waits;
        if changed && opened.is_none() && !passing && self.opens_quietly() {
            self.keep_keyboard_down(window);
        }
        let seen = Now {
            agent,
            waits,
            choices_gone,
            others,
        };
        let state = &mut self.shell.advance;
        let held = state.holds();
        let open = if design.auto_advance {
            state.tick(&seen, now)
        } else {
            None
        };
        state.others = seen.others;
        state.everyone = waiting;
        if held && !state.holds() && !self.terminal.input.composition.text.is_empty() {
            // Text begun during the change was not meant for this agent.
            self.input_transition(|this| this.terminal.input.discard());
        }
        self.actions.agents = self.agent_keys();
        if let Some(next) = open {
            cx.defer_in(window, move |this, _, cx| this.advance_to(&next, cx));
        }
    }

    /// Frames follow while something here changes with time alone.
    pub(crate) fn poll_advance(&self, cx: &mut Context<Self>) {
        if self.shell.advance.moves() || self.shell.pad.moves() {
            cx.notify();
        }
    }

    fn advance_to(&mut self, next: &Waiting, cx: &mut Context<Self>) {
        let id = next.line.row.identity.clone();
        if self.open_agent(&id, &next.boot, next.generation, cx) {
            self.shell.advance.arriving(id, Instant::now());
        }
        cx.notify();
    }

    /// Opens an agent's terminal as its row does, and leaves the keyboard as
    /// it is.
    fn open_agent(
        &mut self,
        id: &AgentIdentity,
        boot: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let opened = match id.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                host: id.host.clone(),
                pane: id.pane.clone(),
                boot: boot.to_owned(),
                generation,
            }),
            HerdrKind::Herdr2 => {
                let row = CoreRow::Agent(id.pane.clone());
                self.open_herdr2_row(&id.host, boot, generation, row, cx)
            }
        };
        if let Err(error) = &opened {
            self.say(error.to_string());
        }
        opened.is_ok()
    }

    /// Opens an agent the user chose around the terminal.
    pub(super) fn go_to(
        &mut self,
        id: &AgentIdentity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.sidebar_rows("");
        let host = |host: &&HostEntry| host.host == id.host && host.kind == id.kind;
        let Some(host) = rows.hosts.iter().find(host) else {
            self.say("That host is not connected".into());
            return;
        };
        window.dismiss_virtual_keyboard();
        self.open_agent(id, &host.boot, host.generation, cx);
        cx.notify();
    }

    /// Back to the agent shown before; agents that are gone are skipped.
    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let live = self.live_agents();
        let back = self.shell.advance.history.back(|id| live.contains(id));
        if let Some(id) = &back {
            self.go_to(id, window, cx);
        }
        back.is_some()
    }

    fn live_agents(&mut self) -> Vec<AgentIdentity> {
        let agents = self.sidebar_rows("").agents;
        agents.into_iter().map(|line| line.row.identity).collect()
    }

    /// Before typed input is queued: whether it is dropped, because the
    /// terminal is changing to another agent.
    pub(crate) fn drops_typing(&mut self, event: &ClientPaneInputEvent) -> bool {
        if !self.shell.advance.holds() || matches!(event, ClientPaneInputEvent::Mouse { .. }) {
            return false;
        }
        if typed(event, None).is_some() {
            self.shell.advance.dropped += 1;
        }
        true
    }

    /// After input was sent to the shown terminal.
    pub(crate) fn note_typing(&mut self, event: &ClientPaneInputEvent) {
        let design = design::current();
        if !design.auto_advance && !design.answer_pad {
            return;
        }
        let shown = self.shell.pad.shown();
        let choices = shown.is_some_and(|shown| !shown.question.choices.is_empty());
        let Some(typed) = typed(event, shown) else {
            return;
        };
        let Some(agent) = self.shown_agent() else {
            return;
        };
        let now = Instant::now();
        self.shell.advance.typed(&agent, choices, typed, now);
        if typed == Typed::Choice && !self.shell.pad.sending() {
            self.shell.pad.typed(now);
        }
    }

    /// Whether the terminal being opened, or shown, belongs to an agent that
    /// waits, and its question should stay clear of the software keyboard.
    pub(crate) fn opens_quietly(&self) -> bool {
        if !design::current().quiet_keyboard || self.hardware_keyboard_attached() {
            return false;
        }
        let state = &self.shell.advance;
        let shown = state.line.as_ref().map(|line| &line.row.identity);
        let opens = state.asked.as_ref().map(|(id, _)| id).or(shown);
        opens.is_some_and(|id| state.quiet.contains(id))
    }

    /// Leaves the software keyboard down; one the user has up stays there
    /// when the next agent opens by itself.
    pub(crate) fn keep_keyboard_down(&self, window: &Window) {
        let up = self.shell.fit.keyboard_placement != Placement::Hidden;
        if !(up && self.shell.advance.holds())
            && !self.hardware_keyboard_attached()
            && self.terminal_focus.is_focused(window)
        {
            window.dismiss_virtual_keyboard();
        }
    }

    /// `keep_keyboard_down` for a terminal that gets its focus back now. The
    /// keyboard comes with the focus, which the platform learns of at the end
    /// of the next frame: told before, it would forget to stay away.
    pub(crate) fn keep_keyboard_down_after_focus(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, _| {
                if this.opens_quietly() {
                    this.keep_keyboard_down(window);
                }
            });
        });
    }

    /// Says something in the status line until the next key.
    pub(crate) fn say(&mut self, text: String) {
        self.actions.key_status = Some(crate::actions::KeyStatus::new(
            text,
            &self.terminal,
            self.board.selection,
        ));
    }
}

#[cfg(test)]
#[path = "advance_tests.rs"]
mod tests;
