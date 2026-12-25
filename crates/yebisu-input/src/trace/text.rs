//! The text of a trace: a version word, the counts, the state it begins
//! with, `begin`, and one short word for each entry. Words are apart by any
//! white space. docs/input-core.md has the list.
//!
//! What is read here was pasted by somebody: everything unknown is refused,
//! and nothing is read beyond a limit.
use std::{fmt, str::FromStr};

use super::{
    counts::{Counted, Counts},
    word::{
        Class, Count, Cursor, ENTRIES, End, Entry, Gap, Held, Id, Key, Outcome, Piece, Routed,
        Routes, Said, Script, Span, Spot, Types, Went, Which, Word,
    },
};
use crate::{
    effect::Why,
    error::{Error, Result},
    key::Mods,
    world::{Arrival, Options, Quiet},
};

pub const VERSION: u32 = 1;
const NAME: &str = "yebisu-input-trace/";
const BEGIN: &str = "begin";
/// The longest text that is read, in bytes.
pub const LONGEST: usize = 64 * 1024;
/// The words a state can take.
const START: usize = 512;
/// Where a line of the text is broken.
const LINE: usize = 72;

/// A trace as it is copied from a device and read in the lab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub counts: Counts,
    /// The calls that bring a new core to the state the entries begin with.
    pub start: Vec<Word>,
    pub entries: Vec<Entry>,
}

const CLASSES: [(Class, &str); Class::ALL.len()] = [
    (Class::Letter, "letter"),
    (Class::Digit, "digit"),
    (Class::Sign, "sign"),
    (Class::Space, "space"),
    (Class::Accent, "accent"),
    (Class::Dead, "dead"),
    (Class::DeadLetter, "dead-letter"),
    (Class::Return, "return"),
    (Class::Escape, "escape"),
    (Class::Delete, "delete"),
    (Class::Forward, "forward"),
    (Class::Tab, "tab"),
    (Class::Left, "left"),
    (Class::Right, "right"),
    (Class::Up, "up"),
    (Class::Down, "down"),
    (Class::Home, "home"),
    (Class::End, "end"),
    (Class::Function, "function"),
    (Class::Stop, "stop"),
    (Class::All, "all"),
    (Class::Copy, "copy"),
    (Class::Cut, "cut"),
    (Class::Paste, "paste"),
    (Class::Other, "other"),
];
const SCRIPTS: [(Script, &str); Script::ALL.len()] = [
    (Script::Latin, "latin"),
    (Script::Digit, "digit"),
    (Script::Kana, "kana"),
    (Script::Han, "han"),
    (Script::Hangul, "hangul"),
    (Script::Pair, "pair"),
    (Script::Control, "control"),
    (Script::Mixed, "mixed"),
    (Script::Other, "other"),
];
const HELD: [(Held, &str); Held::ALL.len()] = [
    (Held::Marked, "m"),
    (Held::Prefix, "p"),
    (Held::Settled, "s"),
    (Held::Front, "f"),
    (Held::Behind, "b"),
    (Held::Leaving, "l"),
    (Held::LeavingBehind, "k"),
    (Held::Rest, "r"),
    (Held::Dead, "d"),
    (Held::Accent, "a"),
    (Held::Muted, "q"),
    (Held::Given, "g"),
    (Held::Shorter, "c"),
    (Held::Took, "t"),
    (Held::Old, "o"),
];
const MODS: [(Mods, char); 5] = [
    (Mods::CONTROL, 'c'),
    (Mods::SHIFT, 's'),
    (Mods::ALT, 'a'),
    (Mods::COMMAND, 'm'),
    (Mods::FUNCTION, 'f'),
];
const GAPS: [(Gap, char); 4] = [
    (Gap::Under20, '1'),
    (Gap::Under100, '2'),
    (Gap::Under500, '3'),
    (Gap::Longer, '4'),
];
const ROUTED: [(Routed, char); 4] = [
    (Routed::Type, 't'),
    (Routed::Run, 'r'),
    (Routed::RunAgain, 'R'),
    (Routed::Swallow, 's'),
];
const QUIET: [(Quiet, &str); 3] = [
    (Quiet::Ran, "ran"),
    (Quiet::Told, "told"),
    (Quiet::Delivered, "delivered"),
];
/// Before a reason, in its diagnostics code.
const REFUSED: &str = "input_refused_";

