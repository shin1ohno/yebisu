//! Keys in a run: what a press or a repeat does, and UIKit's input source
//! working on it.
use std::collections::VecDeque;

use yebisu_input::{Answer, Mods};

use crate::{
    app::Spot,
    ghost::{Fault, PASTED, State, Token, What},
    letters::{COMMA, converted},
    machine::{Did, Machine, Out},
    sim::{ACCENT, Event, QUOTE, SYMBOL, Sim, stroke, takes_accent},
    step::{Key, Source, Tongue},
    uikit::{Down, Job, Route, Timing},
};

impl<M: Machine> Sim<M> {
    /// UIKit gets a letter and puts the accent on it that it held back.
    pub(crate) fn typed_accent(&mut self) {
        let accent = self.uikit.accent.is_some()
            || self
                .uikit
                .queue
                .iter()
                .any(|job| matches!(job, Job::Accent(_)));
        if accent && self.uikit.source == Source::Plain && !self.accent_used() {
            // It stands before its letter. For a place that is gone it is
            // refused aloud.
            let astray = std::mem::take(&mut self.uikit.accent_astray);
            self.ghost.unsaid |= astray && self.input.strict();
            let at = self.ghost.tokens.len();
            let spot = self.uikit.accent_spot.take();
            self.ghost.typed(What::Char('^'), spot);
            if let [.., letter, accent] = &mut *self.ghost.tokens {
                accent.anywhere = letter.spot != spot;
            }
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

    pub(crate) fn press(&mut self, key: Key, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let cursor = self.place_to_be();
        // Before this key closes something.
        let top = self.has_top();
        let char = match key {
            Key::Letter | Key::Second => match self.letter() {
                Some(char) => char,
                None => return,
            },
            Key::Accent => '^',
            Key::Quote => QUOTE,
            Key::Comma => ',',
            _ => ' ',
        };
        let mut stroke = stroke(key, char);
        self.uikit.taken = false;
        let marked = self.input.composes(&self.app);
        let unasked = self.input.holds_press(&self.app);
        // Whatever the key is, it uses the accent up. A letter has it in its
        // characters, wherever it is typed (F67, F70).
        let dead = std::mem::take(&mut self.uikit.dead);
        let waits = dead || self.input.accent_waits();
        // Whether an accent waits at the cursor for this key.
        let spent = std::mem::take(&mut self.uikit.spent);
        let accents = dead && !spent && self.ghost.accent_at(takes_accent(cursor));
        // A Delete takes it away.
        let takes = key == Key::Delete
            && !self.latched
            && !spent
            && self.ghost.accent_at(takes_accent(cursor));
        if waits && !spent && !takes {
            self.ghost.accent_goes();
        }
        let types = matches!(key, Key::Option)
            && !(self.app.option_is_alt
                && matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))));
        let accented = dead && (key.is_letter() || types);
        if accented {
            let typed = stroke.text.take().unwrap_or_default();
            stroke.text = Some(format!("{ACCENT}{typed}"));
        }
        // The app takes a Space for the accent alone (E13), also one that may be
        // the second key of a chord.
        let sure = dead && self.ghost.accent_at(takes_accent(cursor));
        let ended = key == Key::Space && !sure && self.accent_ended(cursor);
        if waits && key == Key::Tab && matches!(cursor, Some(Spot::Field(..))) {
            // Tab selects what is in the field it goes to.
            self.ghost.loosen(ACCENT);
        }
        let chord = stroke.mods.has(Mods::COMMAND) || stroke.mods.has(Mods::CONTROL);
        let composes = self.uikit.source == Source::Composing && self.uikit.responder;
        let coming = if self.uikit.source == Source::Composing {
            self.coming(cursor, String::new())
        } else {
            String::new()
        };
        let left = self.composition_left(cursor);
        // A Delete that is on its way ends the composition as well. What is
        // pressed behind it waits for that and is no key of the input source.
        let app_marked = marked && !(composes && left.is_empty());
        for char in self.uikit.holds().chars() {
            self.ghost.excuse(char, cursor);
        }
        // A Control chord means what it means when its turn comes.
        let waits = self.uikit.timing.is_mac()
            && matches!(key, Key::Interrupt | Key::Control | Key::Prefix);
        let control = self.latched && !app_marked;
        let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
        let back = cursor.is_some() && self.maybe_armed == cursor;
        // The app is not told of repeats, so behind one the core can have
        // another count of what is on its way.
        let repeats = self.uikit.repeated || self.uikit.queue.contains(&Job::Again);
        self.uikit.unsure |= composes && repeats;
        // It ends a word in Pinyin, and the core does not know which key it is.
        let comma = self.app.tongue == Tongue::Pinyin && self.uikit.queue.contains(&Job::Comma);
        // Whether it accepts the composition before it.
        let mut accepts = false;
        let zhuyin = self.app.tongue == Tongue::Zhuyin;
        // What the press itself does is not judged, so nor are its repeats.
        let mut excused = at_terminal && !waits && back && key != Key::Prefix;
        let chorded = at_terminal && !app_marked && !waits && key != Key::Prefix && self.armed;
        match key {
            // One that came after makes it no clearer.
            Key::Prefix if at_terminal && !waits && back => {}
            _ if at_terminal && !waits && back => {
                self.maybe_armed = None;
                self.excuse_chord(key, char, cursor, &stroke, control);
                self.opens_unwanted(key);
            }
            _ if chorded => {
                self.armed = false;
                let types = key.is_letter() || matches!(key, Key::Space | Key::Comma);
                if types && !control {
                    self.expect(Did::Chord, cursor);
                }
                self.opens_unwanted(key);
            }
            Key::Letter | Key::Second if at_terminal && self.is_prefix(char, control) => {
                self.armed = true;
            }
            // In a composition it is the input source's.
            Key::Prefix if !at_terminal || waits || app_marked => {}
            // UIKit may have it all the same (E4, E11).
            Key::Prefix if self.uikit.unsure || self.uikit.dropped || comma => {
                self.armed = false;
                self.maybe_armed = cursor;
            }
            Key::Prefix => self.armed = !self.armed,
            // The accent is used up with the key, and the key translation puts
            // it on the next letter all the same (F67, F70).
            Key::AltDead => {
                self.uikit.dead = self.uikit.timing == Timing::Pad;
                self.expect_key("alt-u", cursor, control);
            }
            Key::Command => self.expect_key("e", cursor, true),
            // With a latch it is a key, also where Option types signs.
            Key::Option if at_terminal && (self.app.option_is_alt || control) => {
                self.expect_key("alt-b", cursor, control);
            }
            Key::Option => {
                let symbol = SYMBOL.chars().next().unwrap_or_default();
                self.ghost.typed(What::Char(symbol), takes_accent(cursor));
            }
            Key::Space | Key::Comma => {
                let used = !left.is_empty();
                if used && self.app.tongue == Tongue::Pinyin {
                    // UIKit loses a Space behind letters on their way (F86).
                    accepts = key == Key::Comma || !self.uikit.has_letters();
                }
                // Behind a dead key a space is the accent alone (F69).
                let nothing = key == Key::Space && (used || accents && !self.latched);
                if !nothing {
                    self.ghost
                        .typed_with(What::Char(char), takes_accent(cursor), control);
                    let pinyin = self.app.tongue == Tongue::Pinyin;
                    if pinyin && key == Key::Space && self.uikit.has_letters() {
                        // A comma or a Delete behind them ends the word, and
                        // UIKit may lose the Space all the same (E11).
                        self.ghost.loosen_last();
                    }
                }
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
                let shown = cursor.is_some();
                let held = self.ghost.held.is_some();
                let korean = self.uikit.source == Source::Syllables && !digits && !held;
                if korean && free && shown {
                    self.ghost.joins();
                }
                if source && free && shown {
                    self.ghost.composes();
                }
            }
            // With a latched modifier it is a key like any other. It belongs
            // to the place it is pressed in, whatever comes next and where.
            Key::Accent if self.latched || self.uikit.timing == Timing::Pad => {
                if control {
                    self.expect_key("accent", cursor, control);
                } else {
                    self.ghost.typed(What::Char(char), takes_accent(cursor));
                    self.ghost.accent_waits();
                    if self.uikit.queue.contains(&Job::Again) {
                        // A held Delete repeats just now, and can take it (E4).
                        self.ghost.loosen_keys("backspace");
                        self.ghost.loosen_deletes(cursor);
                        self.ghost.loosen_last();
                    }
                }
                self.uikit.dead = self.uikit.timing == Timing::Pad;
                if !self.latched && !self.uikit.responder && !self.input.strict() {
                    self.ghost.loosen(ACCENT);
                }
            }
            Key::Accent if !self.uikit.responder => {
                // What it does is not known (E5), nor whether that is said.
                self.ghost.typed(What::Char(char), takes_accent(cursor));
                self.ghost.accent_waits();
                self.ghost.loosen(ACCENT);
            }
            // UIKit has it on a Mac, and types it with its letter.
            Key::Accent => {
                self.uikit.accent_spot = takes_accent(cursor);
                self.uikit.accent_astray = false;
            }
            // Whether it finds the composition nobody can say (E4, E11).
            Key::Return | Key::Escape | Key::Arrow | Key::Tab | Key::Function | Key::Control
                if self.uikit.unsure
                    || self.uikit.dropped
                    || (comma && !matches!(key, Key::Return | Key::Escape)) =>
            {
                excused = true;
                let name = crate::ghost::name(&stroke.key);
                let control = control || key == Key::Control;
                self.either(|sim| sim.expect_key(name, cursor, control));
                if key == Key::Escape {
                    // It may take back all of it.
                    let word = self.uikit.marked.clone() + &coming;
                    self.ghost.loosen(&word);
                    self.ghost.loosen_deletes(cursor);
                }
            }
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
            Key::Delete if app_marked && self.uikit.source == Source::Plain => {}
            Key::Delete if accents && !self.latched => {
                self.ghost.void(ACCENT);
            }
            // It waits for the letters behind the marked ones (F74), and for
            // the end of a key that can repeat one.
            Key::Return if app_marked => {
                let mut down = self.uikit.down.iter();
                accepts = self.uikit.has_letters() || down.any(|down| down.key.is_letter());
            }
            Key::Escape if zhuyin && composes && !left.is_empty() => {
                accepts = true;
            }
            // The whole word, with the letters that UIKit has not marked yet.
            Key::Escape if !coming.is_empty() || (app_marked && composes) => {
                if !coming.is_empty() && self.may_not_be_here(&coming, cursor) {
                    self.either(|sim| sim.expect_key("escape", cursor, control));
                }
                self.ghost.void(&left);
                self.uikit.taken = true;
                accepts = true;
            }
            Key::Escape | Key::Arrow | Key::Tab | Key::Function if app_marked => {}
            // So they are when the letter before them is only on its way.
            Key::Return if !coming.is_empty() => {
                if self.may_not_be_here(&coming, cursor) {
                    self.either(|sim| sim.expect_key("enter", cursor, control));
                }
                accepts = true;
            }
            Key::Return => self.expect_key("enter", cursor, control),
            Key::Escape => self.expect_key("escape", cursor, control),
            Key::Delete => {
                self.expect_delete(cursor, control);
            }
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
            Key::Paste if self.latched && at_terminal && self.app.command_is_control => {
                let name = crate::ghost::name(&stroke.key);
                self.expect_key(name, cursor, true);
            }
            Key::Paste => self.ghost.paste_key(cursor),
            Key::Open(surface) => {
                // With Control latched it is another key. Where Command is
                // Control, that is one for the program.
                let latched = self.latched && at_terminal;
                if latched && self.app.command_is_control {
                    let name = crate::ghost::name(&stroke.key);
                    self.expect_key(name, cursor, true);
                }
                if let Some(did) = self.shortcut(surface).filter(|_| !latched) {
                    self.expect(did, cursor);
                }
            }
        }
        if !(waits || top || matches!(key, Key::Open(_) | Key::Paste | Key::Accent)) {
            self.ghost.unsaid |= self.input.strict() && cursor.is_none();
        }
        // In a composition the prefix key is the input source's as well.
        let sources = match key {
            Key::Interrupt => true,
            Key::Control => !waits,
            Key::Prefix => app_marked,
            _ => false,
        };
        accepts |= chord && !sources;
        for char in left.chars().filter(|_| accepts) {
            // It ended the composition before it.
            if !self.uikit.ended.contains(char) {
                self.uikit.ended.push(char);
            }
        }
        // The input source's keys do not use the latch up.
        self.latched &= app_marked && !chord;
        // herdr-uikit's routing (key_routing.rs).
        let mut route = Route::UiKit;
        let mut out = Vec::new();
        let printable = key.is_letter()
            || matches!(
                key,
                Key::Accent | Key::Option | Key::AltDead | Key::Space | Key::Comma
            );
        let uikit_first = !chord
            && (unasked
                || (printable && self.uikit.source != Source::Plain && {
                    let (first, asks) = {
                        let alt = matches!(key, Key::Option | Key::AltDead);
                        self.input.ime_press(&self.app, alt)
                    };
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
            // For a surface that is still to open it does not repeat.
            spot: cursor.filter(|_| !chorded && cursor == self.app.cursor()),
            began: cursor.filter(|_| !chorded),
            control,
            accented,
            excused,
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
        if waits {
            route = Route::App;
            self.uikit.queue.push_back(Job::Chord(key));
        } else if !uikit_first {
            let shown = self.shown();
            let (answer, asks) = self.input.key_down(&self.app, &stroke, false);
            self.took_whole(&shown);
            if answer == Answer::Taken {
                route = Route::App;
            }
            out.extend(asks);
        }
        if let Some(down) = self.uikit.down.last_mut() {
            down.route = route;
        }
        if ended && route == Route::App {
            self.ghost.loosen(" ");
        }
        if route == Route::UiKit && self.uikit.responder {
            if key.is_letter() {
                self.typed_accent();
            }
            if accented {
                self.uikit.queue.push_back(Job::Accented(char));
            } else {
                self.type_key(key, char, events, faults);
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

    /// A dead key that was used as a key puts its accent on the next letter all
    /// the same, and nobody wants it (F67, F70).
    fn opens_unwanted(&mut self, key: Key) {
        if matches!(key, Key::Accent | Key::AltDead) && self.uikit.timing == Timing::Pad {
            self.uikit.dead = true;
            self.uikit.spent = true;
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
        self.uikit.by_key |= key.is_letter();
        let job = match key {
            Key::Letter | Key::Second | Key::Quote => Job::Letter(char),
            Key::Accent => Job::Accent(char),
            // A key the app declined comes back as text only to end a
            // composition; it is not offered twice (herdr-uikit editing.rs).
            Key::Return if !self.uikit.accepts_control() => return,
            Key::Return => Job::Return,
            Key::Escape => Job::Escape,
            Key::Space => Job::Space,
            Key::Comma => Job::Comma,
            // Outside a composition the app was asked, and declined it.
            Key::Delete if self.input.marked(&self.app).is_empty() => Job::Declined,
            Key::Delete => Job::Delete,
            _ => return,
        };
        match self.uikit.timing {
            Timing::AtOnce => self.run(job, events, faults),
            // UIKit ends a composition inside the press, and what was typed
            // before comes first.
            Timing::Pad
                if matches!(job, Job::Return | Job::Escape | Job::Accent(_))
                    || (job == Job::Space && self.converts_at_once()) =>
            {
                // An accent is marked only then.
                let accent = matches!(job, Job::Accent(_));
                let is_it = |token: &mut Token| accent && token.what == What::Char(char);
                let token = self.ghost.tokens.pop_if(is_it);
                let shown = self.uikit.marked.clone();
                // Of a repeat that is on its way nothing of the kind is recorded.
                let letters = self.uikit.queue.iter();
                let letters: String = letters
                    .filter_map(|job| match job {
                        Job::Letter(char) => Some(*char),
                        _ => None,
                    })
                    .collect();
                let count = letters.chars().count();
                let late = count > usize::from(self.uikit.again);
                let missed = std::mem::take(&mut self.uikit.short) && count == 1;
                self.drain(events, faults);
                self.ghost.tokens.extend(token);
                if job == Job::Escape && late && self.app.tongue != Tongue::Zhuyin {
                    // It does nothing to the composition (F82, F83).
                    return;
                }
                if job == Job::Space && late && self.app.tongue == Tongue::Pinyin {
                    // It chooses nothing, and the letters stay marked (F86).
                    self.uikit.dropped = true;
                    return;
                }
                if job == Job::Return && late && !shown.is_empty() {
                    if self.app.tongue == Tongue::Pinyin {
                        // It accepts nothing, and the composition goes on (F75).
                        return;
                    }
                    // It accepts what it showed before the letters came, and
                    // they are lost (F74). The one that the core cannot know
                    // of is excused (L20).
                    if missed {
                        self.ghost.loosen(&letters);
                        // A Delete behind it was for that letter.
                        self.ghost.loosen_deletes(self.app.cursor());
                    }
                    self.uikit.marked = shown;
                }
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
        // Only the place the key went down in gets its repeats, and not while
        // a job holds it.
        let expected = down.spot.is_some() && !self.ghost.is_held(cursor);
        match down.route {
            Route::App => {
                // A repeat may not pass text that is still being composed.
                let expected = expected && self.input.marked(&self.app).is_empty();
                if expected && down.key.is_letter() {
                    self.ghost
                        .typed_with(What::Char(down.char), cursor, down.control);
                    if down.excused {
                        self.ghost.loosen_last();
                    }
                } else if expected && self.key_repeats(down, cursor) {
                    let control = down.control || stroke.mods.has(Mods::CONTROL);
                    let name = crate::ghost::name(&stroke.key);
                    if down.excused {
                        self.either(|sim| sim.expect_key(name, cursor, control));
                    } else {
                        self.expect_key(name, cursor, control);
                    }
                }
                let shown = self.shown();
                let (_, out) = self.input.key_down(&self.app, &stroke, true);
                self.took_whole(&shown);
                self.take(out, events, faults);
            }
            Route::UiKit if self.uikit.responder => {
                if down.key.is_letter() {
                    // Its place is back: it may go on there, and may not (E4).
                    let back = !expected && down.began.is_some() && down.began == cursor;
                    let spot = cursor.filter(|_| expected || back);
                    self.ghost.typed(What::Char(down.char), spot);
                    if back {
                        self.ghost.loosen_last();
                    }
                    self.uikit.again = expected;
                    if !expected && self.uikit.mixed {
                        self.ghost.excuse(down.char, cursor);
                    }
                }
                if down.key == Key::Delete {
                    let back = down.began.is_some() && down.began == cursor;
                    let before = self.ghost.undone();
                    if expected {
                        self.expect_delete(cursor, down.control);
                    } else if back {
                        self.either(|sim| sim.expect_delete(cursor, down.control));
                    }
                    self.uikit.undid = self.ghost.undone() > before;
                    self.uikit.queue.push_back(Job::Again);
                } else {
                    self.uikit.repeated = down.key.is_letter();
                    self.type_key(down.key, down.char, events, faults);
                }
            }
            Route::UiKit => {}
        }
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
        // UIKit types a letter in the place it was typed in, whatever is shown
        // by now.
        let typed_in = match job {
            Job::Letter(char) => self.ghost.spot_of(char).or(cursor),
            _ => cursor,
        };
        let digits = matches!(typed_in, Some(Spot::Field(surface, _)) if surface.digits());
        let composing = !self.uikit.marked.is_empty();
        let repeated = matches!(job, Job::Letter(_)) && std::mem::take(&mut self.uikit.repeated);
        self.uikit.short |= repeated && self.uikit.has_letters();
        if job == Job::Tapped {
            let control = std::mem::take(&mut self.latched);
            let at_terminal = matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
            if self.may_be_armed(cursor) {
                self.either(|sim| sim.expect_delete(cursor, control));
            } else if !(at_terminal && std::mem::take(&mut self.armed)) {
                // Behind the prefix key it is the second key of a chord.
                self.expect_delete(cursor, control);
            }
        }
        let shown = self.shown();
        let out = match job {
            Job::Marker => {
                self.block(events, faults);
                Vec::new()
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
                if chorded {
                    // The second key of a chord does not repeat.
                    let mut down = self.uikit.down.iter_mut();
                    if let Some(down) = down.find(|down| down.key == key) {
                        down.spot = None;
                    }
                }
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
                if repeated {
                    // With its key up, or for another place, nothing tells it
                    // from a touch (L20).
                    let mut down = self.uikit.down.iter();
                    self.uikit.by_key = down.any(|down| down.char == char && down.spot.is_some());
                }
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
                let word = self.uikit.marked.clone();
                self.accept(events, faults);
                if job == Job::Return {
                    self.uikit.marked = word;
                    self.uikit.ends_word(true);
                }
                Vec::new()
            }
            Job::Return | Job::TappedReturn => {
                // It ends a Korean word (F27).
                self.uikit.forget_word();
                // A lone control character is a key (herdr-uikit editing.rs).
                // Of a composing source it is expected since the press.
                if job == Job::TappedReturn || self.uikit.source != Source::Composing {
                    let control = std::mem::take(&mut self.latched);
                    if self.may_be_armed(cursor) {
                        self.either(|sim| sim.expect_key("enter", cursor, control));
                    } else {
                        self.expect_key("enter", cursor, control);
                    }
                }
                self.tap(Key::Return)
            }
            Job::Space => {
                self.space(events, faults);
                Vec::new()
            }
            Job::Comma => {
                if composing {
                    self.accept(events, faults);
                }
                self.input.insert(&self.app, false, &COMMA.to_string())
            }
            Job::Escape if composing && self.app.tongue == Tongue::Zhuyin => {
                // It commits by an insertion (F20).
                let text = converted(&std::mem::take(&mut self.uikit.marked));
                let out = self.input.commit(&self.app, &text);
                self.take(out, events, faults);
                self.input.mark(&self.app, "")
            }
            Job::Escape if composing => {
                self.uikit.marked.clear();
                // Only what is shown as a composition can be taken back.
                let text = self.input.marked(&self.app);
                if !self.uikit.taken {
                    self.ghost.void(&text);
                }
                if self.input.marked(&self.app).is_empty() {
                    Vec::new()
                } else {
                    self.input.insert(&self.app, true, "")
                }
            }
            Job::Escape => Vec::new(),
            Job::Delete | Job::Again | Job::Tapped | Job::Declined if composing => {
                let gone: String = self.uikit.marked.pop().into_iter().collect();
                if self.input.marked(&self.app).contains(&gone) {
                    self.ghost.taken_back(&gone);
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
                    // Pinyin and Zhuyin leave the letters as they are.
                    self.uikit.whole = self.app.tongue == Tongue::Japanese;
                    self.input.mark(&self.app, &self.says())
                }
            }
            Job::Delete | Job::Again | Job::Tapped | Job::Declined
                if !self.uikit.open.is_empty() =>
            {
                self.shorten_syllable(job, events, faults);
                Vec::new()
            }
            Job::Delete | Job::Again | Job::Tapped | Job::Declined => self.delete_before_caret(job),
        };
        self.took_whole(&shown);
        self.take(out, events, faults);
    }

    /// A space ends a composition of Japanese and Pinyin inside its press. In
    /// Zhuyin it is a key like any other (F5).
    fn converts_at_once(&self) -> bool {
        self.uikit.source == Source::Composing
            && self.app.tongue != Tongue::Zhuyin
            && self.uikit.accepts_control()
    }

    fn space(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.marked.is_empty() {
            // It ends a Korean word (F27).
            self.uikit.forget_word();
            let out = self.input.insert(&self.app, false, " ");
            self.take(out, events, faults);
        } else if self.app.tongue == Tongue::Pinyin {
            self.accept(events, faults);
        } else {
            // One that changes nothing says so three times (F87).
            let before = self.says();
            self.uikit.whole = true;
            let times = if self.says() == before { 3 } else { 1 };
            for _ in 0..times {
                let out = self.input.mark(&self.app, &self.says());
                self.take(out, events, faults);
            }
        }
    }

    fn tap(&mut self, key: Key) -> Vec<Out> {
        let stroke = stroke(key, ' ');
        let (_, mut out) = self.input.key_down(&self.app, &stroke, false);
        out.extend(self.input.key_up(&self.app, &stroke.key));
        out
    }

    /// The composition is accepted: marked once more as it is to be, and then
    /// unmarked (docs/uikit-facts.md F18, F19).
    pub(crate) fn accept(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = std::mem::take(&mut self.uikit.marked);
        let out = self.input.mark(&self.app, &converted(&text));
        self.take(out, events, faults);
        self.unmark(events, faults);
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
