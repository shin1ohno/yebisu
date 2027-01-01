//! What a key that goes down has to do, for the record. UIKit's half of it is
//! in typing.rs.
use yebisu_input::{Mods, Stroke};

use crate::{
    app::{App, Open, Spot, Surface},
    ghost::{Due, State, Token, What, Word},
    letters::{but_last, letters},
    machine::{Did, Machine},
    sim::{ACCENT, SYMBOL, Sim, takes_accent},
    step::{Key, Source, Tongue},
    uikit::{Down, Job},
};

impl<M: Machine> Sim<M> {
    /// The app once every shortcut and every key of a surface that waits has
    /// done what it is to do. What is pressed behind them is for that.
    fn app_to_be(&self) -> Option<App> {
        let mut due = self.ghost.due.iter().filter(|due| !due.excused).peekable();
        due.peek()?;
        let mut app = self.app.clone();
        for due in due {
            match due.did {
                Did::Open(surface) => app.open.push(Open {
                    surface,
                    cursor: surface.starts_with_cursor().then_some(0),
                }),
                Did::Submit(surface, _) if !surface.return_closes() => {}
                Did::Submit(..) | Did::Cancel(..) | Did::Close => {
                    app.open.pop();
                }
                Did::Focus(_, field) => {
                    if let Some(top) = app.open.last_mut() {
                        top.cursor = Some(field);
                    }
                }
                Did::Chord => {}
            }
        }
        Some(app)
    }

    /// Where a key that is pressed now belongs.
    pub(crate) fn place_to_be(&self) -> Option<Spot> {
        match self.app_to_be() {
            Some(app) => app.cursor(),
            None => self.app.cursor(),
        }
    }