fn name<K: Copy + PartialEq, N: Copy>(table: &[(K, N)], key: K) -> Option<N> {
    let found = table.iter().find(|(known, _)| *known == key);
    found.map(|(_, name)| *name)
}
fn named<K: Copy, N: PartialEq>(table: &[(K, N)], name: &N) -> Option<K> {
    let found = table.iter().find(|(_, known)| known == name);
    found.map(|(key, _)| *key)
}

// Writing.

struct Shown<K>(K);

impl fmt::Display for Shown<Mods> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let set = MODS.iter().filter(|(mods, _)| self.0.has(*mods));
        set.into_iter()
            .try_for_each(|(_, name)| write!(f, "{name}"))
    }
}

impl fmt::Display for Shown<Which> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            Which::New => Ok(()),
            Which::Held(at) => write!(f, ":h{}", at.get()),
            Which::Late(at) => write!(f, ":w{}", at.get()),
        }
    }
}

/// What a key of `class` types if a trace does not say.
fn plainly(class: Class) -> Types {
    if class.types() {
        Types::Itself
    } else {
        Types::Nothing
    }
}

impl fmt::Display for Shown<Key> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let key = self.0;
        f.write_str(name(&CLASSES, key.class).unwrap_or_default())?;
        match key.types {
            Types::Other(count) if count.get() == 1 => f.write_str("^")?,
            Types::Other(count) => write!(f, "^{}", count.get())?,
            Types::Accent => f.write_str("^^")?,
            Types::Behind => f.write_str("^+")?,
            types if types == plainly(key.class) => {}
            _ => f.write_str("~")?,
        }
        if !key.mods.is_empty() {
            write!(f, "/{}", Shown(key.mods))?;
        }
        write!(f, "{}", Shown(key.which))
    }
}

impl fmt::Display for Shown<Span> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            Span::None => f.write_str("-"),
            Span::Marked => f.write_str("marked"),
            Span::Back(count) => write!(f, "back{}", count.get()),
            Span::At(start, len) => write!(f, "{}+{}", start.get(), len.get()),
        }
    }
}

impl fmt::Display for Shown<Said> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let said = self.0;
        if said.is_empty() {
            return f.write_str("0");
        }
        let mut plus = "";
        for piece in said.pieces.iter().flatten() {
            f.write_str(plus)?;
            plus = "+";
            match piece {
                Piece::Same(held, count) => {
                    let held = name(&HELD, *held).unwrap_or_default();
                    write!(f, "{held}{}", count.get())?;
                }
                Piece::New(script, count) => {
                    let script = name(&SCRIPTS, *script).unwrap_or_default();
                    write!(f, "{}{script}", count.get())?;
                }
            }
        }
        match said.end {
            End::Plain => Ok(()),
            End::Newline => write!(f, "{plus}nl"),
            End::Return => write!(f, "{plus}cr"),
        }
    }
}

