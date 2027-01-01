//! Answers under the shown terminal while its agent waits.
//!
//! The choices come from the terminal in front of the user (`read`), so the
//! pad waits for nothing. A press takes the way typed keys take, with the
//! destination that was drawn: the connection's worker compares it once more
//! before it types. Before that the pad compares what it showed with the
//! newest screen, and a press on anything else sends nothing.
use super::{design, sidebar::AgentIdentity};
use crate::{
    app::Smoke,
    terminal_input::{Destination, GeneratedInput},
};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers};
use read::Question;
use sheprd_client::protocol::{ClientPaneInputEvent, PaneSurfaceFrame};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) mod read;
mod view;
mod words;

/// The buttons are off this long after a press the agent has not answered.
const RETRY: Duration = Duration::from_secs(3);
/// The same once its choices have left the screen: it takes text now.
const TAKES_TEXT: Duration = Duration::from_millis(1500);
/// Return follows a reply after this long. In one piece, agents take the two
/// for a paste and leave the text unsent.
const RETURN: Duration = Duration::from_millis(120);

/// What a pad drew: the question, and where an answer to it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub(crate) agent: AgentIdentity,
    destination: Destination,
    pub(crate) question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PadKey {
    /// Typed as it is: a digit, `y`, `n`.
    Type(String),
    Enter,
    Escape,
    /// A saved reply, with Return after it.
    Reply(String),
}

#[derive(Debug)]
struct Sent {
    shown: Shown,
    /// The button that shows it, `None` for a key typed elsewhere.
    name: Option<String>,
    at: Instant,
    /// The question has left the screen since: seen again, it is a new one.
    left: bool,
}

type Cache = (Arc<PaneSurfaceFrame>, String, (Question, bool));

#[derive(Debug, Default)]
pub(crate) struct PadState {
    /// The last screen read; the same frame is not read twice.
    cache: Option<Cache>,
    shown: Option<Shown>,
    /// Since when the buttons mean what they mean now.
    changed: Option<Instant>,
    /// Something lay over it and took its taps (`Smoke::covers_cards`).
    covered: bool,
    sent: Option<Sent>,
    /// The room the pad took last; it is kept while a screen is awaited.
    height: f32,
    /// The most it took for this agent in a column of this size. A lower
    /// terminal shows less of a question; a pad that shrank for it would make
    /// the terminal higher again, and so on without an end.
    most: Option<(AgentIdentity, (f32, f32), f32)>,
    /// The last frame drew the buttons as off.
    dimmed: bool,
}

impl PadState {
    pub(super) fn read(
        &mut self,
        surface: &Arc<PaneSurfaceFrame>,
        pane: &str,
    ) -> Option<(Question, bool)> {
        if let Some((frame, id, found)) = &self.cache
            && Arc::ptr_eq(frame, surface)
            && id == pane
        {
            return Some(found.clone());
        }
        let found = read::question(surface, pane)?;
        self.cache = Some((surface.clone(), pane.to_owned(), found.clone()));
        Some(found)
    }

    /// Takes what this frame draws. Buttons that mean something else now are
    /// off for a moment: the finger was on its way to the old ones.
    pub(super) fn shows(&mut self, next: Option<Shown>, now: Instant) {
        let moved = match (&self.shown, &next) {
            (Some(old), Some(new)) => old.agent != new.agent || !old.question.same(&new.question),
            (None, Some(_)) => true,
            (_, None) => false,
        };
        if moved {
            self.changed = Some(now);
        }
        if let Some(sent) = &mut self.sent {
            let since = now.saturating_duration_since(sent.at);
            let same = next.as_ref().is_some_and(|new| {
                new.agent == sent.shown.agent && new.question.same(&sent.shown.question)
            });
            sent.left |= !same;
            let answered = match &next {
                Some(new) if new.agent != sent.shown.agent => true,
                Some(new) if new.question.choices.is_empty() => since >= TAKES_TEXT,
                Some(_) => sent.left || since >= RETRY,
                None => since >= RETRY,
            };
            if answered {
                self.sent = None;
            }
        }
        self.shown = next;
    }

    /// A tap that closes what covers the buttons may be the first of two.
    pub(super) fn lies_under(&mut self, covered: bool, now: Instant) {
        if std::mem::replace(&mut self.covered, covered) != covered {
            self.changed = Some(now);
        }
    }

    fn guarded(&self, now: Instant) -> bool {
        let guard = Duration::from_millis(design::current().guard_ms);
        self.changed
            .is_some_and(|at| now.saturating_duration_since(at) < guard)
    }

    /// Buttons drawn as off come back with time alone, so frames must follow.
    pub(crate) fn moves(&self) -> bool {
        self.dimmed
    }

    pub(crate) fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    /// Whether an answer is on its way, and the pad takes no other.
    pub(super) fn sending(&self) -> bool {
        self.sent.is_some()
    }

    /// A key typed on a keyboard answers the question as the pad would.
    pub(super) fn typed(&mut self, now: Instant) {
        if let Some(shown) = self.shown.clone() {
            self.sent = Some(Sent {
                shown,
                name: None,
                at: now,
                left: false,
            });
        }
    }
}

