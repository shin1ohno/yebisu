//! Whether typing still works from a state, and whether what is on its way
//! arrives.
use crate::{
    app::Link,
    ghost::{Fault, State, Token, What},
    machine::Machine,
    sim::{Event, Sim},
    step::{Key, Reset, Source, Step},
};

impl<M: Machine> Sim<M> {
    /// Lets everything that is on its way arrive, without a tap on the
    /// terminal, closes every surface and types once more. Whatever is still
    /// missing then never comes.
    pub fn probe(&self) -> Vec<Fault> {
        let mut sim = self.clone();
        let mut faults = Vec::new();
        let run = |sim: &mut Self, step: Step, faults: &mut Vec<Fault>| {
            for event in sim.apply(step) {
                if let Event::Fault(fault) = event {
                    faults.push(fault);
                }
            }
        };
        if sim.app.background {
            run(&mut sim, Step::Return, &mut faults);
        }
        sim.settle(&mut faults, &run);
        if sim.pending() {
            faults.push(Fault::Lost);
        }
        if sim.ghost.unsaid {
            faults.push(Fault::Silent);
        }
        if sim.ghost.stuck() {
            faults.push(Fault::Stuck);
        }
        while sim.app.top().is_some() {
            run(&mut sim, Step::TapClose, &mut faults);
            sim.settle(&mut faults, &run);
        }
        // An accent comes with the next key.
        let waits = sim.input.accent_waits();
        sim.ghost
            .tokens
            .retain(|token| waits && token.what == What::Char('^'));
        for source in [Source::Plain, Source::Composing] {
            if sim.uikit.source != source {
                run(&mut sim, Step::SwitchSource, &mut faults);
            }
            let typed = if sim.app.hardware {
                Step::Press(Key::Letter)
            } else {
                Step::SoftLetter
            };
            if !sim.app.hardware && sim.uikit.hidden {
                break;
            }
            if !sim.app.hardware && !sim.uikit.responder {
                // No keyboard is on the screen and nobody hid it.
                faults.push(Fault::Dead);
                break;
            }
            if sim.app.small {
                // Typing is refused here, and the keyboard is still up.
                break;
            }
            if sim.app.hardware && !sim.uikit.responder {
                // The first press takes the text view back.
                run(&mut sim, typed, &mut faults);
                sim.settle(&mut faults, &run);
                sim.ghost.tokens.clear();
                if !sim.uikit.responder && sim.app.cursor().is_some() {
                    faults.push(Fault::Dead);
                    break;
                }
            }
            let before = sim.letter();
            // A letter that is dropped at once is as dead as one that waits
            // for ever.
            let mut after = Vec::new();
            run(&mut sim, typed, &mut after);
            if !sim.uikit.marked.is_empty() {
                run(&mut sim, Step::Accept, &mut after);
            }
            sim.settle(&mut after, &run);
            let arrived = before.is_some_and(|char| {
                !sim.ghost
                    .tokens
                    .iter()
                    .any(|token| token.what == What::Char(char))
            });
            if !arrived || !after.is_empty() || sim.uikit.responder && sim.app.cursor().is_none() {
                faults.push(Fault::Dead);
            }
            sim.ghost.tokens.clear();
        }
        faults.sort();
        faults.dedup();
        faults
    }

    /// Something typed has not arrived.
    fn pending(&self) -> bool {
        let accent = self.input.accent_waits();
        let waits = |token: &Token| accent && token.what == What::Char('^');
        let on_its_way = |token: &Token| token.state == State::Open && !waits(token);
        self.ghost.tokens.iter().any(on_its_way) || !self.ghost.due.is_empty()
    }

    /// What happens next by itself, or by the least a person can do.
    pub fn settling(&self) -> Option<Step> {
        Some(if self.app.background {
            Step::Return
        } else if !self.uikit.queue.is_empty() {
            self.uikit.next_turn()
        } else if let Some(down) = self.uikit.down.last() {
            Step::Lift(down.key)
        } else if !self.uikit.marked.is_empty() && !self.input.marked(&self.app).is_empty() {
            Step::Accept
        } else if self.waits_for_a_key() && self.app.hardware {
            Step::Press(Key::Return)
        } else if self.waits_for_a_key() {
            Step::SoftReturn
        } else if self.uikit.tell || !self.uikit.marked.is_empty() {
            Step::Told(Reset::Forgets)
        } else if self.app.link == Link::Down {
            Step::Redial
        } else if self.app.link == Link::Dialed || self.app.waiting {
            Step::Frame
        } else if self.app.asked.is_some() {
            Step::Answer
        } else if self.paste {
            Step::PasteReady
        } else if !self.uikit.responder && self.uikit.wanted {
            Step::Acquire
        } else {
            return None;
        })
    }

    /// Lets time pass until nothing is on its way.
    fn settle(&mut self, faults: &mut Vec<Fault>, run: &impl Fn(&mut Self, Step, &mut Vec<Fault>)) {
        for _ in 0..40 {
            let Some(step) = self.settling() else {
                return;
            };
            run(self, step, faults);
        }
    }
}
