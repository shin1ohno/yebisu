//! Makes the calls of a trace into a fresh core.
use std::collections::VecDeque;

use yebisu_input::{
    Answer, Core, Effect, FieldId, Item, Keymap, Native, Phase, Route, Stroke, Where,
    trace::{
        Old, Record, describe, spell, spell_key, spell_range, spell_release,
        word::{self, Count, Entry, Id, Outcome, Piece, Routed, Routes, Said, Span, Which, Word},
    },
};

use super::{
    alphabet::Alphabet,
    judge::{Call, Judge, Spelled, Wrong},
    stage::{Spot, Stage, Term},
};

type Out = Vec<Effect<Term, ()>>;

/// The app's shortcuts as they answered on the device.
#[derive(Clone, Debug, Default)]
struct Shortcuts {
    armed: bool,
    answers: VecDeque<(Routed, bool)>,
    /// The keys that the app took for itself.
    took: Vec<Stroke>,
    /// The last command runs again while its key is held.
    repeats: bool,
}

impl Shortcuts {
    fn begin(&mut self, routes: &Routes) {
        self.armed = routes.armed;
        self.answers = routes.answers.iter().flatten().copied().collect();
        self.took.clear();
    }
}

impl Keymap for Shortcuts {
    type Command = ();
    fn route(&mut self, _: Where, stroke: &Stroke) -> Route<()> {
        let (routed, armed) = self.answers.pop_front().unwrap_or((Routed::Type, false));
        self.armed = armed;
        self.repeats = routed == Routed::RunAgain;
        if routed != Routed::Type {
            self.took.push(stroke.clone());
        }
        match routed {
            Routed::Type => Route::Type,
            Routed::Run | Routed::RunAgain => Route::Run(()),
            Routed::Swallow => Route::Swallow,
        }
    }
    fn armed(&self) -> bool {
        self.armed
    }
    fn repeats(&self, _: &Stroke) -> bool {
        self.repeats
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

/// What a trace comes to.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// One line for each call: its word, and what arrived where.
    pub lines: Vec<String>,
    /// The first call after which a letter was not where it belongs.
    pub wrong: Option<Wrong>,
    /// The first call that came to something else here than on the device.
    /// Nothing is judged after it.
    pub parted: Option<usize>,
    /// Letters that had arrived nowhere at the end, and are not lost.
    pub waiting: Vec<String>,
    /// The call behind which entries are missing. Nothing is played after it.
    pub gap: Option<usize>,
    /// The first of many calls of `quiet` that each asked for the next one,
    /// with nothing said or pressed between them.
    pub restless: Option<usize>,
}

/// So many in a row are no longer the end of a composition.
const RESTLESS: usize = 12;

/// A core, what the app shows it, and the judge.
#[derive(Default)]
pub struct Player {
    core: Core<Term>,
    old: Old,
    stage: Stage,
    keys: Shortcuts,
    letters: Alphabet,
    judge: Judge,
    /// The composition UIKit spoke of last: it can come again.
    spoken: String,
}

/// Plays `record` into this version of the core.
pub fn play(record: &Record) -> Report {
    play_with(record, |_, _| {})
}

/// The same with a mistake: `mistake` may change what comes out of the core
/// with a call before anybody sees it.
pub fn play_with(record: &Record, mut mistake: impl FnMut(usize, &mut Out)) -> Report {
    let mut player = Player::default();
    let mut report = Report::default();
    for word in &record.start {
        player.call(0, &(*word).into(), &mut |_| {});
    }
    player.judge.begin();
    let mut rounds = (0, 0);
    for (at, entry) in (1..).zip(&record.entries) {
        if matches!(entry.word, Word::Lost(_)) {
            report.gap = Some(at);
            break;
        }
        let done = player.call(at, entry, &mut |out| mistake(at, out));
        report.lines.push(done.line);
        if done.parted && report.parted.is_none() {
            report.parted = Some(at);
        }
        // What follows was said to a core that had done something else.
        if report.wrong.is_none() && report.parted.is_none_or(|parted| parted == at) {
            report.wrong = player.judge.wrong(&player.letters);
        }
        match entry.word {
            Word::Quiet if entry.outcome.asks => {
                let (first, count) = rounds;
                rounds = (if count == 0 { at } else { first }, count + 1);
                if count + 1 == RESTLESS {
                    report.restless.get_or_insert(rounds.0);
                }
            }
            Word::Drains | Word::Tells | Word::See(..) => {}
            _ => rounds = (0, 0),
        }
    }
    report.waiting = player.judge.waiting(&player.letters);
    report
}

struct Done {
    line: String,
    parted: bool,
}

impl Player {
    fn call(&mut self, at: usize, entry: &Entry, mistake: &mut dyn FnMut(&mut Out)) -> Done {
        let word = &entry.word;
        if self.stage.takes(word) {
            return Done {
                line: format!("{at:>4} {entry}"),
                parted: false,
            };
        }
        self.keys.begin(&entry.routes);
        let mut spelled = Spelled {
            unasked: self.core.holds_press(),
            ..Spelled::default()
        };
        let mut told = true;
        let before = self.core.world().layers.clone();
        let (answer, mut out) = self.act(word, &mut spelled, &mut told);
        match word {
            Word::Sync => self.stage.shows(&before),
            Word::Focus(Id(field)) => self.stage.focus(FieldId(*field)),
            Word::Blur => self.stage.blur(),
            _ => {}
        }
        let outcome = Outcome::of(&out, |effect| match effect {
            Effect::Send(Term(term), _) => Some(word::Spot::Term(Id(*term))),
            Effect::Field(field, _) => Some(word::Spot::Field(Id(field.0))),
            _ => None,
        });
        mistake(&mut out);
        self.judge.after(
            &Call {
                at,
                word,
                spelled: &spelled,
                answer,
                armed: entry.routes.armed,
                took: &self.keys.took,
                out: &out,
            },
            &mut self.stage,
            &self.core,
        );
        Done {
            line: format!("{at:>4} {entry}{}", self.arrivals(&spelled, &out)),
            parted: !told || answer != entry.answer || outcome != entry.outcome,
        }
    }

