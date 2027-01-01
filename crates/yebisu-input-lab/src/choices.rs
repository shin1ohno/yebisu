//! Which steps are possible in a state.
use crate::{
    app::{Link, Name, Spot, Surface},
    ghost::{FILLED, PASTED, Token, What},
    machine::{Did, Machine},
    sim::{QUOTE, SYMBOL, Sim},
    step::{Key, Reset, Source, Step, Tongue},
    uikit::{Down, Job, Route, Timing},
};

/// Characters a field may hold before the explorer stops typing into it.
const FIELD: usize = 2;
/// Presses whose text UIKit still owes.
const AHEAD: usize = 2;

/// Text in a field that nobody typed.
fn by_the_app(token: &Token) -> bool {
    matches!(token.what, What::Char(char) if char == PASTED || FILLED.contains(char))
}

impl<M: Machine> Sim<M> {
    /// Every step that can happen now. `extra` allows steps that only the
    /// full exploration takes.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        let app = &self.app;
        let chord = |job: &Job| matches!(job, Job::Chord(_));
        let behind = self.uikit.types() || self.uikit.queue.iter().any(chord);
        if self.uikit.timing.is_mac() && behind {
            // The next key and a tap come in a turn of their own.
            self.typing_steps(&mut steps);
            steps.retain(|step| matches!(step, Step::Lift(_)));
            // What the host says can be on the queue before the text.
            if !self.uikit.moved {
                self.host_steps(&mut steps);
            }
            steps.push(Step::Turn);
            return steps;
        }
        if !app.background {
            self.typing_steps(&mut steps);
            self.surface_steps(&mut steps);
        }
        if self.uikit.timing == Timing::Pad {
            if self.uikit.types() {
                steps.push(Step::Turn);
            }
            if self.uikit.queue.contains(&Job::Marker) {
                steps.push(Step::Quiet);
            }
        } else if !self.uikit.queue.is_empty() {
            steps.push(Step::Turn);
        }
        if self.uikit.timing == Timing::Pad && self.uikit.marks_again() {
            // Recorded on an iPad only (F78, F84).
            steps.push(Step::Refresh);
        }
        if self.uikit.tell || self.untold() {
            steps.push(Step::Told(Reset::Forgets));
            // Not seen on an iPad (docs/uikit-facts.md F7).
            if !self.uikit.marked.is_empty() && self.uikit.timing != Timing::Pad {
                steps.push(Step::Told(Reset::Commits));
            }
        }
        if self.uikit.responder {
            steps.push(Step::Resign);
        } else if self.uikit.wanted {
            steps.push(Step::Acquire);
        }
        self.host_steps(&mut steps);
        steps.push(if app.background {
            Step::Return
        } else {
            Step::Background
        });
        if self.uikit.timing == Timing::Pad && self.uikit.queue.contains(&Job::Marker) {
            // The app's block on the main queue comes before the next thing
            // a person does.
            let stalled = self.uikit.stalled;
            steps.retain(|step| match step {
                Step::Lift(_) => true,
                Step::Press(_) => stalled,
                step => !step.is_by_hand(),
            });
        } else if !self.uikit.queue.is_empty() && self.uikit.timing != Timing::Pad {
            // A key and a touch get a turn of their own.
            let at_once = self.uikit.timing != Timing::Queued;
            steps.retain(|step| match step {
                Step::Press(_) => at_once,
                Step::Lift(_) => true,
                step => !step.is_by_hand(),
            });
        }
        if self.ghost.due.iter().any(|due| due.excused) {
            // A shortcut that waits may act or not, since its place was left:
            // nobody can say what a key behind it is for.
            steps.retain(|step| !matches!(step, Step::Press(_)));
        }
        if self.holds_an_accent() {
            // What these make of a dead key is not recorded on a Mac.
            steps.retain(|step| {
                !matches!(
                    step,
                    Step::SwitchSource
                        | Step::SwitchKorean
                        | Step::Resign
                        | Step::Detach
                        | Step::Press(Key::Space | Key::Comma)
                )
            });
        }
        if self.ghost.due.len() > 1 {
            // Two that wait behind each other are searched.
            steps.retain(|step| !matches!(step, Step::Press(Key::Open(_))));
        }
        if self.uikit.told_early {
            // What the host says comes over the main queue as well, behind
            // the block.
            steps.retain(|step| step.is_uikits());
        }
        if self.uikit.overdue && (self.uikit.tell || self.untold()) {
            let stalled = self.uikit.stalled;
            steps.retain(|step| match step {
                Step::Lift(_) => true,
                Step::Press(_) => stalled,
                step => !step.is_by_hand(),
            });
        }
        steps
    }

    /// What the host, the connection or the clipboard does.
    fn host_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        let up = app.link == Link::Up;
        if self.paste {
            steps.extend([Step::PasteReady, Step::PasteFailed]);
        }
        if up {
            match app.asked {
                Some(_) => {
                    steps.extend([Step::Answer, Step::AnswerEarly, Step::AnswerFailed]);
                }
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
            steps.extend([Step::ReportAll, Step::Drop]);
        } else {
            if app.link == Link::Down {
                steps.push(Step::Redial);
            } else {
                // The new connection can fail before its first frame.
                steps.extend([Step::Frame, Step::Drop]);
            }
        }
        if !app.hardware {
            steps.push(Step::Attach);
        } else if !self.holds_an_accent() {
            steps.push(Step::Detach);
        }
    }

    /// UIKit on a Mac has a dead key whose letter did not come yet.
    fn holds_an_accent(&self) -> bool {
        let accent = |job: &Job| matches!(job, Job::Accent(_));
        self.uikit.timing.is_mac()
            && (self.uikit.accent.is_some() || self.uikit.queue.iter().any(accent))
    }

    /// UIKit has a composition that the app ended.
    pub(crate) fn untold(&self) -> bool {
        (!self.uikit.marked.is_empty() && self.input.marked(&self.app).is_empty())
            || self.text_moved()
    }

    fn field(&self) -> usize {
        FIELD + usize::from(self.uikit.deep)
    }
    fn most_ahead(&self) -> usize {
        if self.uikit.deep { AHEAD * 2 } else { AHEAD }
    }

    /// Presses whose text is still on the main queue.
    fn ahead(&self) -> usize {
        let queue = &self.uikit.queue;
        queue.iter().filter(|job| **job != Job::Marker).count()
    }

    fn typing_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        let cursor = app.cursor();
        // The fields of a surface share its letters.
        let near = |spot| match (spot, cursor) {
            (Some(Spot::Field(one, _)), Some(Spot::Field(other, _))) => one == other,
            (spot, cursor) => spot == cursor,
        };
        let room = self.letter().is_some()
            && self
                .ghost
                .tokens
                .iter()
                .filter(|token| near(token.spot) && !by_the_app(token))
                .count()
                < self.field()
            && self.ahead() < self.most_ahead()
            && self.uikit.marked.chars().count() < self.field();
        let waits = |token: &&Token| matches!(token.what, What::Key(_));
        let waiting = self.ghost.tokens.iter().filter(waits).count();
        let keys_waiting = waiting > 0;
        // What an arrow behind a letter does shows with the key after it.
        let behind = waiting == 1 && !self.uikit.behind.is_empty();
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
                && !self.armed
                && !self.uikit.accented
                && self.uikit.source == Source::Plain
                && self.uikit.accent.is_none()
                && !self.uikit.dead
                && !self.accent_used()
            {
                steps.push(Step::Press(Key::Accent));
            }
            if self.input.strict() {
                self.new_keys(room, !keys_waiting, steps);
            }
            if self.ahead() < self.most_ahead() && behind {
                let keys = [Key::Return, Key::Escape, Key::Delete];
                steps.extend(keys.into_iter().filter(|key| free(*key)).map(Step::Press));
            }
            if self.ahead() < self.most_ahead() && !keys_waiting {
                let keys = [
                    Key::Return,
                    Key::Escape,
                    Key::Delete,
                    Key::Arrow,
                    Key::Tab,
                    Key::Function,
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
                let pasted = |token: &Token| token.what == What::Char(PASTED);
                let again = match cursor {
                    Some(Spot::Field(..)) => {
                        self.input.strict() && !self.ghost.tokens.iter().any(pasted)
                    }
                    _ => !self.paste && pasting == 0,
                };
                if again && free(Key::Paste) {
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
            && !self.uikit.timing.is_mac()
            && !self.uikit.types()
            && self.uikit.down.is_empty()
        {
            // Whether a field for digits takes Zhuyin's letters is not recorded.
            let digits = matches!(cursor, Some(Spot::Field(surface, _)) if surface.digits());
            let zhuyin = self.app.tongue == Tongue::Zhuyin;
            let foreign = digits && zhuyin && self.uikit.source == Source::Composing;
            if room && !foreign {
                if self.soft_letter().is_some() {
                    steps.push(Step::SoftLetter);
                }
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
        if composing && !self.uikit.types() {
            if self.uikit.source == Source::Composing {
                steps.extend([Step::Accept, Step::Abandon]);
            }
            // Recorded in Japanese only (F21).
            let japanese = self.app.tongue == Tongue::Japanese;
            if japanese && self.uikit.marked.chars().nth(1).is_some() {
                steps.push(Step::AcceptPart);
            }
            if self.uikit.timing == Timing::Pad {
                steps.push(Step::Remark);
            }
        }
        if !self.uikit.types() {
            steps.push(Step::SwitchSource);
            // Not recorded on a Mac.
            steps.push(Step::SwitchKorean);
        }
    }

    /// Keys that the port of 2c5fd08 does not know.
    fn new_keys(&self, room: bool, idle: bool, steps: &mut Vec<Step>) {
        let free = |key: Key| !self.uikit.down.iter().any(|down| down.key == key);
        let typed = |char: char| {
            let mut tokens = self.ghost.tokens.iter();
            tokens.any(|token| token.what == What::Char(char))
        };
        let plain = self.uikit.source == Source::Plain;
        if room && plain && free(Key::Quote) && !typed(QUOTE) {
            steps.push(Step::Press(Key::Quote));
        }
        let composes = self.uikit.source == Source::Composing;
        let ready = idle && self.ahead() < self.most_ahead();
        if ready && free(Key::Space) && !typed(' ') {
            steps.push(Step::Press(Key::Space));
        }
        let pinyin = composes && self.app.tongue == Tongue::Pinyin;
        if ready && pinyin && free(Key::Comma) && !typed(',') {
            steps.push(Step::Press(Key::Comma));
        }
        // What an input source makes of Option in a composition is not known.
        let cursor = self.app.cursor();
        let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
        let marked = !self.uikit.marked.is_empty() || self.uikit.accent.is_some();
        let alone = !marked && !self.uikit.types();
        let symbol = SYMBOL.chars().any(typed);
        if idle && alone && (plain || at_terminal) && free(Key::Option) && !symbol {
            steps.push(Step::Press(Key::Option));
        }
        let used = at_terminal && self.app.option_is_alt && !self.uikit.dead;
        // What becomes of the accent in a composing source is not recorded.
        if idle && alone && used && plain && free(Key::AltDead) {
            steps.push(Step::Press(Key::AltDead));
        }
        if ready && at_terminal && self.app.command_is_control && free(Key::Command) {
            steps.push(Step::Press(Key::Command));
        }
        // After a stall the letter comes before the shortcuts have seen the
        // prefix key.
        let stalled = self.uikit.stalled;
        let chord = self.ghost.due.iter().any(|due| due.did == Did::Chord);
        if idle && !stalled && !chord && self.ahead() < self.most_ahead() && free(Key::Prefix) {
            steps.push(Step::Press(Key::Prefix));
        }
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
        // A key repeats after 0.4 s, when the text of its press has come.
        // The app's block does not leave room for one either.
        if self.uikit.timing != Timing::AtOnce && !self.uikit.queue.is_empty() {
            return false;
        }
        // A letter UIKit types does not repeat outside a composition
        // (docs/uikit-facts.md F37).
        let korean = self.uikit.source == Source::Syllables;
        if (self.uikit.timing == Timing::Pad || korean)
            && self.uikit.source != Source::Composing
            && down.key.is_letter()
            && down.route == Route::UiKit
        {
            return false;
        }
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
            Key::Letter | Key::Second | Key::Quote => {
                waiting(What::Char(down.char)) <= 1
                    && self.ahead() < self.most_ahead()
                    && self.uikit.marked.chars().count() < self.field()
            }
            Key::Arrow | Key::Delete | Key::Control => {
                !self
                    .ghost
                    .tokens
                    .iter()
                    .any(|token| matches!(token.what, What::Key(_)))
                    && self.ahead() < self.most_ahead()
            }
            Key::Accent
            | Key::Option
            | Key::AltDead
            | Key::Command
            | Key::Prefix
            | Key::Space
            | Key::Comma => false,
            _ => self.ahead() < self.most_ahead(),
        }
    }

    fn surface_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        match app.top() {
            Some(top) => {
                steps.push(Step::TapClose);
                if self.input.strict() && top.surface.has_a_job() {
                    if !app.busy {
                        steps.push(Step::Job);
                    } else if self.uikit.queue.is_empty() {
                        // It talks to another computer: it takes longer than
                        // the letters that were on their way.
                        steps.push(Step::JobDone);
                    }
                }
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
                // Another tab before the first switch is answered.
                if app.link == Link::Up && app.asked == Some(Name::B) && app.older.is_none() {
                    steps.push(Step::SwitchTab(Name::A));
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