fn off(on: bool) -> &'static str {
    if on { "" } else { ":off" }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            Self::Dest(Cursor::Gone) => f.write_str("gone"),
            Self::Dest(Cursor::Expected(Id(asked))) => write!(f, "expected:r{asked}"),
            Self::Dest(Cursor::Pending(Id(term))) => write!(f, "pending:t{term}"),
            Self::Dest(Cursor::Live(Id(term))) => write!(f, "live:t{term}"),
            Self::Layers(count) => write!(f, "surfaces:{}", count.get()),
            Self::Layer(Id(layer), None) => write!(f, "surface:s{layer}"),
            Self::Layer(Id(layer), Some(Id(field))) => write!(f, "surface:s{layer}:f{field}"),
            Self::Field {
                id: Id(field),
                digits,
                enabled,
            } => {
                let digits = if digits { ":digits" } else { "" };
                write!(f, "field:f{field}{digits}{}", off(enabled))
            }
            Self::Answer(Id(asked), Id(term)) => write!(f, "answer:r{asked}:t{term}"),
            Self::Waits(Id(asked), on) => write!(f, "owed:r{asked}{}", off(on)),
            Self::Reach(Id(term), on) => write!(f, "reach:t{term}{}", off(on)),
            Self::Options(options) => {
                f.write_str("options:")?;
                let flags = flags(&options);
                for (_, name) in flags.iter().filter(|(on, _)| *on) {
                    f.write_str(name)?;
                }
                if flags.iter().any(|(on, _)| *on) {
                    Ok(())
                } else {
                    f.write_str("-")
                }
            }
            Self::Sync => f.write_str("shown"),
            Self::Down(key) => write!(f, "key:{}", Shown(key)),
            Self::Again(key) => write!(f, "again:{}", Shown(key)),
            Self::Release(which) => write!(f, "up{}", Shown(which)),
            Self::Tap(key) => write!(f, "tap:{}", Shown(key)),
            Self::ImePress(false) => f.write_str("ime"),
            Self::ImePress(true) => f.write_str("ime:alt"),
            Self::Forwarded(false) => f.write_str("forwarded"),
            Self::Forwarded(true) => f.write_str("forwarded:again"),
            Self::ControlDown => f.write_str("control"),
            Self::Latch(mods) => write!(f, "latch:{}", Shown(mods)),
            Self::ClearLatch => f.write_str("unlatch"),
            Self::Keeps(count) => write!(f, "keeps:{}", count.get()),
            Self::Insert(span, said) => write!(f, "insert:{}:{}", Shown(span), Shown(said)),
            Self::Mark(span, said, selected) => {
                write!(f, "mark:{}:{}", Shown(span), Shown(said))?;
                selected.map_or(Ok(()), |(start, len)| {
                    write!(f, ":{}", Shown(Span::At(start, len)))
                })
            }
            Self::Unmark => f.write_str("unmark"),
            Self::Select(span) => write!(f, "select:{}", Shown(span)),
            Self::See(responder, keys) => {
                let away = if responder { "" } else { ":away" };
                write!(f, "see:{}{away}", keys.get())
            }
            Self::Inactive => f.write_str("inactive"),
            Self::Drains => f.write_str("drains"),
            Self::Quiet(quiet) => {
                write!(f, "quiet:{}", name(&QUIET, quiet).unwrap_or_default())
            }
            Self::Focus(Id(field)) => write!(f, "focus:f{field}"),
            Self::Blur => f.write_str("blur"),
            Self::Paste(Id(paste), ready) => {
                let ready = if ready { ":ready" } else { "" };
                write!(f, "paste:p{paste}{ready}")
            }
            Self::PasteReady(Id(paste)) => write!(f, "pasted:p{paste}"),
            Self::PasteFailed(Id(paste)) => write!(f, "pasted:p{paste}:off"),
            Self::PasteText(Id(field), said) => write!(f, "paste-text:f{field}:{}", Shown(said)),
            Self::Fill(Id(field), said) => write!(f, "fill:f{field}:{}", Shown(said)),
            Self::Before(said) => write!(f, "before:{}", Shown(said)),
            Self::Lost(count) => write!(f, "lost:{}", count.get()),
        }
    }
}

fn flags(options: &Options) -> [(bool, &'static str); 4] {
    [
        (options.option_is_alt, "a"),
        (options.command_is_control, "c"),
        (options.report_all, "r"),
        (options.arrival == Arrival::NextTurn, "n"),
    ]
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(gap) = name(&GAPS, self.gap) {
            write!(f, "{gap}")?;
        }
        write!(f, "{}", self.word)?;
        let routes = &self.routes;
        if *routes != Routes::default() {
            f.write_str(if routes.armed { "|*" } else { "|" })?;
            for (routed, armed) in routes.answers.iter().flatten() {
                let routed = name(&ROUTED, *routed).unwrap_or_default();
                write!(f, "{routed}{}", if *armed { "*" } else { "" })?;
            }
        }
        if let Some(answer) = self.answer {
            f.write_str(if answer { "=y" } else { "=n" })?;
        }
        if let Some(went) = self.outcome.went {
            match went.to {
                Spot::Term(Id(term)) => write!(f, ">t{term}")?,
                Spot::Field(Id(field)) => write!(f, ">f{field}")?,
            }
            if went.letters.get() > 0 {
                write!(f, ".{}", went.letters.get())?;
            }
            if went.keys.get() > 0 {
                write!(f, "#{}", went.keys.get())?;
            }
            f.write_str(if went.more { "+" } else { "" })?;
        }
        if let Some(why) = self.outcome.refused {
            let code = why.code();
            write!(f, "!{}", code.strip_prefix(REFUSED).unwrap_or(code))?;
        }
        f.write_str(if self.outcome.asks { "?" } else { "" })
    }
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "{NAME}{VERSION}")?;
        for (counted, count) in self.counts.iter().filter(|(_, count)| *count > 0) {
            writeln!(f, "{}={count}", counted.code())?;
        }
        for word in &self.start {
            write!(f, "{word} ")?;
        }
        write!(f, "{BEGIN}")?;
        let mut line = LINE;
        for entry in &self.entries {
            let word = entry.to_string();
            // A pause begins a line.
            if entry.gap == Gap::Longer || line + word.len() >= LINE {
                f.write_str("\n")?;
                line = 0;
            } else {
                f.write_str(" ")?;
                line += 1;
            }
            f.write_str(&word)?;
            line += word.len();
        }
        writeln!(f)
    }
}

