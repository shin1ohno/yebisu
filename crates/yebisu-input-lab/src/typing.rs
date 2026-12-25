//! Keys in a run: what a press or a repeat does, and UIKit's input source
//! working on it.
use std::collections::VecDeque;

use yebisu_input::{Answer, Mods, Stroke};

use crate::{
    app::{Spot, Surface},
    ghost::{Due, Fault, PASTED, State, Token, What},
    letters::{but_last, converted},
    machine::{Did, Machine, Out},
    sim::{ACCENT, Event, QUOTE, SYMBOL, Sim, stroke, takes_accent},
    step::{Key, Source},
    uikit::{Down, Job, Route, Timing},
};

impl<M: Machine> Sim<M> {
    /// UIKit gets a letter and puts the accent on it that it held back.
    pub(crate) fn typed_accent(&mut self, cursor: Option<Spot>) {
        let accent = self.uikit.accent.is_some()
            || self
                .uikit
                .queue
                .iter()
                .any(|job| matches!(job, Job::Accent(_)));
        if accent && self.uikit.source == Source::Plain && !self.accent_used() {
            // It stands before its letter.
            let at = self.ghost.tokens.len();
            self.ghost.typed(What::Char('^'), takes_accent(cursor));
            if let Some(letter) = at.checked_sub(1)
                && self.ghost.tokens[letter].state == State::Open
                && self
                    .uikit
                    .down
                    .last()
                    .is_some_and(|down| down.key.is_letter())
            {
                self.ghost.tokens.swap(letter, at);
            }
        }
    }

    /// Control-C: the person takes the composition back, and a letter still
    /// held was part of it.
    fn interrupt(&mut self) {
        let text = self.input.marked(&self.app);
        if !text.is_empty() {
            self.ghost.void(&text);
            for down in self
                .uikit
                .down
                .iter_mut()
                .filter(|down| down.key.is_letter())
            {
                down.spot = None;
            }
        }
    }

    /// A key is to arrive at the terminal, to edit the field, or to be told
    /// to the surface.
    pub(crate) fn expect_key(&mut self, key: &'static str, cursor: Option<Spot>, control: bool) {
        match (cursor, key) {
            // The second key of a chord, and no command.
            (Some(Spot::Terminal(_) | Spot::Switch(_)), _) if self.armed => self.armed = false,
            (Some(Spot::Terminal(_) | Spot::Switch(_)), _) => {
                self.ghost.typed_with(What::Key(key), cursor, control);
            }
            (Some(Spot::Field(surface, field)), "enter") => {
                self.expect(Did::Submit(surface, field), cursor);
            }
            (Some(Spot::Field(surface, field)), "escape") => {
                self.expect(Did::Cancel(surface, field), cursor);
            }
            (Some(Spot::Field(..)), "backspace") => self.ghost.typed(What::Erase, cursor),
            (Some(Spot::Field(surface, field)), "tab") => {
                let count = surface.fields();
                if count > 1 {
                    self.expect(Did::Focus(surface, (field + 1) % count), cursor);
                }
            }
            (Some(spot @ Spot::Field(..)), "left") => {
                self.ghost.selected.retain(|selected| *selected != spot);
                if !self.ghost.moved.contains(&spot) {
                    self.ghost.moved.push(spot);
                }
            }
            (None, "escape") if self.app.top().is_some() => self.expect(Did::Close, cursor),
            _ => {}
        }
    }