fn stroke(key: &str) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            modifiers: Modifiers::default(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    }
}

const CHANGED: crate::Error = crate::Error::Answer("The question changed; read it again");

impl Smoke {
    /// What the shown terminal asks, where an answer to it goes, and whether
    /// the terminal is scrolled back: then these are old lines.
    pub(super) fn pad_reads(&mut self) -> Option<(Destination, Question, bool)> {
        let live = &self.terminal.live;
        let destination = crate::terminal_input::destination(live, self.terminal.link.generation)?;
        let crate::terminal::InputTarget::Pane(pane) = &destination.target else {
            return None;
        };
        let surface = live.surface.clone()?;
        let (question, scrolled) = self.shell.pad.read(&surface, pane)?;
        Some((destination, question, scrolled))
    }

    /// What the pad of this frame shows; `None` while the terminal's agent
    /// does not wait or its screen is not there yet.
    pub(super) fn pad_shows(&mut self, agent: &AgentIdentity) -> Option<Shown> {
        let (destination, question, scrolled) = self.pad_reads()?;
        // Scrolled back, the lines are old ones: the question stays the last
        // one read at the bottom.
        let last = self.shell.pad.shown.as_ref();
        let question = match last.filter(|last| scrolled && last.agent == *agent) {
            Some(last) => last.question.clone(),
            None if scrolled => Question::default(),
            None => question,
        };
        Some(Shown {
            agent: agent.clone(),
            destination,
            question,
        })
    }

    /// Whether the newest screen still asks what `shown` asked. The reader
    /// may be publishing right now; then the screen drawn is the newest one.
    fn still_asks(&self, shown: &Shown) -> bool {
        let inbox = self.terminal.link.inbox.try_lock();
        let live = inbox.as_deref().unwrap_or(&self.terminal.live);
        let generation = self.terminal.link.generation;
        let crate::terminal::InputTarget::Pane(pane) = &shown.destination.target else {
            return false;
        };
        crate::terminal_input::destination(live, generation).as_ref() == Some(&shown.destination)
            && live
                .surface
                .as_deref()
                .and_then(|surface| read::question(surface, pane))
                .is_some_and(|(question, scrolled)| !scrolled && question.same(&shown.question))
    }

    /// A press on the pad that drew `shown`. It types nothing when the
    /// terminal shows another agent or another question by now.
    pub(crate) fn press_pad(
        &mut self,
        shown: &Shown,
        name: &str,
        key: &PadKey,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let now = Instant::now();
        if self.shell.pad.guarded(now) || self.shell.pad.sending() || self.shell.advance.holds() {
            return Ok(());
        }
        self.input_transition(|this| {
            // The lines above are old ones: show the question first.
            if let crate::terminal::InputTarget::Pane(pane) = &shown.destination.target
                && this.scroll_to_bottom(pane)
            {
                return Ok(());
            }
            this.refresh_terminal_input();
            this.sync_handoff();
            if this.terminal.input.destination.as_ref() != Some(&shown.destination)
                || this.find.is_some()
                || !this.still_asks(shown)
            {
                return Err(CHANGED);
            }
            if !this.terminal.input.composition.text.is_empty() {
                return Err(crate::Error::Answer(
                    "Finish the text in the terminal first",
                ));
            }
            this.actions.key_status = None;
            this.handoff.resume_typing();
            match key {
                PadKey::Type(text) => this.type_text(shown, text.clone()),
                PadKey::Enter => this.type_key(shown, "enter"),
                PadKey::Escape => this.type_key(shown, "escape"),
                PadKey::Reply(text) => {
                    this.type_text(shown, text.clone());
                    let shown = shown.clone();
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor().timer(RETURN).await;
                        let _ = weak.update(cx, |this, cx| {
                            this.finish_reply(&shown);
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            this.shell.pad.sent = Some(Sent {
                shown: shown.clone(),
                name: Some(name.to_owned()),
                at: now,
                left: false,
            });
            Ok(())
        })
    }

    fn type_text(&mut self, shown: &Shown, text: String) {
        self.send_terminal(GeneratedInput {
            destination: shown.destination.clone(),
            event: ClientPaneInputEvent::TextCommit(text),
        });
    }

    fn type_key(&mut self, shown: &Shown, key: &'static str) {
        let report_all = self.terminal.input.report_all;
        for event in [
            self.terminal.input.key_down(&stroke(key), report_all),
            self.terminal.input.key_up(key),
        ]
        .into_iter()
        .flatten()
        .filter(|event| event.destination == shown.destination)
        {
            self.send_terminal(event);
        }
    }

    /// Return after a reply, for the terminal that got the reply only.
    fn finish_reply(&mut self, shown: &Shown) {
        self.refresh_terminal_input();
        if self.terminal.input.destination.as_ref() == Some(&shown.destination) {
            self.type_key(shown, "enter");
        } else {
            self.terminal.live.status = "Reply typed but not sent: another terminal opened".into();
        }
    }
}

#[cfg(test)]
#[path = "answer_pad_tests.rs"]
mod tests;