// Reading. Each reader gives `None` for anything it does not know.

fn number(text: &str) -> Option<u16> {
    let digits = !text.is_empty() && text.len() <= 5 && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}
fn count(text: &str) -> Option<Count> {
    let count = usize::from(number(text)?);
    (count <= Count::MOST).then(|| Count::new(count))
}
fn id(text: &str, kind: char) -> Option<Id> {
    number(text.strip_prefix(kind)?).map(Id)
}

/// The parts of a word between its colons, the first one read already.
struct Parts<'t>(std::str::Split<'t, char>);

impl<'t> Parts<'t> {
    fn next(&mut self) -> Option<&'t str> {
        self.0.next()
    }
    fn id(&mut self, kind: char) -> Option<Id> {
        id(self.next()?, kind)
    }
    /// The last part, if there is one: whether it is `word`.
    fn flag(&mut self, word: &str) -> Option<bool> {
        match self.next() {
            None => Some(false),
            Some(part) => (part == word).then_some(true),
        }
    }
}

fn mods(text: &str) -> Option<Mods> {
    text.chars().try_fold(Mods::NONE, |all, char| {
        let one = named(&MODS, &char)?;
        // Each one once.
        (!all.has(one)).then(|| all.with(one))
    })
}

fn which(part: Option<&str>) -> Option<Which> {
    let Some(part) = part else {
        return Some(Which::New);
    };
    if let Some(at) = part.strip_prefix('h') {
        count(at).map(Which::Held)
    } else {
        count(part.strip_prefix('w')?).map(Which::Late)
    }
}

fn key(parts: &mut Parts) -> Option<Key> {
    let part = parts.next()?;
    let (class, held) = match part.split_once('/') {
        Some((class, held)) => (class, mods(held).filter(|mods| !mods.is_empty())?),
        None => (part, Mods::NONE),
    };
    let (bare, mark) = class.split_at(class.find(['~', '^']).unwrap_or(class.len()));
    let class = named(&CLASSES, &bare)?;
    let types = match (mark, plainly(class)) {
        ("", types) => types,
        ("~", Types::Itself) => Types::Nothing,
        ("~", _) => Types::Itself,
        ("^", _) => Types::Other(Count::new(1)),
        ("^^", _) => Types::Accent,
        ("^+", _) => Types::Behind,
        (many, _) => Types::Other(count(many.strip_prefix('^')?).filter(|one| one.get() > 1)?),
    };
    Some(Key {
        class,
        mods: held,
        types,
        which: which(parts.next())?,
    })
}

fn span(part: &str) -> Option<Span> {
    match part {
        "-" => return Some(Span::None),
        "marked" => return Some(Span::Marked),
        _ => {}
    }
    if let Some(back) = part.strip_prefix("back") {
        return count(back).map(Span::Back);
    }
    let (start, len) = part.split_once('+')?;
    Some(Span::At(count(start)?, count(len)?))
}

fn said(part: &str) -> Option<Said> {
    let mut said = Said::default();
    if part == "0" {
        return Some(said);
    }
    let mut at = 0;
    for piece in part.split('+') {
        if said.end != End::Plain {
            return None;
        }
        match piece {
            "nl" => said.end = End::Newline,
            "cr" => said.end = End::Return,
            piece => {
                *said.pieces.get_mut(at)? = Some(self::piece(piece)?);
                at += 1;
            }
        }
    }
    Some(said)
}