    /// A Control key; `waits`: what it means is decided when its turn comes.
    fn expect_chord(&mut self, key: &'static str, cursor: Option<Spot>, waits: bool) {
        if !waits {
            self.expect_key(key, cursor, true);
        } else if matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.ghost.typed_with(What::Key(key), cursor, true);
        }
    }

    /// All of `letters` are repeats of a key whose place was left: whether they
    /// compose anything here is not judged.
    fn may_not_be_here(&self, letters: &str, cursor: Option<Spot>) -> bool {
        letters.chars().all(|char| {
            let here = |token: &&Token| token.what == What::Char(char) && token.spot == cursor;
            let mut tokens = self.ghost.tokens.iter().filter(here);
            tokens.all(|token| token.state == State::Loose)
        })
    }

    /// What `expect` records may happen, and may not.
    fn either(&mut self, expect: impl FnOnce(&mut Self)) {
        let (tokens, dues) = (self.ghost.tokens.len(), self.ghost.due.len());
        expect(self);
        for token in self.ghost.tokens.iter_mut().skip(tokens) {
            token.state = State::Loose;
        }
        for due in self.ghost.due.iter_mut().skip(dues) {
            due.excused = true;
        }
    }

    /// The key may be the command of a chord, and may be typed.
    fn excuse_chord(
        &mut self,
        key: Key,
        char: char,
        cursor: Option<Spot>,
        stroke: &Stroke,
        control: bool,
    ) {
        if key.is_letter() {
            if self.input.strict() {
                self.ghost.due.push(Due {
                    did: Did::Chord,
                    spot: cursor,
                    excused: true,
                });
            }
            self.ghost.typed_with(What::Char(char), cursor, control);
        } else if let Key::Open(surface) = key {
            if let Some(did) = self.shortcut(surface) {
                self.ghost.due.push(Due {
                    did,
                    spot: cursor,
                    excused: true,
                });
            }
            return;
        } else {
            let name = crate::ghost::name(&stroke.key);
            let control = control || stroke.mods.has(Mods::CONTROL);
            self.ghost.typed_with(What::Key(name), cursor, control);
        }
        self.ghost.loosen_last();
    }

    /// Whether the app takes this letter for its prefix key.
    fn is_prefix(&self, char: char, control: bool) -> bool {
        self.input.strict() && control && char == 'a'
    }

    /// The prefix key made with the band's Control, or the letter after the
    /// prefix key, typed without a press.
    pub(crate) fn soft_chord(&mut self, cursor: Option<Spot>, char: char, control: bool) -> bool {
        let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
        let free = at_terminal && self.input.marked(&self.app).is_empty();
        if !free {
            return false;
        }
        if !std::mem::take(&mut self.armed) {
            self.armed = self.is_prefix(char, control);
            return self.armed;
        }
        if !control {
            self.expect(Did::Chord, cursor);
        }
        true
    }

    /// With no cursor on the screen the person has to be told. An open
    /// surface that waits for a tap on a field shows that by itself.
    pub(crate) fn typed_nowhere(&mut self, cursor: Option<Spot>) {
        self.ghost.unsaid |= self.input.strict() && cursor.is_none() && self.app.top().is_none();
    }

    fn expect(&mut self, did: Did, cursor: Option<Spot>) {
        if self.input.strict() {
            self.ghost.due.push(Due {
                did,
                spot: cursor,
                excused: false,
            });
        }
    }

    /// What a shortcut for `surface` does with what is open now.
    fn shortcut(&self, surface: Surface) -> Option<Did> {
        match self.app.top().map(|top| top.surface) {
            None => Some(Did::Open(surface)),
            // The palette's own shortcut closes it.
            Some(Surface::Palette) if surface == Surface::Palette => Some(Did::Close),
            Some(top) if surface == Surface::Settings && top != surface => Some(Did::Open(surface)),
            Some(_) => None,
        }
    }

    /// The app may use Escape, or a closing Return, for itself.
    pub(crate) fn closed_by_key(&mut self, _: &'static str, _: Option<Spot>) {}

    pub(crate) fn press(&mut self, key: Key, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let cursor = self.app.cursor();
        let char = match key {
            Key::Letter | Key::Second => match self.letter() {
                Some(char) => char,
                None => return,
            },
            Key::Accent => '^',
            Key::Quote => QUOTE,
            _ => ' ',
        };
        let mut stroke = stroke(key, char);
        let app_marked = !self.input.marked(&self.app).is_empty();
        // Whatever the key is, it uses the accent up.
        let dead = std::mem::take(&mut self.uikit.dead) && !self.latched;
        let types = matches!(key, Key::Option)
            && !(self.app.option_is_alt
                && matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))));
        let accented = dead && (key.is_letter() || types);
        if accented {
            let typed = stroke.text.take().unwrap_or_default();
            stroke.text = Some(format!("{ACCENT}{typed}"));
            self.ghost.accent_follows(takes_accent(cursor));
        } else if dead {
            self.ghost.accent_stays(&self.app);
            if key == Key::Tab && matches!(cursor, Some(Spot::Field(..))) {
                // Tab selects what is in the field it goes to.
                self.ghost.loosen(ACCENT);
            }
        }
        let chord = stroke.mods.has(Mods::COMMAND) || stroke.mods.has(Mods::CONTROL);
        let coming = self.coming(cursor, String::new());
        let composes = self.uikit.source == Source::Composing && self.uikit.responder;
        let marked = if app_marked {
            self.uikit.marked.clone()
        } else {
            String::new()
        };
        let left = self.coming(cursor, marked);
        let korean = self.uikit.source == Source::Syllables;
        for char in self.uikit.holds().chars() {
            self.ghost.excuse(char, cursor);
        }
        // A Control chord means what it means when its turn comes.
        let waits = self.uikit.timing.is_mac()
            && matches!(key, Key::Interrupt | Key::Control | Key::Prefix);
        let control = self.latched && !app_marked;
        let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
        let back = cursor.is_some() && self.maybe_armed == cursor;
        let chorded = at_terminal && !app_marked && !waits && key != Key::Prefix && self.armed;
        match key {
            // One that came after makes it no clearer.
            Key::Prefix if at_terminal && !waits && back => {}
            _ if at_terminal && !waits && back => {
                self.maybe_armed = None;
                self.excuse_chord(key, char, cursor, &stroke, control);
            }
            _ if chorded => {
                self.armed = false;
                if key.is_letter() && !control {
                    self.expect(Did::Chord, cursor);
                }
            }
            Key::Letter | Key::Second if at_terminal && self.is_prefix(char, control) => {
                self.armed = true;
            }
            Key::Prefix => {
                // In a composition it is the input source's.
                if at_terminal && !waits && !app_marked {
                    self.armed = !self.armed;
                }
            }
            Key::Option if at_terminal && self.app.option_is_alt => {
                self.expect_key("alt-b", cursor, control);
            }
            Key::Option => {
                let symbol = SYMBOL.chars().next().unwrap_or_default();
                self.ghost.typed(What::Char(symbol), takes_accent(cursor));
            }
            Key::Quote => {
                self.ghost
                    .typed_with(What::Char(char), takes_accent(cursor), control);
            }
            Key::Letter | Key::Second => {
                self.ghost.typed_with(What::Char(char), cursor, control);
                // The press that brings the text view back can be too early
                // for the input source.
                let digits = matches!(cursor, Some(Spot::Field(surface, _)) if surface.digits());
                let source = self.uikit.source == Source::Composing && !digits;
                let free = self.uikit.responder && !self.latched;
                if source && free && cursor.is_some() {
                    self.ghost.composes();
                }
            }
            // With a latched modifier it is a key like any other. On an iPad
            // it is text from the start: an accent, marked.
            Key::Accent if self.latched || self.uikit.timing == Timing::Pad => {
                self.ghost
                    .typed_with(What::Char(char), takes_accent(cursor), control);
                if !self.latched && !self.uikit.responder {
                    if self.input.strict() {
                        // The keyboard keeps it for the next letter.
                        self.uikit.dead = true;
                    } else {
                        self.ghost.loosen(ACCENT);
                    }
                }
            }
            Key::Accent if !self.uikit.responder => {
                self.ghost.typed(What::Char(char), takes_accent(cursor));
                self.ghost.loosen(ACCENT);
            }
            // It types nothing before its letter.
            Key::Accent => {}
            // With marked text these are the input source's; it uses them up.
            Key::Return if app_marked && self.accent_open() && !self.uikit.types() => {
                self.expect_key("enter", cursor, control);
            }
            // An open accent has no use for them.
            Key::Escape | Key::Arrow | Key::Control
                if app_marked && !waits && self.accent_open() =>
            {
                if key == Key::Escape {
                    // It may take the accent back as well.
                    self.ghost.loosen(ACCENT);
                }
                let name = crate::ghost::name(&stroke.key);
                self.expect_key(name, cursor, control || key == Key::Control);
            }
            Key::Delete if app_marked && !composes => {}
            Key::Delete if dead && self.ghost.accent_at(takes_accent(cursor)) => {
                self.ghost.void(ACCENT);
            }
            Key::Return if app_marked && !(composes && left.is_empty()) => {}
            // Known loss: behind a Delete that empties the composition UIKit
            // uses these up, and herdr-uikit tells nobody.
            Key::Escape | Key::Arrow | Key::Tab | Key::Function if app_marked => {}
            // So they are when the letter before them is only on its way.
            Key::Return if !coming.is_empty() => {
                if self.may_not_be_here(&coming, cursor) {
                    self.either(|sim| sim.expect_key("enter", cursor, control));
                }
                self.uikit.ended.push_str(&coming);
            }
            Key::Escape if !coming.is_empty() => {
                if self.may_not_be_here(&coming, cursor) {
                    self.either(|sim| sim.expect_key("escape", cursor, control));
                }
                self.ghost.void(&coming);
                self.uikit.ended.push_str(&coming);
            }
            Key::Return => self.expect_key("enter", cursor, control),
            Key::Escape => self.expect_key("escape", cursor, control),
            // It takes the last letter of what is there when its turn comes,
            // and the character before it when nothing is.
            Key::Delete if composes => match left.chars().next_back() {
                Some(last) => {
                    if !app_marked && self.may_not_be_here(&left, cursor) {
                        self.either(|sim| sim.expect_key("backspace", cursor, control));
                    }
                    self.ghost.loosen(&last.to_string());
                }
                None => self.expect_key("backspace", cursor, control),
            },
            // Behind another one it may take the syllable apart or find it
            // gone.
            Key::Delete if self.uikit.responder && korean && self.deletes_coming() => {
                self.expect_key("backspace", cursor, control);
                self.ghost.loosen_last();
                self.ghost.loosen(&self.input.waiting());
                self.ghost.loosen(&self.uikit.holds());
            }
            // It takes the syllable apart.
            Key::Delete
                if self.uikit.responder && (self.has_syllable() || self.waits_unmarked()) => {}
            Key::Delete => self.expect_key("backspace", cursor, control),
            Key::Arrow => self.expect_key("left", cursor, control),
            Key::Tab => self.expect_key("tab", cursor, control),
            Key::Function => self.expect_key("f1", cursor, control),
            Key::Interrupt => {
                // In a field it says nothing about the composition.
                if !waits && at_terminal {
                    if !(self.accent_open() && self.uikit.types()) {
                        self.interrupt();
                    }
                    self.ghost.void(&coming);
                }
                self.expect_chord("c", cursor, waits);
            }
            // While a composition is open it is the input source's.
            Key::Control if app_marked && !waits => {}
            Key::Control => self.expect_chord("e", cursor, waits),
            Key::Paste if matches!(cursor, Some(Spot::Field(..))) => {
                if self.input.strict() {
                    self.ghost.typed(What::Char(PASTED), cursor);
                }
            }
            Key::Paste => self.ghost.paste_key(cursor),
            Key::Open(surface) => {
                // With Control latched it is another key.
                let latched = self.latched && at_terminal;
                if let Some(did) = self.shortcut(surface).filter(|_| !latched) {
                    self.expect(did, cursor);
                }
            }
        }
        if !waits && !matches!(key, Key::Open(_) | Key::Paste | Key::Accent) {
            self.typed_nowhere(cursor);
        }
        // The input source's keys do not use the latch up.
        self.latched &= app_marked && !chord;
        // herdr-uikit's routing (key_routing.rs).
        let mut route = Route::UiKit;
        let mut out = Vec::new();
        let printable = key.is_letter() || matches!(key, Key::Accent | Key::Option);
        let uikit_first = !chord
            && (app_marked
                || (printable && self.uikit.source != Source::Plain && {
                    let (first, asks) = self.input.ime_press(&self.app, key == Key::Option);
                    out = asks;
                    first
                }));
        self.uikit.accented |= key == Key::Accent;
        // Until all are up it cannot be told which one repeats.
        self.uikit.mixed |= !self.uikit.down.is_empty();
        // The press is down before the app hears of it.
        self.uikit.repeating = Some(key);
        self.uikit.down.push(Down {
            key,
            char,
            route,
            spot: cursor.filter(|_| !chorded),
            control,
            accented,
        });
        self.observe(events, faults);
        if self.uikit.timing.is_mac() && !waits {
            // Any other press makes the chords that wait run first.
            let chords: Vec<Job> = self
                .uikit
                .queue
                .iter()
                .copied()
                .filter(|job| matches!(job, Job::Chord(_) | Job::ChordUp(_)))
                .collect();
            self.uikit
                .queue
                .retain(|job| !matches!(job, Job::Chord(_) | Job::ChordUp(_)));
            for chord in chords {
                self.run(chord, events, faults);
            }
        }
        if chord && stroke.mods.has(Mods::CONTROL) {
            self.input.control_down();
        }
        if waits {
            route = Route::App;
            self.uikit.queue.push_back(Job::Chord(key));
        } else if !uikit_first {
            let before = self.input.before_caret(&self.app);
            let korean = key == Key::Delete && self.uikit.source == Source::Syllables;
            let syllable = korean && self.has_syllable();
            let (answer, asks) = self.input.key_down(&self.app, &stroke, false);
            if answer == Answer::Taken {
                route = Route::App;
                let after = self.input.before_caret(&self.app);
                if korean && let Some(gone) = before.strip_prefix(after.as_str()) {
                    // The app deletes a syllable whole, and the Delete that
                    // was expected stands for one letter of it.
                    self.ghost
                        .loosen(if syllable { gone } else { but_last(gone) });
                }
            } else if key == Key::Delete {
                // It counts when UIKit does it.
                self.ghost.tokens.pop_if(|token| token.what == What::Erase);
            }
            out.extend(asks);
        }
        if let Some(down) = self.uikit.down.last_mut() {
            down.route = route;
        }
        if route == Route::UiKit && self.uikit.responder {
            if key.is_letter() {
                self.typed_accent(cursor);
            }
            if accented {
                self.uikit.queue.push_back(Job::Accented(char));
            } else {
                self.type_key(key, char, events, faults);
            }
            if app_marked && uikit_first {
                self.announce(false, events, faults);
            }
        } else if route == Route::UiKit && !self.uikit.hidden {
            self.uikit.wanted = true;
        }
        if key.is_letter() && !self.uikit.responder && self.input.accepts(&self.app) {
            // A printable press takes the text view back, also when the
            // person hid the keyboard (herdr-uikit recover_text_responder).
            self.uikit.hidden = false;
            self.uikit.wanted = true;
        }
        self.take(out, events, faults);
        let prefix = key == Key::Prefix && at_terminal && (waits || !app_marked);
        if prefix && !self.uikit.queue.is_empty() {
            self.prefix_waits = cursor;
        }
    }

    /// The app hears of a press that UIKit gets without asking it.
    fn announce(&mut self, repeat: bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.timing == Timing::Announced {
            let out = self.input.forwarded_press(repeat);
            self.take(out, events, faults);
        }
    }

    /// The app tells UIKit that the text changed. It delivers what it has; with
    /// no key on its way its composition ends without a word.
    pub(crate) fn tell(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.types() {
            self.drain(events, faults);
        } else {
            self.uikit.marked.clear();
            self.close_syllable();
        }
    }

    /// UIKit delivers all it holds, in order. Markers stay.
    pub(crate) fn drain(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.timing != Timing::Pad {
            return;
        }
        let queue = std::mem::take(&mut self.uikit.queue);
        let (markers, jobs): (VecDeque<_>, VecDeque<_>) =
            queue.into_iter().partition(|job| *job == Job::Marker);
        self.uikit.queue = markers;
        for job in jobs {
            self.run(job, events, faults);
        }
    }

    /// UIKit's text system gets a press.
    fn type_key(&mut self, key: Key, char: char, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let job = match key {
            Key::Letter | Key::Second | Key::Quote => Job::Letter(char),
            Key::Accent => Job::Accent(char),
            // A key the app declined comes back as text only to end a
            // composition; it is not offered twice (herdr-uikit editing.rs).
            Key::Return if !self.uikit.accepts_control() => return,
            Key::Return => Job::Return,
            Key::Escape => Job::Escape,
            // Outside a composition the app was asked, and declined it.
            Key::Delete if self.input.marked(&self.app).is_empty() => Job::Declined,
            Key::Delete => Job::Delete,
            _ => return,
        };
        match self.uikit.timing {
            Timing::AtOnce => self.run(job, events, faults),
            // UIKit ends a composition inside the press, and what was typed
            // before comes first.
            Timing::Pad if matches!(job, Job::Return | Job::Escape | Job::Accent(_)) => {
                // An accent is marked only then.
                let accent = matches!(job, Job::Accent(_));
                let is_it = |token: &mut Token| accent && token.what == What::Char(char);
                let token = self.ghost.tokens.pop_if(is_it);
                self.drain(events, faults);
                self.ghost.tokens.extend(token);
                self.run(job, events, faults);
            }
            _ => self.uikit.queue.push_back(job),
        }
    }

    pub(crate) fn repeat(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let Some(down) = self.repeating() else {
            return;
        };
        let mut cursor = self.app.cursor();
        if down.key == Key::Quote {
            cursor = takes_accent(cursor);
        }
        let stroke = stroke(down.key, down.char);
        // Only the place the key went down in gets its repeats.
        let expected = down.spot.is_some();
        match down.route {
            Route::App => {
                // A repeat may not pass text that is still being composed.
                let expected = expected && self.input.marked(&self.app).is_empty();
                if expected && down.accented {
                    self.ghost.typed(What::Char('^'), takes_accent(cursor));
                }
                if expected && down.key.is_letter() {
                    self.ghost
                        .typed_with(What::Char(down.char), cursor, down.control);
                } else if expected && self.key_repeats(down.key, cursor) {
                    let control = down.control || stroke.mods.has(Mods::CONTROL);
                    self.expect_key(crate::ghost::name(&stroke.key), cursor, control);
                }
                let (_, out) = self.input.key_down(&self.app, &stroke, true);
                self.take(out, events, faults);
            }
            Route::UiKit if self.uikit.responder => {
                if down.key.is_letter() {
                    self.ghost
                        .typed(What::Char(down.char), cursor.filter(|_| expected));
                    self.uikit.again = expected;
                    if !expected && self.uikit.mixed {
                        self.ghost.excuse(down.char, cursor);
                    }
                }
                if down.key == Key::Delete {
                    self.uikit.queue.push_back(Job::Again);
                } else {
                    self.type_key(down.key, down.char, events, faults);
                }
                self.announce(true, events, faults);
            }
            Route::UiKit => {}
        }
    }

    /// Keys a program is told of again while they are held. The app's own
    /// and the input source's are not among them.
    fn key_repeats(&self, key: Key, cursor: Option<Spot>) -> bool {
        match key {
            Key::Arrow | Key::Delete => true,
            // A field and its surface hear of these once.
            Key::Return
            | Key::Escape
            | Key::Tab
            | Key::Function
            | Key::Control
            | Key::Interrupt => {
                matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)))
            }
            _ => false,
        }
    }

    /// What becomes of `letters` with the keys typed at the cursor that the
    /// input source has not worked on yet.
    fn coming(&self, cursor: Option<Spot>, mut letters: String) -> String {
        if cursor.is_none() {
            return String::new();
        }
        if self.uikit.source != Source::Composing {
            return String::new();
        }
        let here = |char: &char| {
            if self.uikit.ended.contains(*char) {
                return false;
            }
            let what = What::Char(*char);
            let mut tokens = self.ghost.tokens.iter();
            tokens.any(|token| token.what == what && token.spot == cursor)
        };
        for job in &self.uikit.queue {
            match job {
                Job::Letter(char) if here(char) => letters.push(*char),
                // It takes the last one of them away.
                Job::Delete | Job::Again | Job::Declined => {
                    letters.pop();
                }
                _ => {}
            }
        }
        letters
    }

    /// The composition as UIKit marks it.
    pub(crate) fn says(&self) -> String {
        if self.uikit.whole {
            converted(&self.uikit.marked)
        } else {
            self.uikit.marked.clone()
        }
    }

    /// UIKit waits for the letter of a dead key.
    pub(crate) fn accent_open(&self) -> bool {
        self.uikit.source == Source::Plain && self.uikit.marked == ACCENT
    }

    /// The input source works on one key.
    pub(crate) fn run(&mut self, job: Job, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let cursor = self.app.cursor();
        let digits = matches!(cursor, Some(Spot::Field(surface, _)) if surface.digits());
        let composing = !self.uikit.marked.is_empty();
        let out = match job {
            Job::Marker => {
                // The app tells UIKit in the same block. With a key on its
                // way a composition survives that.
                let mut did = crate::machine::Quiet::Ran;
                if self.input.drains() {
                    did = crate::machine::Quiet::Told;
                    if !self.uikit.has_key() {
                        self.uikit.marked.clear();
                        self.close_syllable();
                    }
                }
                self.input.quiet(&self.app, did)
            }
            Job::Chord(key) => {
                if key == Key::Interrupt
                    && matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)))
                {
                    self.interrupt();
                }
                if key != Key::Prefix || self.prefix_waits.is_none() {
                    self.typed_nowhere(cursor);
                }
                let chorded = std::mem::take(&mut self.armed);
                let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
                if key == Key::Prefix {
                    // It is for the place it was pressed in.
                    let here = at_terminal && self.prefix_waits == cursor;
                    self.armed = here && !chorded;
                    self.maybe_armed = None;
                    self.prefix_waits = None;
                } else {
                    let name = crate::ghost::name(&stroke(key, ' ').key);
                    self.ghost.its_turn(name, cursor.filter(|_| !chorded));
                }
                let (_, out) = self.input.key_down(&self.app, &stroke(key, ' '), false);
                out
            }
            Job::ChordUp(key) => self.input.key_up(&self.app, &stroke(key, ' ').key),
            Job::Letter(char) if self.uikit.source == Source::Composing => {
                self.uikit.marked.push(char);
                self.ghost.composed(char);
                self.uikit.whole = false;
                let out = self.input.mark(&self.app, &self.says());
                if self.input.marked(&self.app).is_empty() {
                    // It was used as a key; holding it down adds nothing.
                    for down in &mut self.uikit.down {
                        if down.char == char {
                            down.spot = None;
                        }
                    }
                }
                out
            }
            // The number row types digits in every layout.
            Job::Letter(char) if self.uikit.source == Source::Syllables && !digits => {
                self.type_syllable(char, events, faults);
                Vec::new()
            }
            Job::Letter(char) if self.uikit.timing == Timing::Pad && self.accent_open() => {
                // Another key used the accent up: the letter replaces it.
                self.uikit.marked.clear();
                self.input.insert(&self.app, false, &char.to_string())
            }
            Job::Letter(char) => {
                let mut text: String = self.uikit.accent.take().into_iter().collect();
                text.push_str(&std::mem::take(&mut self.uikit.marked));
                text.push(char);
                self.input.insert(&self.app, false, &text)
            }
            Job::Accented(char) => {
                self.uikit.marked.clear();
                let text = format!("{ACCENT}{char}");
                self.input.insert(&self.app, false, &text)
            }
            Job::Accent(char) if self.uikit.timing == Timing::Pad => {
                self.uikit.marked = char.into();
                self.uikit.dead = true;
                self.input.mark(&self.app, &self.uikit.marked)
            }
            Job::Accent(char) => {
                self.uikit.accent = Some(char);
                Vec::new()
            }
            Job::Return | Job::TappedReturn if self.accent_open() => {
                // One string that ends in a carriage return.
                let text = std::mem::take(&mut self.uikit.marked) + "\r";
                self.input.insert(&self.app, false, &text)
            }
            Job::Escape if self.accent_open() => {
                // UIKit does not tell the app.
                self.uikit.marked.clear();
                self.ghost.loosen(ACCENT);
                Vec::new()
            }
            Job::Return | Job::TappedReturn if composing => {
                self.accept(false, events, faults);
                Vec::new()
            }
            Job::Return | Job::TappedReturn => {
                // A lone control character is a key (herdr-uikit editing.rs).
                // Of a composing source it is expected since the press.
                if job == Job::TappedReturn || self.uikit.source != Source::Composing {
                    let control = std::mem::take(&mut self.latched);
                    self.expect_key("enter", cursor, control);
                    if self.input.accent_waits() {
                        self.ghost.accent_waits_on();
                    }
                }
                self.tap(Key::Return)
            }
            Job::Escape if composing => {
                self.uikit.marked.clear();
                // Only what is shown as a composition can be taken back.
                let text = self.input.marked(&self.app);
                self.ghost.void(&text);
                if self.input.marked(&self.app).is_empty() {
                    Vec::new()
                } else {
                    self.input.insert(&self.app, true, "")
                }
            }
            Job::Escape => Vec::new(),
            Job::Tapped
                if self.input.accent_waits() && self.ghost.accent_at(takes_accent(cursor)) =>
            {
                self.uikit.marked.clear();
                self.uikit.dead = false;
                self.ghost.void(ACCENT);
                self.tap(Key::Delete)
            }
            Job::Delete | Job::Again | Job::Tapped | Job::Declined | Job::OldDelete
                if composing =>
            {
                let gone: String = self.uikit.marked.pop().into_iter().collect();
                if self.input.marked(&self.app).contains(&gone) {
                    self.ghost.void(&gone);
                } else {
                    // herdr-uikit has nobody to tell.
                    self.ghost.loosen(&gone);
                }
                if self.uikit.marked.is_empty() {
                    if self.input.marked(&self.app).is_empty() {
                        Vec::new()
                    } else {
                        self.input.insert(&self.app, true, "")
                    }
                } else {
                    self.uikit.whole = true;
                    self.input.mark(&self.app, &self.says())
                }
            }
            Job::Delete | Job::Again | Job::Tapped | Job::Declined | Job::OldDelete
                if !self.uikit.open.is_empty() =>
            {
                self.shorten_syllable(events, faults);
                Vec::new()
            }
            Job::OldDelete => {
                // It acts where it was pressed, if that is still there.
                let before = self.fields();
                let held = self.input.holds();
                let out = self.tap(Key::Delete);
                let holds = self.input.holds();
                let gone = held.chars().filter(|char| !holds.contains(*char));
                self.ghost.loosen(&gone.collect::<String>());
                for ((_, before), (_, after)) in before.iter().zip(self.fields()) {
                    let gone = before.chars().filter(|char| !after.contains(*char));
                    self.ghost.loosen(&gone.collect::<String>());
                }
                out
            }
            // herdr-uikit deletes the character that it reads before the
            // caret. One can stand for two letters.
            Job::Declined => self.erase_before_caret(true),
            Job::Again => self.erase_before_caret(false),
            Job::Delete | Job::Tapped
                if self.waits_unmarked() || !self.input.marked(&self.app).is_empty() =>
            {
                self.erase_before_caret(true)
            }
            Job::Delete | Job::Tapped => {
                // Of a composing source it is expected since the press.
                if job == Job::Tapped || self.uikit.source != Source::Composing {
                    let control = std::mem::take(&mut self.latched);
                    self.expect_key("backspace", cursor, control);
                    self.before_the_rest();
                }
                // Of two letters in one character the Delete stands for one.
                let before = self.input.before_caret(&self.app);
                let delete = stroke(Key::Delete, ' ');
                let (answer, mut out) = self.input.key_down(&self.app, &delete, false);
                out.extend(self.input.key_up(&self.app, &delete.key));
                if answer == Answer::Pass {
                    // herdr-uikit deletes what it reads before the caret.
                    out.extend(self.input.erase(&self.app, 1));
                }
                let after = self.input.before_caret(&self.app);
                if let Some(gone) = before.strip_prefix(after.as_str()) {
                    self.ghost.loosen(but_last(gone));
                }
                out
            }
        };
        self.take(out, events, faults);
    }

    /// UIKit made the last token of a key in its queue: it was pressed before
    /// the letters that are still there.
    pub(crate) fn before_the_rest(&mut self) {
        let coming: Vec<char> = self.uikit.holds().chars().collect();
        let tokens = &mut self.ghost.tokens;
        let first = tokens
            .iter()
            .position(|token| matches!(token.what, What::Char(char) if coming.contains(&char)));
        if let Some(first) = first
            && let Some(last) = tokens.pop()
        {
            tokens.insert(first, last);
        }
    }

    fn tap(&mut self, key: Key) -> Vec<Out> {
        let stroke = stroke(key, ' ');
        let (_, mut out) = self.input.key_down(&self.app, &stroke, false);
        out.extend(self.input.key_up(&self.app, &stroke.key));
        out
    }

    /// The composition is accepted: UIKit inserts its text, and at times
    /// unmarks it first and then inserts the same text.
    pub(crate) fn accept(&mut self, twice: bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = self.uikit.marked.clone();
        if self.uikit.timing == Timing::Pad && !twice {
            // docs/uikit-facts.md F13, F14a: marked once more, then unmarked.
            let out = self.input.mark(&self.app, &converted(&text));
            self.take(out, events, faults);
            self.uikit.marked.clear();
            self.unmark(events, faults);
            return;
        }
        // F14b: Escape in Zhuyin inserts the text. On a Mac an unmark can
        // come before the same insertion.
        if twice && self.uikit.timing != Timing::Pad {
            let out = self.input.mark(&self.app, &converted(&text));
            self.take(out, events, faults);
            self.unmark(events, faults);
        }
        self.uikit.marked.clear();
        let out = self.input.commit(&self.app, &text);
        self.take(out, events, faults);
    }

    /// `unmarkText`: herdr-uikit reads the app's marked text and commits it.
    pub(crate) fn unmark(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = self.input.marked(&self.app);
        if !text.is_empty() {
            let out = self.input.insert(&self.app, true, &text);
            self.take(out, events, faults);
        }
    }
}
