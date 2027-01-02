//! One run: the app, UIKit, the input code under test and the record of what
//! was typed, moved by one step at a time.

use yebisu_input::{Item, Mods, Stroke};

use crate::{
    app::{App, Link, Name, Open, Spot, Surface},
    ghost::{FILLED, Fault, Ghost, PASTED, State, Token, Way, What, Word},
    letters::{GAP, Letters, letters, shown},
    machine::{Did, Machine, Out, Replaced},
    step::{Key, Reset, Source, Step},
    uikit::{Job, Timing, UiKit},
};

/// What the dead key types.
pub(crate) const ACCENT: &str = "^";
/// What Option-b types where it is not Alt-b.
pub(crate) const QUOTE: char = '\'';
pub(crate) const SYMBOL: &str = "\u{222b}";

/// What a step did, for the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `item` arrived in a terminal.
    Arrived(crate::app::Term, Item),
    Refused(&'static str),
    Fault(Fault),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sim<M> {
    pub app: App,
    pub uikit: UiKit,
    pub input: Letters<M>,
    pub ghost: Ghost,
    /// A paste the app is preparing.
    pub paste: bool,
    /// Control is latched on the key band, for the next key here.
    pub latched: bool,
    /// The prefix key was pressed, and the next key here is its command.
    pub armed: bool,
    /// This place was left while its prefix key waited. Back there, the next
    /// key may be its command or not. In any other place it is not.
    pub maybe_armed: Option<Spot>,
    /// Where the prefix key was pressed that waits behind text.
    pub prefix_waits: Option<Spot>,
    /// The letter the next key types, when the page chooses it.
    pub next: Option<char>,
}

pub fn stroke(key: Key, char: char) -> Stroke {
    match key {
        Key::Letter | Key::Second | Key::Quote => {
            Stroke::typing(&char.to_string(), &char.to_string())
        }
        // A dead key has no text of its own (docs/uikit-facts.md F17).
        Key::Accent => Stroke::new(ACCENT, Mods::NONE),
        Key::Return => Stroke::new("enter", Mods::NONE),
        Key::Escape => Stroke::new("escape", Mods::NONE),
        Key::Delete => Stroke::new("backspace", Mods::NONE),
        Key::Arrow => Stroke::new("left", Mods::NONE),
        Key::Option => Stroke {
            text: Some(SYMBOL.into()),
            ..Stroke::new("b", Mods::ALT)
        },
        Key::AltDead => Stroke::new("u", Mods::ALT),
        Key::Command => Stroke::new("e", Mods::COMMAND),
        Key::Prefix => Stroke::new("a", Mods::CONTROL),
        // herdr-uikit names it, also behind a dead key.
        Key::Space => Stroke::typing("space", " "),
        Key::Comma => Stroke::typing(",", ","),
        Key::Tab => Stroke::new("tab", Mods::NONE),
        Key::Function => Stroke::new("f1", Mods::NONE),
        Key::Interrupt => Stroke::new("c", Mods::CONTROL),
        Key::Control => Stroke::new("e", Mods::CONTROL),
        Key::Open(Surface::Find) => Stroke::new("f", Mods::COMMAND),
        Key::Open(Surface::Palette) => Stroke::new("p", Mods::COMMAND.with(Mods::SHIFT)),
        Key::Open(_) => Stroke::new(",", Mods::COMMAND),
        Key::Paste => Stroke::new("v", Mods::COMMAND),
    }
}

/// The accent that waits goes in front of what these type.
fn types_by_touch(step: Step) -> bool {
    matches!(
        step,
        Step::SoftLetter | Step::SoftReturn | Step::Dictate | Step::BandEscape | Step::TapPaste
    )
}

/// A field for digits says no to an accent, and it says so.
pub(crate) fn takes_accent(cursor: Option<Spot>) -> Option<Spot> {
    cursor.filter(|spot| !matches!(spot, Spot::Field(surface, _) if surface.digits()))
}

impl<M: Machine> Sim<M> {
    pub fn new(mut app: App, timing: Timing) -> Self {
        app.small = app.tight && !app.hardware;
        let input = Letters::new(&app, timing);
        let ghost = Ghost {
            asks: app.report_all,
            ..Ghost::default()
        };
        Self {
            app,
            uikit: UiKit::new(timing),
            input,
            ghost,
            paste: false,
            latched: false,
            armed: false,
            maybe_armed: None,
            prefix_waits: None,
            next: None,
        }
    }

    /// A letter that stands for nothing yet.
    pub(crate) fn letter(&self) -> Option<char> {
        if self.next.is_some() {
            return self.next;
        }
        let mut held = self.input.holds() + &self.uikit.holds() + &self.uikit.marked;
        // A key has one name while it is down.
        held.extend(self.uikit.down.iter().map(|down| down.char));
        // Text the program has and UIKit still sees: taking a letter away and
        // typing the same one is no change.
        held += &self.input.before_caret(&self.app);
        self.ghost.letter(&held)
    }

    /// The same for a touch.
    pub(crate) fn soft_letter(&self) -> Option<char> {
        let last = self.input.last_word();
        self.letter()
            .filter(|char| self.next.is_some() || !last.contains(*char))
    }

    pub(crate) fn fields(&self) -> Vec<((Surface, u8), String)> {
        // Pinyin's gaps belong in marked text, and nowhere else.
        let marked = Machine::marked(&*self.input, &self.app);
        let text = |surface: Surface, field: u8| {
            let shown = Machine::field(&*self.input, surface, field);
            if !marked.is_empty() && shown.contains(&marked) {
                letters(&shown.replace(&marked, &marked.replace(GAP, "")))
            } else {
                letters(&shown)
            }
        };
        self.app
            .open
            .iter()
            .flat_map(|open| (0..open.surface.fields()).map(|field| (open.surface, field)))
            .map(|(surface, field)| ((surface, field), text(surface, field)))
            .collect()
    }

    /// herdr-uikit runs the app's block before it hands on a key or a touch,
    /// if the main queue has not by then (docs/herdr-uikit-hook.md). A block
    /// that asks for another has it run in the same go. Whether one ran.
    fn before_input(&mut self) -> (bool, Vec<Event>) {
        let mut ran = false;
        let mut events = Vec::new();
        for _ in 0..8 {
            let waits = self.uikit.queue.contains(&Job::Marker);
            if !waits || self.uikit.timing != Timing::Pad || !self.input.strict() {
                break;
            }
            events.extend(self.apply(Step::Quiet));
            ran = true;
        }
        (ran, events)
    }

    /// Does `step` and reports what arrived and what went wrong.
    pub fn apply(&mut self, step: Step) -> Vec<Event> {
        let mut events = Vec::new();
        if step.is_by_hand() {
            let waits = self.uikit.dead || self.input.accent_waits();
            // A Delete takes it away where it waits.
            let here = self.ghost.accent_at(takes_accent(self.app.cursor()));
            let types = types_by_touch(step) || (step == Step::SoftDelete && !here);
            if waits && !self.uikit.spent && types {
                self.uikit.spent = true;
                self.ghost.accent_goes();
            }
            let ran;
            (ran, events) = self.before_input();
            let other = |key: Key| matches!(key, Key::Option | Key::AltDead);
            let key = match step {
                Step::Press(key) => !other(key),
                step => matches!(step, Step::Lift(_)),
            };
            if self.uikit.stalled && ran && !key && !self.steps().contains(&step) {
                // What the finger was for is not there any more, or Option is
                // not Alt there.
                return events;
            }
        }
        let mut faults = Vec::new();
        let before = self.app.cursor();
        let said = self.says();
        let types = |key: Key| key.is_letter();
        if !matches!(step, Step::Lift(_) | Step::SoftLetter)
            && !matches!(step, Step::Press(key) if types(key))
            && (step.is_by_hand() || step == Step::Resign || matches!(step, Step::Told(_)))
        {
            self.ghost.word = match step {
                Step::SwitchSource | Step::SwitchKorean => Word::Begins,
                _ => Word::Unknown,
            };
        }
        if step.is_by_hand() && !matches!(step, Step::Lift(_)) {
            self.uikit.overdue = self.uikit.tell || self.untold();
            self.uikit.forget_done();
        }
        self.observe(&mut events, &mut faults);
        self.act(step, &mut events, &mut faults);
        self.uikit.unsure &= !self.uikit.marked.is_empty() || self.uikit.types();
        if self.uikit.queue.is_empty() {
            // A key can wait for the terminal as well.
            let sent = !self.app.waiting && self.app.asked.is_none() && !self.paste;
            self.ghost.tokens.retain(|token| {
                let key = matches!(token.what, What::Key(_));
                token.what != What::PasteKey && !(key && sent && token.state == State::Loose)
            });
        }
        let out = self.input.drawn(&self.app);
        self.take(out, &mut events, &mut faults);
        self.fit(&mut events, &mut faults);
        self.first_responder(&mut events, &mut faults);
        if self.fit(&mut events, &mut faults) {
            self.first_responder(&mut events, &mut faults);
        }
        self.observe(&mut events, &mut faults);
        let cursor = self.app.cursor();
        let stays = |spot| match (spot, cursor) {
            (Some(Spot::Switch(to)), Some(Spot::Terminal(now))) => {
                to == now && step != Step::AnswerFailed
            }
            (spot, now) => spot == now,
        };
        self.latched &= stays(before);
        if self.uikit.queue.is_empty() {
            self.uikit.ended.clear();
        }
        self.uikit.moved |= !stays(before);
        let says = self.says();
        if says.is_empty() || step == Step::Remark {
            self.uikit.renews = false;
        } else if says != said {
            self.uikit.renews = true;
        }
        self.uikit.moved &= self.uikit.timing.is_mac() && !self.uikit.queue.is_empty();
        if stays(before) && before != cursor {
            // The terminal that a switch waited for is there.
            for place in [&mut self.maybe_armed, &mut self.prefix_waits] {
                if place.is_some() && *place == before {
                    *place = cursor;
                }
            }
        }
        if !stays(before) {
            // Back before UIKit was told, it goes on with the word.
            let coming = self.uikit.has_letters() && self.ghost.waits_at(cursor);
            let open = cursor.is_some() && self.uikit.word_spot == cursor;
            self.ghost.word = if coming || open {
                Word::Unknown
            } else {
                Word::Begins
            };
        }
        let gone = |spot: &mut Spot| !self.app.exists(*spot);
        self.uikit.accent_astray |= self.uikit.accent_spot.take_if(gone).is_some();
        // A popup that opens again has the same name, and is another place.
        self.uikit.word_spot.take_if(|spot| !self.app.exists(*spot));
        if !stays(before) {
            self.maybe_armed = self.prefix_waits;
            self.armed = false;
            // A Control-C that waited comes too late for what it was to stop.
            self.ghost.interrupted_too_late();
        }
        if self.uikit.queue.is_empty() {
            self.prefix_waits = None;
        }
        if !stays(before) && self.uikit.queue.contains(&Job::Again) {
            // A held Delete repeated just as the place changed (E4).
            self.ghost.loosen_keys("backspace");
            self.ghost.loosen_deletes(before);
            if self.uikit.undid {
                self.ghost.loosen_last_undone();
            }
        }
        // The letters behind it are none.
        self.uikit.repeated &= self.uikit.types();
        self.uikit.short &= self.uikit.has_letters();
        self.uikit.again &= self.uikit.repeated;
        if std::mem::take(&mut self.uikit.again) {
            if self.uikit.types() && stays(before) {
                self.uikit.again = true;
            } else if self.uikit.timing == Timing::Pad && !stays(before) {
                // A held key repeated just as the place changed: before it or
                // after it, nobody can tell.
                self.ghost.loosen(&self.uikit.holds());
            }
        }
        for down in &mut self.uikit.down {
            down.spot = cursor.filter(|_| stays(down.spot));
        }
        let fields = self.fields();
        let mut held = self.input.holds();
        // The sign of a key that Option is Alt for is no text.
        let alt = |token: &&Token| token.what == What::Key("alt-b");
        for _ in self.ghost.tokens.iter().filter(alt) {
            if let Some(at) = held.find(SYMBOL) {
                held.replace_range(at..at + SYMBOL.len(), "");
            }
        }
        held.push_str(&self.uikit.holds());
        let waits = self.app.waiting || self.app.asked.is_some() || self.paste;
        if (waits || self.uikit.queue.contains(&Job::Marker)) && self.ghost.may_come(ACCENT) {
            // An accent key with no first responder waits for the block or the
            // terminal, and has no text to show.
            held.push_str(ACCENT);
        }
        let down: Vec<_> = self
            .uikit
            .down
            .iter()
            .map(|down| crate::ghost::name(&stroke(down.key, down.char).key))
            .collect();
        let chords = self.uikit.queue.iter().filter_map(|job| match job {
            Job::Chord(key) => Some(crate::ghost::name(&stroke(*key, ' ').key)),
            _ => None,
        });
        let chords: Vec<_> = chords.collect();
        let way = Way {
            held: &held,
            quiet: self.uikit.queue.is_empty(),
            waits: self.app.waiting || self.app.asked.is_some() || self.paste,
            chords: &chords,
            down: &down,
            strict: self.input.strict(),
            dead: self.uikit.dead || self.input.accent_waits(),
        };
        self.ghost.check(&self.app, &fields, way, &mut faults);
        // A letter that is there, or gone, says nothing about the next one.
        let ghost = &self.ghost;
        self.uikit
            .ended
            .retain(|char| ghost.spot_of(char).is_some());
        faults.sort();
        faults.dedup();
        events.extend(faults.into_iter().map(Event::Fault));
        events
    }

    /// The window is laid out again. A software keyboard can leave no room
    /// for the terminal; whether that changed.
    fn fit(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) -> bool {
        let small = self.app.tight && !self.app.hardware && self.uikit.responder;
        let changed = std::mem::replace(&mut self.app.small, small) != small;
        if changed {
            let out = self.input.app_changed(&self.app, Step::Frame);
            self.take(out, events, faults);
        }
        changed
    }

    /// GPUI asks whether text is accepted, and UIKit follows the answer.
    fn first_responder(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let accepts = self.input.accepts(&self.app);
        // GPUI tells the window when the answer changes, and only then.
        let gained = !std::mem::replace(&mut self.uikit.accepted, accepts) && accepts;
        if accepts {
            if (gained || self.input.reclaims()) && !self.uikit.responder && !self.uikit.hidden {
                self.uikit.wanted = true;
            }
        } else if self.uikit.responder {
            self.drain(events, faults);
            self.uikit.responder = false;
            self.uikit.wanted = false;
            if !self.app.hardware && self.app.cursor().is_some() {
                // The keyboard closes under the cursor, and nobody hid it.
                faults.push(Fault::Dead);
            }
            self.commit_on_resign(events, faults);
        }
    }

    pub(crate) fn observe(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let types = (self.uikit.source, self.app.hardware);
        if std::mem::replace(&mut self.uikit.seen, types) != types {
            // The dead key is over (F70), and its accent waits for nothing.
            if self.input.accent_waits() {
                self.ghost.accent_goes();
            }
            let out = self.input.source_changes(&self.app);
            self.take(out, events, faults);
        }
        let out = self
            .input
            .observe(&self.app, self.uikit.responder, self.uikit.down.len());
        self.take(out, events, faults);
    }

    /// The text view gives up first responder: UIKit ends its composition by
    /// unmarking it.
    fn commit_on_resign(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        self.unmark(events, faults);
        self.uikit.marked.clear();
        self.uikit.forget_word();
        self.uikit.accent = None;
    }

    fn act(&mut self, step: Step, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let cursor = self.app.cursor();
        match step {
            Step::Press(key) => self.press(key, events, faults),
            Step::Repeat => self.repeat(events, faults),
            Step::Lift(key) => {
                // The text of a key comes before a person has it up again.
                self.uikit.accented &= !self.uikit.queue.is_empty();
                let Some(at) = self.uikit.down.iter().position(|down| down.key == key) else {
                    return;
                };
                let down = self.uikit.down.remove(at);
                if self.uikit.repeating == Some(key) {
                    self.uikit.repeating = None;
                }
                self.uikit.mixed &= !self.uikit.down.is_empty();
                if self.uikit.queue.contains(&Job::Chord(key)) {
                    self.uikit.queue.push_back(Job::ChordUp(key));
                    return;
                }
                let out = self.input.key_up(&self.app, &stroke(key, down.char).key);
                self.take(out, events, faults);
            }
            Step::SoftLetter => {
                let Some(char) = self.soft_letter() else {
                    return;
                };
                // No key types an accented letter, so it ends the latch.
                let accent = self.uikit.accent.is_some();
                let composing = !self.input.marked(&self.app).is_empty();
                let control = self.latched && !composing && !accent;
                self.typed_accent();
                if self.may_be_armed(cursor) {
                    let letter = stroke(Key::Letter, char);
                    self.excuse_chord(Key::Letter, char, cursor, &letter, control);
                } else if !self.soft_chord(cursor, char, control) {
                    self.ghost.typed_with(What::Char(char), cursor, control);
                    let free = cursor.is_some() && !self.ghost.is_held(cursor);
                    if self.uikit.source == Source::Syllables && !control && free {
                        self.ghost.joins();
                    }
                }
                self.typed_nowhere(cursor);
                self.latched &= composing;
                self.uikit.by_key = false;
                self.run(Job::Letter(char), events, faults);
            }
            Step::Dictate => {
                let Some(char) = self.letter() else {
                    return;
                };
                let control = std::mem::take(&mut self.latched);
                if self.may_be_armed(cursor) {
                    let letter = stroke(Key::Letter, char);
                    self.excuse_chord(Key::Letter, char, cursor, &letter, control);
                } else if !self.soft_chord(cursor, char, control) {
                    self.ghost.typed_with(What::Char(char), cursor, control);
                }
                self.typed_nowhere(cursor);
                self.uikit.forget_word();
                let out = self.input.insert(&self.app, false, &char.to_string());
                self.take(out, events, faults);
            }
            Step::SoftReturn | Step::SoftDelete => {
                if step == Step::SoftReturn && self.accent_open() {
                    let control = std::mem::take(&mut self.latched);
                    self.expect_key("enter", cursor, control);
                }
                let job = if step == Step::SoftReturn {
                    Job::TappedReturn
                } else {
                    Job::Tapped
                };
                self.run(job, events, faults);
            }
            Step::BandControl => {
                self.latched =
                    !self.latched && matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
                let out = self.input.band_control(&self.app);
                self.take(out, events, faults);
            }
            Step::BandEscape => {
                if self.uikit.marked.is_empty() && self.input.has_band(&self.app) {
                    let control = std::mem::take(&mut self.latched);
                    if self.may_be_armed(cursor) {
                        self.either(|sim| sim.expect_key("escape", cursor, control));
                    } else {
                        self.expect_key("escape", cursor, control);
                    }
                    let out = self.input.band_key(&self.app, &stroke(Key::Escape, ' '));
                    self.take(out, events, faults);
                    self.closed_by_key("escape", cursor);
                }
            }
            Step::HideKeyboard => {
                self.drain(events, faults);
                self.uikit.hidden = true;
                self.uikit.responder = false;
                self.uikit.wanted = false;
                self.commit_on_resign(events, faults);
            }
            Step::SwitchSource => {
                if !self.uikit.marked.is_empty() {
                    // The system ends the composition with the text it has.
                    self.accept(events, faults);
                }
                self.uikit.accent = None;
                self.uikit.dead = false;
                self.uikit.source = match self.uikit.source {
                    Source::Plain => Source::Composing,
                    Source::Composing | Source::Syllables => Source::Plain,
                };
                self.uikit.forget_word();
            }
            Step::SwitchKorean => {
                if !self.uikit.marked.is_empty() {
                    self.accept(events, faults);
                }
                self.uikit.accent = None;
                self.uikit.dead = false;
                self.uikit.forget_word();
                self.uikit.source = Source::Syllables;
            }
            Step::Accept => self.accept(events, faults),
            Step::AcceptPart => {
                let first: String = self.uikit.marked.chars().take(1).collect();
                self.uikit.marked.drain(..first.len());
                // The insertion replaces all marked text; the rest is marked
                // again in the same turn (docs/uikit-facts.md F21).
                let out = self.input.commit(&self.app, &first);
                self.take(out, events, faults);
                let out = self.input.mark(&self.app, &self.says());
                self.take(out, events, faults);
            }
            Step::Abandon => {
                self.uikit.taken = false;
                self.run(Job::Escape, events, faults);
            }
            Step::Turn => {
                self.uikit.told_early &= self.uikit.timing == Timing::Pad;
                self.uikit.accented = false;
                let queue = &mut self.uikit.queue;
                let next = if self.uikit.timing == Timing::Pad {
                    queue
                        .iter()
                        .position(|job| *job != Job::Marker)
                        .and_then(|at| queue.remove(at))
                } else {
                    queue.pop_front()
                };
                if let Some(job) = next {
                    self.run(job, events, faults);
                }
            }
            Step::Quiet => {
                self.uikit.told_early = false;
                self.uikit.accented = false;
                let queue = &mut self.uikit.queue;
                let marker = queue.iter().position(|job| *job == Job::Marker);
                if marker.and_then(|at| queue.remove(at)).is_some() {
                    self.block(events, faults);
                }
            }
            Step::Refresh => {
                self.uikit.marked = std::mem::take(&mut self.uikit.done);
                self.uikit.whole = self.uikit.done_whole;
                self.uikit.forget_done();
                self.uikit.by_key = false;
                let out = self.input.mark(&self.app, &self.says());
                self.take(out, events, faults);
            }
            Step::Remark => {
                let out = self.input.mark(&self.app, &self.says());
                self.take(out, events, faults);
            }
            Step::Told(reset) => {
                self.uikit.overdue = false;
                self.uikit.told_early = self.uikit.queue.contains(&Job::Marker);
                if self.uikit.timing == Timing::Pad && self.uikit.types() {
                    // A composition survives it. The app tells again.
                    self.tell(events, faults);
                    return;
                }
                if self.input.marked(&self.app).is_empty() {
                    if self.uikit.timing == Timing::Pad && reset == Reset::Forgets {
                        self.tell(events, faults);
                    }
                    self.close_syllable();
                    let shown = shown(self.app.tongue, &self.says());
                    let text = std::mem::take(&mut self.uikit.marked);
                    match reset {
                        Reset::Forgets => {}
                        Reset::Commits => {
                            let out = self.input.insert(&self.app, false, &shown);
                            self.take(out, events, faults);
                        }
                        Reset::Keeps => self.uikit.marked = text,
                    }
                }
                if std::mem::take(&mut self.uikit.tell) {
                    let out = self.input.told(&self.app);
                    self.take(out, events, faults);
                }
            }
            Step::Acquire => {
                self.uikit.responder = true;
                self.uikit.wanted = false;
            }
            Step::Resign => {
                self.drain(events, faults);
                self.uikit.responder = false;
                self.uikit.wanted = false;
                self.commit_on_resign(events, faults);
            }
            Step::TapPaste => {
                // At a terminal the paste is the app's to tell (`Out::Paste`).
                if matches!(cursor, Some(Spot::Field(..))) && self.input.strict() {
                    self.ghost.typed(What::Char(PASTED), cursor);
                }
                let out = self.input.tap_paste(&self.app);
                self.take(out, events, faults);
            }
            Step::PasteReady | Step::PasteFailed => {
                self.paste = false;
                if step == Step::PasteFailed {
                    self.ghost.tokens.retain(|token| token.what != What::Paste);
                }
                let out = self.input.paste_done(&self.app, step == Step::PasteReady);
                self.take(out, events, faults);
            }
            Step::TapField(field) => {
                if let Some(top) = self.app.open.last_mut() {
                    top.cursor = Some(field);
                }
                self.uikit.hidden = false;
                let out = self.input.tap_field(&self.app, field);
                self.take(out, events, faults);
            }
            Step::TapTerminal => {
                self.uikit.hidden = false;
                let out = self.input.tap_terminal(&self.app);
                self.take(out, events, faults);
            }
            _ => {
                self.change(step);
                let out = self.input.app_changed(&self.app, step);
                if let Step::TapOpen(surface) = step {
                    self.fill(surface);
                }
                self.take(out, events, faults);
            }
        }
    }

    /// The app puts text into fields of a surface that opened.
    fn fill(&mut self, surface: Surface) {
        for field in 0..surface.fields() {
            let Some(selected) = surface.opens_with(field).filter(|_| self.app.filled) else {
                continue;
            };
            if self.input.fill(&self.app, surface, field, FILLED, selected) {
                self.ghost.filled(Spot::Field(surface, field), selected);
            }
        }
    }

    /// Steps that only change what the app shows.
    fn change(&mut self, step: Step) {
        let app = &mut self.app;
        match step {
            Step::TapOpen(surface) => {
                app.menu = false;
                self.uikit.hidden = false;
                app.open.push(Open {
                    surface,
                    cursor: surface.starts_with_cursor().then_some(0),
                });
            }
            Step::TapClose => {
                app.busy = false;
                self.ghost.held = None;
                if let Some(open) = app.open.pop() {
                    self.ghost.closed(open.surface);
                }
            }
            Step::Job => {
                app.busy = true;
                let texts = self.fields();
                let waits = self.uikit.dead || self.input.accent_waits();
                if let Some(open) = self.app.open.last() {
                    let of = |((surface, _), _): &((Surface, u8), String)| *surface == open.surface;
                    let texts = texts.into_iter().filter(of).map(|(_, text)| text);
                    self.ghost.hold(open.surface, texts.collect(), waits);
                }
            }
            Step::JobDone => {
                app.busy = false;
                self.ghost.held = None;
            }
            Step::Menu => app.menu = true,
            Step::MenuGone => app.menu = false,
            Step::SwitchTab(name) => {
                app.menu = false;
                app.older = app.asked.replace(name);
            }
            Step::Detach | Step::Attach => {
                // The keyboard took its dead key with it. The app shows the
                // accent, and types it with whatever comes next.
                self.uikit.dead = false;
                app.hardware = step == Step::Attach;
                self.uikit.down.clear();
                self.uikit.repeating = None;
                self.uikit.mixed = false;
            }
            Step::Answer | Step::AnswerEarly => {
                if let Some(name) = app.older.take().or_else(|| app.asked.take()) {
                    let term = app.term(name);
                    self.ghost.answered(term);
                    let uikit = &mut self.uikit;
                    let keys = uikit.down.iter_mut().map(|down| &mut down.began);
                    for spot in keys.chain([&mut uikit.accent_spot, &mut uikit.word_spot]) {
                        if *spot == Some(Spot::Switch(term)) {
                            *spot = Some(Spot::Terminal(term));
                        }
                    }
                    app.shown = name;
                    app.waiting = step == Step::AnswerEarly;
                }
            }
            Step::AnswerFailed => {
                if app.older.take().is_none() {
                    app.asked = None;
                }
            }
            Step::RemoteFocus(name) => app.shown = name,
            Step::Popup => app.popup = true,
            Step::PopupGone => app.popup = false,
            Step::Resize => app.waiting = true,
            Step::Frame => {
                app.waiting = false;
                if app.link == Link::Dialed {
                    app.link = Link::Up;
                }
            }
            Step::ReportAll => {
                app.report_all = !app.report_all;
                app.reported = true;
                self.ghost.asks_for_releases(app.report_all);
            }
            Step::Drop => {
                app.link = Link::Down;
                app.asked = None;
                app.older = None;
                app.popup = false;
                app.waiting = false;
            }
            Step::Redial => {
                app.link = Link::Dialed;
                app.generation = !app.generation;
            }
            Step::Background => {
                app.background = true;
                self.uikit.down.clear();
                self.uikit.repeating = None;
                self.uikit.mixed = false;
            }
            Step::Return => app.background = false,
            Step::SwitchHost => {
                app.menu = false;
                app.shown = if app.shown == Name::Other {
                    Name::A
                } else {
                    Name::Other
                };
            }
            _ => {}
        }
    }

    pub(crate) fn take(&mut self, out: Vec<Out>, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        for out in out {
            match out {
                Out::Send(term, item) => {
                    self.ghost.sent(&self.app, term, &item, faults);
                    events.push(Event::Arrived(term, item));
                }
                Out::Did(did) => {
                    self.ghost.did(did, faults);
                    if let Did::Focus(surface, field) = did
                        && let Some(top) = self.app.open.last_mut()
                        && top.surface == surface
                    {
                        top.cursor = Some(field);
                    }
                }
                Out::Open(surface) => {
                    self.change(Step::TapOpen(surface));
                    let out = self.input.app_changed(&self.app, Step::TapOpen(surface));
                    self.fill(surface);
                    self.take(out, events, faults);
                }
                Out::Close => {
                    self.change(Step::TapClose);
                    let out = self.input.app_changed(&self.app, Step::TapClose);
                    self.take(out, events, faults);
                }
                Out::Paste => {
                    self.ghost.paste(self.app.cursor());
                    self.paste = true;
                }
                Out::AskQuiet => self.uikit.queue.push_back(Job::Marker),
                Out::AskTold => self.uikit.tell = true,
                Out::Keyboard => {
                    self.uikit.hidden = false;
                    if !self.uikit.responder {
                        self.uikit.wanted = true;
                    }
                }
                Out::Refused(why) => {
                    self.ghost.refused(why);
                    events.push(Event::Refused(why));
                }
                Out::Gone(surface) => {
                    let open = &mut self.app.open;
                    if let Some(at) = open.iter().rposition(|open| open.surface == surface) {
                        open.remove(at);
                        self.ghost.closed(surface);
                    }
                }
                Out::NotAsked => self.app.asked = self.app.older.take(),
                Out::EndComposition => {
                    self.uikit.marked.clear();
                    self.uikit.accent = None;
                }
                Out::Replace { held_keys } => {
                    let went = self.replace_view(held_keys);
                    let out = self.input.replaced(&self.app, went);
                    self.take(out, events, faults);
                }
            }
        }
    }

    /// herdr-uikit's retirement of the text view: the old view's callbacks
    /// reach nobody any more, and the new one is first responder if the old
    /// one was or was about to be.
    fn replace_view(&mut self, held_keys: bool) -> Replaced {
        let uikit = &mut self.uikit;
        if !held_keys && !uikit.down.is_empty() {
            return Replaced::KeyHeld;
        }
        uikit.marked.clear();
        uikit.forget_word();
        uikit.accent = None;
        uikit.queue.retain(|job| *job == Job::Marker);
        uikit.responder |= std::mem::take(&mut uikit.wanted);
        Replaced::Done {
            first_responder: uikit.responder,
        }
    }
}
