//! Which steps are possible in a state.
use crate::{
    app::{Link, Name, Surface},
    ghost::{Token, What},
    machine::Machine,
    sim::Sim,
    step::{Key, Reset, Source, Step},
    uikit::{Down, Job, Timing},
};

/// Characters a field may hold before the explorer stops typing into it.
const FIELD: usize = 2;
/// Presses whose text UIKit still owes.
const AHEAD: usize = 2;

impl<M: Machine> Sim<M> {
    /// Every step that can happen now. `extra` allows steps that only the
    /// full exploration takes.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        let app = &self.app;
        let up = app.link == Link::Up;
        if self.uikit.types() {
            // After a stall several key events reach the app before the main
            // queue runs. Taps and the host come in their turn.
            self.typing_steps(&mut steps);
            let burst = self.uikit.timing == Timing::Announced;
            steps.retain(|step| match step {
                Step::Press(_) | Step::Repeat => burst,
                Step::Lift(_) => true,
                _ => false,
            });
            steps.push(Step::Turn);
            return steps;
        }
        if !app.background {
            self.typing_steps(&mut steps);
            self.surface_steps(&mut steps);
        }
        if !self.uikit.queue.is_empty() {
            steps.push(Step::Turn);
        }
        if self.uikit.tell || self.untold() {
            steps.push(Step::Told(Reset::Forgets));
            if !self.uikit.marked.is_empty() {
                steps.push(Step::Told(Reset::Commits));
            }
        }
        if self.uikit.responder {
            steps.push(Step::Resign);
        } else if self.uikit.wanted {
            steps.push(Step::Acquire);
        }
        if self.paste {
            steps.extend([Step::PasteReady, Step::PasteFailed]);
        }
        if up {
            match app.asked {
                Some(_) => steps.extend([Step::Answer, Step::AnswerFailed]),
                None => {
                    if app.waiting {
                        steps.push(Step::Frame);
                    } else {
                        steps.push(Step::Resize);
                    }
                    if app.popup {
                        steps.push(Step::PopupGone);
                    } else if app.shown != Name::Other {
                        steps.push(Step::Popup);
                        let other = if app.shown == Name::A {
                            Name::B
                        } else {
                            Name::A
                        };
                        steps.push(Step::RemoteFocus(other));
                    }
                }
            }
            steps.push(Step::Drop);
        } else {
            if app.link == Link::Down {
                steps.push(Step::Redial);
            } else {
                // The new connection can fail before its first frame.
                steps.extend([Step::Frame, Step::Drop]);
            }
        }
        steps.push(if app.background {
            Step::Return
        } else {
            Step::Background
        });
        if !self.uikit.queue.is_empty() {
            // Presses can come in a burst; a touch gets a turn of its own.
            steps.retain(|step| {
                !step.is_by_hand() || matches!(step, Step::Press(_) | Step::Lift(_))
            });
        }
        if self.uikit.overdue && (self.uikit.tell || self.untold()) {
            steps.retain(|step| !step.is_by_hand() || matches!(step, Step::Lift(_)));
        }
        steps
    }

    /// UIKit has a composition that the app ended.
    pub(crate) fn untold(&self) -> bool {
        !self.uikit.marked.is_empty() && self.input.marked(&self.app).is_empty()
    }

    /// Presses whose text is still on the main queue.
    fn ahead(&self) -> usize {
        let queue = &self.uikit.queue;
        queue.iter().filter(|job| **job != Job::Marker).count()
    }

    fn typing_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        let cursor = app.cursor();
        let room = self.letter().is_some()
            && self
                .ghost
                .tokens
                .iter()
                .filter(|token| token.spot == cursor)
                .count()
                < FIELD
            && self.ahead() < AHEAD
            && self.uikit.marked.chars().count() < FIELD;
        let keys_waiting = self
            .ghost
            .tokens
            .iter()
            .any(|token| matches!(token.what, What::Key(_)));
        let composing = !self.uikit.marked.is_empty();
        if app.hardware && self.uikit.down.len() < 2 {
            let free = |key: Key| !self.uikit.down.iter().any(|down| down.key == key);
            if room && free(Key::Letter) {
                steps.push(Step::Press(Key::Letter));
            } else if room && free(Key::Second) {
                steps.push(Step::Press(Key::Second));
            }
            if room
                && free(Key::Accent)
                && !self.uikit.accented
                && self.uikit.source == Source::Plain
                && self.uikit.accent.is_none()
                && !self.accent_used()
            {
                steps.push(Step::Press(Key::Accent));
            }
            if self.ahead() < AHEAD && !keys_waiting {
                let keys = [
                    Key::Return,
                    Key::Escape,
                    Key::Delete,
                    Key::Arrow,
                    Key::Interrupt,
                    Key::Control,
                ];
                steps.extend(keys.into_iter().filter(|key| free(*key)).map(Step::Press));
                steps.extend(
                    [Surface::Find, Surface::Palette, Surface::Settings]
                        .into_iter()
                        .map(Key::Open)
                        .filter(|key| free(*key))
                        .map(Step::Press),
                );
                let pastes = |token: &&Token| matches!(token.what, What::Paste | What::PasteKey);
                let pasting = self.ghost.tokens.iter().filter(pastes).count();
                if !self.paste && pasting == 0 && free(Key::Paste) {
                    steps.push(Step::Press(Key::Paste));
                }
            }
        }
        for down in &self.uikit.down {
            steps.push(Step::Lift(down.key));
        }
        if let Some(down) = self.repeating()
            && self.repeats(&down)
        {
            steps.push(Step::Repeat);
        }
        // A Mac has no software keyboard, and nobody types on one while a
        // hardware key is down.
        if self.uikit.responder
            && !self.uikit.hidden
            && self.uikit.timing == Timing::AtOnce
            && self.uikit.down.is_empty()
        {
            if room {
                steps.push(Step::SoftLetter);
                if !composing && self.uikit.accent.is_none() {
                    steps.push(Step::Dictate);
                }
            }
            if !keys_waiting {
                let up = |key| !self.uikit.down.iter().any(|down| down.key == key);
                for (key, step) in [
                    (Key::Return, Step::SoftReturn),
                    (Key::Delete, Step::SoftDelete),
                    (Key::Escape, Step::BandEscape),
                ] {
                    // One key name cannot be down twice.
                    let shown = step != Step::BandEscape || self.input.has_band(app);
                    if up(key) && shown {
                        steps.push(step);
                    }
                }
                if self.input.has_band(app) {
                    steps.push(Step::BandControl);
                }
            }
            steps.push(Step::HideKeyboard);
        }
        if composing {
            steps.extend([Step::Accept, Step::AcceptTwice, Step::Abandon]);
            if self.uikit.marked.chars().nth(1).is_some() {
                steps.push(Step::AcceptPart);
            }
        }
        steps.push(Step::SwitchSource);
    }

    pub(crate) fn repeating(&self) -> Option<Down> {
        let key = self.uikit.repeating?;
        self.uikit.down.iter().find(|down| down.key == key).copied()
    }

    pub(crate) fn accent_used(&self) -> bool {
        self.ghost
            .tokens
            .iter()
            .any(|token| token.what == What::Char('^'))
    }

    /// At most one repeat is on its way, so the state stays finite.
    fn repeats(&self, down: &Down) -> bool {
        let waiting = |what| {
            self.ghost
                .tokens
                .iter()
                .filter(|token| token.what == what)
                .count()
        };
        if self.uikit.queue.contains(&Job::Chord(down.key)) {
            return false;
        }
        match down.key {
            Key::Letter | Key::Second => {
                waiting(What::Char(down.char)) <= 1
                    && self.ahead() < AHEAD
                    && self.uikit.marked.chars().count() < FIELD
            }
            Key::Arrow | Key::Delete | Key::Control => {
                !self
                    .ghost
                    .tokens
                    .iter()
                    .any(|token| matches!(token.what, What::Key(_)))
                    && self.ahead() < AHEAD
            }
            Key::Accent => false,
            _ => self.ahead() < AHEAD,
        }
    }

    fn surface_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        match app.top() {
            Some(top) => {
                steps.push(Step::TapClose);
                for field in 0..top.surface.fields() {
                    if top.cursor != Some(field) {
                        steps.push(Step::TapField(field));
                    }
                }
            }
            None => {
                steps.push(Step::TapTerminal);
                if app.menu {
                    steps.push(Step::MenuGone);
                } else {
                    steps.push(Step::Menu);
                }
                if app.link == Link::Up && app.asked.is_none() && !app.popup {
                    if app.shown != Name::Other {
                        let other = if app.shown == Name::A {
                            Name::B
                        } else {
                            Name::A
                        };
                        steps.push(Step::SwitchTab(other));
                    }
                    steps.push(Step::SwitchHost);
                }
            }
        }
        for surface in Surface::ALL {
            if app.top().is_none() || (surface == Surface::Settings && !app.is_open(surface)) {
                steps.push(Step::TapOpen(surface));
            }
        }
    }
}