fn piece(text: &str) -> Option<Piece> {
    let letters = text.find(|char: char| !char.is_ascii_digit())?;
    let (many, script) = text.split_at(letters);
    let some = |many: &str| count(many).filter(|many| many.get() > 0);
    if many.is_empty() {
        let held = HELD.iter().find_map(|(held, name)| {
            let many = text.strip_prefix(name)?;
            Some((*held, many))
        });
        let (held, many) = held?;
        return Some(Piece::Same(held, some(many)?));
    }
    let many = some(many).filter(|many| many.get() <= Said::LONGEST)?;
    Some(Piece::New(named(&SCRIPTS, &script)?, many))
}

fn options(part: &str) -> Option<Options> {
    let mut options = Options::default();
    if part == "-" {
        return Some(options);
    }
    for char in part.chars() {
        match char {
            'a' => options.option_is_alt = true,
            'c' => options.command_is_control = true,
            'r' => options.report_all = true,
            'n' => options.arrival = Arrival::NextTurn,
            _ => return None,
        }
    }
    (!part.is_empty()).then_some(options)
}

fn word(text: &str) -> Option<Word> {
    let mut parts = Parts(text.split(':'));
    let name = parts.next()?;
    let word = match name {
        "gone" => Word::Dest(Cursor::Gone),
        "expected" => Word::Dest(Cursor::Expected(parts.id('r')?)),
        "pending" => Word::Dest(Cursor::Pending(parts.id('t')?)),
        "live" => Word::Dest(Cursor::Live(parts.id('t')?)),
        "surfaces" => Word::Layers(count(parts.next()?)?),
        "surface" => {
            let layer = parts.id('s')?;
            let start = match parts.next() {
                Some(field) => Some(id(field, 'f')?),
                None => None,
            };
            Word::Layer(layer, start)
        }
        "field" => {
            let id = parts.id('f')?;
            let mut next = parts.next();
            let digits = next == Some("digits");
            if digits {
                next = parts.next();
            }
            let off = next == Some("off");
            if next.is_some() && !off {
                return None;
            }
            Word::Field {
                id,
                digits,
                enabled: !off,
            }
        }
        "answer" => Word::Answer(parts.id('r')?, parts.id('t')?),
        "owed" => Word::Waits(parts.id('r')?, !parts.flag("off")?),
        "reach" => Word::Reach(parts.id('t')?, !parts.flag("off")?),
        "options" => Word::Options(options(parts.next()?)?),
        "shown" => Word::Sync,
        "key" => Word::Down(key(&mut parts)?),
        "again" => Word::Again(key(&mut parts)?),
        "up" => Word::Release(which(parts.next())?),
        "tap" => Word::Tap(key(&mut parts)?),
        "ime" => Word::ImePress(parts.flag("alt")?),
        "forwarded" => Word::Forwarded(parts.flag("again")?),
        "control" => Word::ControlDown,
        "latch" => Word::Latch(mods(parts.next()?)?),
        "unlatch" => Word::ClearLatch,
        "keeps" => Word::Keeps(count(parts.next()?)?),
        "insert" => Word::Insert(span(parts.next()?)?, said(parts.next()?)?),
        "mark" => {
            let (range, text) = (span(parts.next()?)?, said(parts.next()?)?);
            let selected = match parts.next().map(span) {
                None => None,
                Some(Some(Span::At(start, len))) => Some((start, len)),
                Some(_) => return None,
            };
            Word::Mark(range, text, selected)
        }
        "unmark" => Word::Unmark,
        "select" => Word::Select(span(parts.next()?)?),
        "see" => {
            let keys = count(parts.next()?)?;
            Word::See(!parts.flag("away")?, keys)
        }
        "inactive" => Word::Inactive,
        "drains" => Word::Drains,
        "quiet" => Word::Quiet(named(&QUIET, &parts.next()?)?),
        "focus" => Word::Focus(parts.id('f')?),
        "blur" => Word::Blur,
        "paste" => Word::Paste(parts.id('p')?, parts.flag("ready")?),
        "pasted" => {
            let paste = parts.id('p')?;
            if parts.flag("off")? {
                Word::PasteFailed(paste)
            } else {
                Word::PasteReady(paste)
            }
        }
        "paste-text" => Word::PasteText(parts.id('f')?, said(parts.next()?)?),
        "fill" => Word::Fill(parts.id('f')?, said(parts.next()?)?),
        "before" => Word::Before(said(parts.next()?)?),
        "lost" => Word::Lost(count(parts.next()?)?),
        _ => return None,
    };
    // Nothing may follow.
    parts.next().is_none().then_some(word)
}