    /// Control-C: the person takes the composition at the cursor back, and a
    /// letter still held was part of it.
    pub(crate) fn interrupt(&mut self) {
        let cursor = self.app.cursor();
        let here = |char| {
            let mut tokens = self.ghost.tokens.iter();
            tokens.any(|token| token.what == What::Char(char) && token.spot == cursor)
        };
        // What a Return before it accepts is not taken back.
        let mut text = self.input.marked(&self.app);
        text.retain(|char| !self.uikit.ended.contains(char) && here(char));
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
            (None, "escape") if self.has_top() => self.expect(Did::Close, cursor),
            _ => {}
        }
    }

    /// A Control key; `waits`: what it means is decided when its turn comes.
    pub(crate) fn expect_chord(&mut self, key: &'static str, cursor: Option<Spot>, waits: bool) {
        if !waits {
            self.expect_key(key, cursor, true);
        } else if matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.ghost.typed_with(What::Key(key), cursor, true);
        }
    }

    /// All of `letters` are repeats of a key whose place was left: whether they
    /// compose anything here is not judged.
    pub(crate) fn may_not_be_here(&self, letters: &str, cursor: Option<Spot>) -> bool {
        letters.chars().all(|char| {
            let here = |token: &&Token| token.what == What::Char(char) && token.spot == cursor;
            let mut tokens = self.ghost.tokens.iter().filter(here);
            tokens.all(|token| token.state == State::Loose)
        })
    }

    /// What `expect` records may happen, and may not.
    pub(crate) fn either(&mut self, expect: impl FnOnce(&mut Self)) {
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
    pub(crate) fn excuse_chord(
        &mut self,
        key: Key,
        char: char,
        cursor: Option<Spot>,
        stroke: &Stroke,
        control: bool,
    ) {
        let signs = self.app.option_is_alt || control;
        let typed = match key {
            Key::Option if !signs => SYMBOL.chars().next(),
            Key::Accent if !control => Some(char),
            Key::Space | Key::Comma | Key::Quote => Some(char),
            key => key.is_letter().then_some(char),
        };
        if let Some(char) = typed {
            // Nor is it known whether it stands in a Korean word.
            self.ghost.word = Word::Unknown;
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

    /// Whether the prefix key can wait here for the key that is typed now: its
    /// place was left before its turn came, and is back (E7).
    pub(crate) fn may_be_armed(&mut self, cursor: Option<Spot>) -> bool {
        let back = cursor.is_some() && self.maybe_armed == cursor;
        if back {
            self.maybe_armed = None;
        }
        back
    }

    /// Whether the app takes this letter for its prefix key.
    pub(crate) fn is_prefix(&self, char: char, control: bool) -> bool {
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
        self.ghost.unsaid |= self.input.strict() && cursor.is_none() && !self.has_top();
    }

    /// A surface is open, or will be when the shortcuts that wait have run.
    pub(crate) fn has_top(&self) -> bool {
        let to_be = self.app_to_be();
        to_be.as_ref().unwrap_or(&self.app).top().is_some()
    }

    pub(crate) fn expect(&mut self, did: Did, cursor: Option<Spot>) {
        if self.input.strict() {
            self.ghost.due.push(Due {
                did,
                spot: cursor,
                excused: false,
            });
        }
    }

    /// What a shortcut for `surface` does with what is open now.
    pub(crate) fn shortcut(&self, surface: Surface) -> Option<Did> {
        let to_be = self.app_to_be();
        let app = to_be.as_ref().unwrap_or(&self.app);
        match app.top().map(|top| top.surface) {
            None => Some(Did::Open(surface)),
            // The palette's own shortcut closes it.
            Some(Surface::Palette) if surface == Surface::Palette => Some(Did::Close),
            Some(top) if surface == Surface::Settings && top != surface => Some(Did::Open(surface)),
            Some(_) => None,
        }
    }

    /// The app may use Escape, or a closing Return, for itself.
    pub(crate) fn closed_by_key(&mut self, _: &'static str, _: Option<Spot>) {}

    /// Keys a program is told of again while they are held. The app's own
    /// and the input source's are not among them.
    pub(crate) fn key_repeats(&self, down: Down, cursor: Option<Spot>) -> bool {
        match down.key {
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
            // With a latch they are none of the app's.
            Key::Open(_) | Key::Paste => down.control && self.app.command_is_control,
            _ => false,
        }
    }

    /// The dead key has ended, with a change of the input source or with its
    /// keyboard, and the app still shows its accent at `cursor` (F70).
    pub(crate) fn accent_ended(&self, cursor: Option<Spot>) -> bool {
        let accent = |token: &Token| {
            let may = matches!(token.state, State::Open | State::Loose);
            may && token.what == What::Char('^') && token.spot == takes_accent(cursor)
        };
        self.input.accent_waits() && self.ghost.tokens.iter().any(accent)
    }

    /// A Delete goes down, or is tapped, or repeats: it takes the last
    /// character that is still on its way to the terminal, or the accent that
    /// waits at the cursor. With none it is a key for the program. In a field
    /// it deletes what stands there when its turn comes.
    pub(crate) fn expect_delete(&mut self, cursor: Option<Spot>, control: bool) {
        if control {
            // With Control it is a key like any other.
            self.expect_key("backspace", cursor, control);
            return;
        }
        if self.input.accent_waits() && self.ghost.accent_at(takes_accent(cursor)) {
            self.ghost.void(ACCENT);
            return;
        }
        if matches!(cursor, Some(Spot::Field(..))) {
            match self.ghost.last_char(cursor) {
                // Whether that letter is here is not judged, nor what this
                // takes: it can be one before it.
                Some((char, State::Loose)) => {
                    self.ghost.loosen(&char.to_string());
                    self.either(|sim| sim.expect_key("backspace", cursor, control));
                }
                _ => self.expect_key("backspace", cursor, control),
            }
            return;
        }
        let last = self.ghost.last_typed(cursor);
        let Some((char, state)) = last.filter(|(char, _)| !self.uikit.ended.contains(*char)) else {
            self.expect_key("backspace", cursor, control);
            return;
        };
        if state == State::Loose {
            self.either(|sim| sim.expect_key("backspace", cursor, control));
        }
        self.ghost.undo(&self.in_one(char), cursor);
    }

    /// The letters of the character that `char` is in. The input source takes
    /// the syllable it works on apart, and one it is done with goes whole.
    fn in_one(&self, char: char) -> String {
        // One that waits is a whole for every other input source as well.
        if self.uikit.open.is_empty() {
            let waits = Machine::waiting(&*self.input);
            let mut all = waits.chars().map(|char| letters(&char.to_string()));
            if let Some(whole) = all.find(|text| text.ends_with(char)) {
                return whole;
            }
        }
        char.into()
    }

    /// The composition at the cursor, once the keys on their way have come.
    pub(crate) fn composition_left(&self, cursor: Option<Spot>) -> String {
        let marked = !self.input.marked(&self.app).is_empty();
        let here = |char: &char| {
            let mut tokens = self.ghost.tokens.iter();
            let it = |token: &Token| {
                let there = token.spot == cursor && token.state != State::Void;
                there && token.what == What::Char(*char)
            };
            !self.uikit.ended.contains(*char) && tokens.any(it)
        };
        let shown = self.uikit.marked.chars().filter(|_| marked).filter(here);
        self.coming(cursor, shown.collect())
    }

    /// All text that is shown and can still be deleted, as it is.
    pub(crate) fn shown(&self) -> Vec<String> {
        let mut shown = vec![Machine::waiting(&*self.input)];
        for open in &self.app.open {
            let fields = 0..open.surface.fields();
            shown.extend(fields.map(|field| Machine::field(&*self.input, open.surface, field)));
        }
        shown
    }

    /// One Delete can take a character that stands for two letters. It is
    /// recorded for the last of them.
    pub(crate) fn took_whole(&mut self, before: &[String]) {
        let many = |text: &str, letter| text.chars().filter(|one| *one == letter).count();
        let now = letters(&self.shown().concat());
        let old = letters(&before.concat());
        for char in before.iter().flat_map(|text| text.chars()) {
            let letters = letters(&char.to_string());
            let gone = |letter| many(&now, letter) < many(&old, letter);
            if letters.chars().all(gone) {
                self.ghost.loosen(but_last(&letters));
            }
        }
    }

    /// What becomes of `letters` with the keys typed at the cursor that the
    /// input source has not worked on yet.
    pub(crate) fn coming(&self, cursor: Option<Spot>, mut letters: String) -> String {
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
            tokens.any(|token| {
                token.what == what && token.spot == cursor && token.state != State::Void
            })
        };
        for job in &self.uikit.queue {
            match job {
                Job::Letter(char) if here(char) => letters.push(*char),
                // It takes the last one of them away.
                Job::Delete | Job::Again | Job::Declined => {
                    letters.pop();
                }
                // These accept it.
                Job::Comma => letters.clear(),
                Job::Space if self.app.tongue == Tongue::Pinyin => letters.clear(),
                _ => {}
            }
        }
        letters
    }
}
