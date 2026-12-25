//! What a key that goes down has to do, for the record. UIKit's half of it is
//! in typing.rs.
use yebisu_input::{Mods, Stroke};

use crate::{
    app::{App, Open, Spot, Surface},
    ghost::{Due, State, Token, What},
    letters::letters,
    machine::{Did, Machine},
    sim::{ACCENT, Sim, takes_accent},
    step::{Key, Source},
    uikit::Job,
};

fn one_by_one(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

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

    /// Control-C: the person takes the composition back, and a letter still
    /// held was part of it.
    pub(crate) fn interrupt(&mut self) {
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
        self.ghost.unsaid |= self.input.strict() && cursor.is_none() && self.app.top().is_none();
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
    pub(crate) fn key_repeats(&self, key: Key, cursor: Option<Spot>) -> bool {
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

    /// A Delete goes down, or is tapped, or repeats: it takes the last letter
    /// that is still on its way to the cursor, or the accent that waits there.
    /// With none it takes a character of the field, or is a key for the
    /// program.
    pub(crate) fn expect_delete(&mut self, cursor: Option<Spot>, control: bool) {
        if self.input.accent_waits() && self.ghost.accent_at(takes_accent(cursor)) {
            self.ghost.void(ACCENT);
            return;
        }
        let in_field = matches!(cursor, Some(Spot::Field(..)));
        let left = self.letters_left(cursor);
        let recorded = in_field && self.uikit.source == Source::Syllables;
        let Some(last) = left.last().filter(|_| !recorded) else {
            self.expect_key("backspace", cursor, control);
            return;
        };
        if self.input.marked(&self.app).is_empty() && self.may_not_be_here(&left.concat(), cursor) {
            self.either(|sim| sim.expect_key("backspace", cursor, control));
        }
        self.ghost.loosen(last);
        if !in_field && let Some(char) = last.chars().next_back() {
            self.ghost.undo(char, cursor);
        }
    }

    /// The letters at the cursor that the input source or the core still
    /// works on, once the keys on their way have come. A Delete takes the last
    /// of these: one letter, or all of a syllable that UIKit is done with.
    pub(crate) fn letters_left(&self, cursor: Option<Spot>) -> Vec<String> {
        let shown: Vec<String> = match self.uikit.source {
            Source::Plain => return Vec::new(),
            Source::Composing if self.input.marked(&self.app).is_empty() => Vec::new(),
            Source::Composing => one_by_one(&self.uikit.marked),
            Source::Syllables if self.uikit.open.is_empty() => Machine::waiting(&*self.input)
                .chars()
                .map(|char| letters(&char.to_string()))
                .collect(),
            Source::Syllables => one_by_one(&(self.uikit.word.concat() + &self.uikit.open)),
        };
        let here = |text: &String| {
            let mut tokens = self.ghost.tokens.iter();
            let it =
                |char| tokens.any(|token| token.what == What::Char(char) && token.spot == cursor);
            text.chars().next_back().is_some_and(it)
        };
        self.coming(cursor, shown.into_iter().filter(here).collect())
    }

    /// What becomes of `letters` with the keys typed at the cursor that the
    /// input source has not worked on yet.
    pub(crate) fn coming(&self, cursor: Option<Spot>, mut letters: Vec<String>) -> Vec<String> {
        if cursor.is_none() {
            return Vec::new();
        }
        if self.uikit.source == Source::Plain {
            return Vec::new();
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
                Job::Letter(char) if here(char) => letters.push(char.to_string()),
                // It takes the last one of them away.
                Job::Delete | Job::Again | Job::Declined => {
                    letters.pop();
                }
                _ => {}
            }
        }
        letters
    }
}