fn routes(text: &str) -> Option<Routes> {
    let mut routes = Routes::default();
    let text = match text.strip_prefix('*') {
        Some(text) => {
            routes.armed = true;
            text
        }
        None => text,
    };
    let mut at = 0_usize;
    for char in text.chars() {
        if char == '*' {
            let (_, armed) = routes.answers.get_mut(at.checked_sub(1)?)?.as_mut()?;
            if std::mem::replace(armed, true) {
                return None;
            }
        } else {
            *routes.answers.get_mut(at)? = Some((named(&ROUTED, &char)?, false));
            at += 1;
        }
    }
    (routes != Routes::default()).then_some(routes)
}

fn went(text: &str) -> Option<Went> {
    let (text, more) = match text.strip_suffix('+') {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (text, keys) = match text.split_once('#') {
        Some((text, keys)) => (text, count(keys)?),
        None => (text, Count::default()),
    };
    let (to, letters) = match text.split_once('.') {
        Some((to, letters)) => (to, count(letters)?),
        None => (text, Count::default()),
    };
    let term = id(to, 't').map(Spot::Term);
    Some(Went {
        to: term.or_else(|| id(to, 'f').map(Spot::Field))?,
        letters,
        keys,
        more,
    })
}

fn entry(text: &str) -> Option<Entry> {
    let gap = text.chars().next().and_then(|char| named(&GAPS, &char));
    let text = if gap.is_some() { &text[1..] } else { text };
    let (text, asks) = match text.strip_suffix('?') {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (text, refused) = match text.split_once('!') {
        Some((text, why)) => {
            let known = |one: &Why| one.code().strip_prefix(REFUSED) == Some(why);
            (text, Some(Why::ALL.into_iter().find(known)?))
        }
        None => (text, None),
    };
    let (text, went) = match text.split_once('>') {
        Some((text, to)) => (text, Some(went(to)?)),
        None => (text, None),
    };
    let (text, answer) = match text.split_once('=') {
        Some((text, "y")) => (text, Some(true)),
        Some((text, "n")) => (text, Some(false)),
        Some(_) => return None,
        None => (text, None),
    };
    let (text, routes) = match text.split_once('|') {
        Some((text, routes)) => (text, self::routes(routes)?),
        None => (text, Routes::default()),
    };
    Some(Entry {
        gap: gap.unwrap_or_default(),
        word: word(text)?,
        routes,
        answer,
        outcome: Outcome {
            went,
            refused,
            asks,
        },
    })
}

fn counted(text: &str) -> Option<(Counted, u32)> {
    let (code, count) = text.split_once('=')?;
    let known = |one: &Counted| one.code() == code;
    let digits = !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit());
    let count = digits.then(|| count.parse().ok()).flatten()?;
    Some((Counted::ALL.into_iter().find(known)?, count))
}

impl FromStr for Record {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        let too_long = |limit, what| Error::TraceTooLong { limit, what };
        if text.len() > LONGEST {
            return Err(too_long(LONGEST, "bytes"));
        }
        let mut words = (1..).zip(text.split_whitespace());
        let version = words.next().and_then(|(_, word)| word.strip_prefix(NAME));
        if version.and_then(number).map(u32::from) != Some(VERSION) {
            return Err(Error::NotATrace { version: VERSION });
        }
        let mut record = Self::default();
        loop {
            let (at, text) = words.next().ok_or(Error::NoEntries)?;
            if text == BEGIN {
                break;
            }
            if record.start.is_empty()
                && let Some((what, count)) = counted(text)
            {
                record.counts.add(what, count);
                continue;
            }
            if record.start.len() >= START {
                return Err(too_long(START, "words before its entries"));
            }
            let word = word(text).ok_or(Error::UnknownWord { at })?;
            record.start.push(word);
        }
        for (at, text) in words {
            // One more says how many were lost.
            if record.entries.len() > ENTRIES {
                return Err(too_long(ENTRIES + 1, "entries"));
            }
            let entry = entry(text).ok_or(Error::UnknownWord { at })?;
            record.entries.push(entry);
        }
        Ok(record)
    }
}