    /// Does what `word` says and returns what the core answered.
    fn act(&mut self, word: &Word, spelled: &mut Spelled, told: &mut bool) -> (Option<bool>, Out) {
        let core = &mut self.core;
        let keys = &mut self.keys;
        let out = match word {
            Word::Sync => {
                let world = self.stage.world.clone();
                spelled.answers = std::mem::take(&mut self.stage.world.answers);
                core.sync(world, keys)
            }
            Word::Down(key) | Word::Again(key) | Word::Tap(key) => {
                let used = in_use(core, &self.judge) + &self.spoken;
                let letters = &mut self.letters;
                let mut fresh = |wanted| letters.make(wanted, &used);
                let again = matches!(word, Word::Again(_));
                let stroke = spell_key(core, key, again, &mut fresh);
                let (answer, out) = match word {
                    Word::Tap(_) => (None, core.tap(&stroke, keys)),
                    _ => {
                        let (answer, out) = core.key_down(&stroke, again, keys);
                        (Some(answer == Answer::Taken), out)
                    }
                };
                spelled.stroke = Some(stroke);
                return (answer, out);
            }
            Word::Release(which) => {
                let known = spell_release(core, *which).map(str::to_owned);
                *told = known.is_some() || *which == Which::New;
                let key = known.unwrap_or_default();
                let out = core.key_up(&key);
                spelled.released = Some(key);
                out
            }
            Word::ImePress(alt) => {
                let (first, out) = core.ime_press(*alt, keys);
                return (Some(first), out);
            }
            Word::Latch(mods) => core.toggle_latch(*mods).1,
            Word::Keeps(count) => {
                core.keep_syllables(count.get());
                Out::new()
            }
            Word::ClearLatch => {
                core.clear_latch();
                Out::new()
            }
            Word::Insert(span, said) | Word::Mark(span, said, _) => {
                let range = spell_range(core, *span);
                let used = in_use(core, &self.judge) + &self.spoken;
                let letters = &mut self.letters;
                let mut fresh = |wanted| {
                    let char = letters.make(wanted, &used);
                    spelled.new.push(char);
                    char
                };
                let old = &mut self.old;
                let text = spell(core, old, range.as_ref(), said, &mut fresh);
                let marks = matches!(word, Word::Mark(..));
                *told = same(&describe(core, old, range.as_ref(), &text, marks), said);
                if old.hears(core, &text, marks) {
                    self.spoken.clone_from(&text);
                }
                if let (Some(range), Some(document)) = (&range, core.document()) {
                    let range = document.clamp(range.clone());
                    spelled.replaced = document.slice(&range).unwrap_or_default().into();
                }
                let out = if let Word::Mark(_, _, selected) = word {
                    let selected =
                        selected.map(|(start, len)| start.get()..start.get() + len.get());
                    core.mark(range, &text, selected, keys)
                } else {
                    core.insert(range, &text, keys)
                };
                spelled.text = Some(text);
                out
            }
            Word::Unmark => core.unmark(keys),
            Word::Select(span) => {
                if let Some(range) = spell_range(core, *span) {
                    core.select(range);
                }
                Out::new()
            }
            Word::See(responder, keys_down) => core.observe(Native {
                responder: *responder,
                keys_down: keys_down.get(),
            }),
            Word::Inactive => core.inactive(),
            Word::Drains => return (Some(core.drains()), Out::new()),
            Word::Quiet => core.quiet(keys),
            Word::Tells => return (Some(core.tells()), Out::new()),
            Word::SelectIn(Id(field), start, len) => {
                let range = start.get()..start.get() + len.get();
                core.select_in(FieldId(*field), range)
            }
            Word::Focus(Id(field)) => core.focus(FieldId(*field), keys),
            Word::Blur => core.blur(keys),
            Word::Paste(Id(paste), ready) => {
                let (taken, out) = core.paste((*paste).into(), *ready);
                return (Some(taken), out);
            }
            Word::PasteReady(Id(paste)) => core.paste_ready((*paste).into()),
            Word::PasteFailed(Id(paste)) => core.paste_failed((*paste).into()),
            Word::PasteText(Id(field), said) | Word::Fill(Id(field), said) => {
                let used = in_use(core, &self.judge) + &self.spoken;
                let letters = &mut self.letters;
                let mut fresh = |wanted| letters.make(wanted, &used);
                let text = spell(core, &self.old, None, said, &mut fresh);
                let field = FieldId(*field);
                let out = if matches!(word, Word::Fill(..)) {
                    core.set_text(field, &text);
                    Out::new()
                } else {
                    core.paste_text(field, &text)
                };
                spelled.text = Some(text);
                out
            }
            Word::Before(said) => {
                let letters = &mut self.letters;
                let mut fresh = |wanted| letters.make(wanted, "");
                let text = spell(core, &Old::default(), None, said, &mut fresh);
                self.old.hears(core, &text, true);
                Out::new()
            }
            // The rest is about the world, or ends the trace.
            _ => Out::new(),
        };
        (None, out)
    }

    /// What was pressed or said, and where something arrived.
    fn arrivals(&self, spelled: &Spelled, out: &Out) -> String {
        let names = |text: &str| {
            let names: Vec<_> = text.chars().map(|char| self.letters.name(char)).collect();
            names.join(" ")
        };
        let mut line = String::new();
        let typed = spelled.stroke.as_ref().and_then(|one| one.text.as_deref());
        if let Some(text) = typed.or(spelled.text.as_deref()) {
            line.push_str(&format!("   [{}]", names(text)));
        }
        for effect in out {
            let (term, what) = match effect {
                Effect::Send(term, Item::Text(text)) => (term, names(text)),
                Effect::Send(term, Item::Paste(_)) => (term, "the paste".into()),
                Effect::Send(term, Item::Key(stroke, phase)) => {
                    let named = stroke.key.chars().count() == 1;
                    let key = if named {
                        names(&stroke.key)
                    } else {
                        stroke.key.clone()
                    };
                    let phase = match phase {
                        Phase::Press => "",
                        Phase::Repeat => " again",
                        Phase::Release => " up",
                    };
                    (term, format!("<{key}{phase}>"))
                }
                Effect::Refused(why) => {
                    line.push_str(&format!("   {}", why.code()));
                    continue;
                }
                _ => continue,
            };
            line.push_str(&format!("   {what} -> {}", Spot::Term(term.0)));
        }
        line
    }
}

/// Everything a new letter must differ from.
fn in_use(core: &Core<Term>, judge: &Judge) -> String {
    let mut used = core.held_text() + &judge.on_their_way();
    for field in core.world().layers.iter().flat_map(|layer| &layer.fields) {
        used.push_str(core.field(field.id).map_or("", |document| document.text()));
    }
    // A key has one name while it is down.
    let names = (0..).map_while(|at| spell_release(core, Which::Held(Count::new(at))));
    used.extend(names);
    used
}

/// Two descriptions of one text can count its pieces differently.
fn same(one: &Said, other: &Said) -> bool {
    let len = |said: &Said| {
        let pieces = said.pieces.iter().flatten();
        pieces
            .map(|piece| match piece {
                Piece::Same(_, count) | Piece::New(_, count) => count.get(),
            })
            .sum::<usize>()
    };
    len(one) == len(other) && one.end == other.end
}

/// A range that names nothing.
pub(super) fn is_whole(span: &Span) -> bool {
    matches!(span, Span::None | Span::Marked)
}
