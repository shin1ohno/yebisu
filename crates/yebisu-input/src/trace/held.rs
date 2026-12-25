//! A key or a text, told by what the core holds as the call comes.
//!
//! The core never looks at a character but to compare it with something it
//! holds. So a new text needs no other description than which part of it is
//! there already (`describe`), and a core that holds other letters in the
//! same places decides the same about a text made up from that description
//! (`spell`).
use std::ops::Range;

use super::word::{Class, Count, End, Held, Key, Piece, Said, Script, Span, Types, Which};
use crate::{
    core::Core,
    document::Document,
    key::{Mods, Stroke},
    native::is_shorter,
    syllable::{ends_in_syllable, jamo},
    world::Place,
};

/// A made-up character the player is asked for. It has to differ from all
/// others still in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Text(Script),
    Key(Class),
}

/// The composition UIKit spoke of last. The core forgets a composition once
/// UIKit was told that it is over; should UIKit go on with it all the same,
/// only this can tell. It stays in the memory of the app and gives nothing
/// away but how much of another text it begins with.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Old(String);

impl Old {
    /// UIKit said `text`. `composed`: marked, or in place of marked text.
    pub fn hears(&mut self, text: &str, composed: bool) {
        if composed && !text.is_empty() {
            self.0 = text.into();
        }
    }
    /// How many characters `text` has of it at its beginning, and their
    /// bytes. A single one is chance, unless it is all there was.
    fn begins(&self, text: &str) -> (usize, usize) {
        let (count, bytes) = common(&self.0, text);
        if count > 1 || (bytes == self.0.len() && bytes == text.len()) {
            (count, bytes)
        } else {
            (0, 0)
        }
    }
    pub(crate) fn describe(&self) -> Said {
        new_text(&self.0)
    }
}

/// What a text can begin with. The first of two that fit equally is taken.
const FIRST: &[Held] = &[
    Held::Dead,
    Held::Marked,
    Held::Prefix,
    Held::Front,
    Held::Settled,
    Held::Leaving,
    Held::Rest,
    Held::Behind,
    Held::LeavingBehind,
    Held::Given,
];
/// What can follow an old composition that UIKit puts in front.
const SECOND: &[Held] = &[
    Held::Marked,
    Held::Settled,
    Held::Leaving,
    Held::Rest,
    Held::Behind,
    Held::LeavingBehind,
];

/// The text the core holds as `held`. `range` is what the callback replaces.
fn holds<'c, T: Clone + PartialEq>(
    core: &'c Core<T>,
    held: Held,
    range: Option<&Range<usize>>,
) -> &'c str {
    let settled = core.settled.as_ref();
    let leaving = core.leaving.as_ref();
    match held {
        Held::Marked => core.document().map(Document::marked_text),
        Held::Prefix => Some(core.prefix.as_str()),
        Held::Settled => settled.map(|settled| settled.text.as_str()),
        Held::Front => settled.map(|settled| settled.prefix.as_str()),
        Held::Behind => settled.map(|settled| settled.rest.as_str()),
        Held::Leaving => leaving.map(|leaving| leaving.text.as_str()),
        Held::LeavingBehind => leaving.map(|leaving| leaving.rest.as_str()),
        Held::Rest => Some(core.rest.as_str()),
        Held::Dead => core.accent.as_ref().map(|accent| accent.text.as_str()),
        Held::Shorter => core.document().map(Document::marked_text),
        Held::Took => Some(core.took.as_str()),
        Held::Accent => core.awaited.iter().find_map(|one| one.accent.as_deref()),
        Held::Muted => core.muted.as_ref().map(|muted| muted.text.as_str()),
        Held::Given => given_from(core, range),
        Held::Old => None,
    }
    .unwrap_or_default()
}

/// What the program has of a Korean word from where the new text begins.
fn given_from<'c, T: Clone + PartialEq>(
    core: &'c Core<T>,
    range: Option<&Range<usize>>,
) -> Option<&'c str> {
    if !matches!(core.place, Place::Terminal(_)) {
        return None;
    }
    let word = &core.terminal;
    let start = range
        .filter(|range| range.end <= word.len())
        .map_or(word.selected().start, |range| range.start);
    let at = word.byte(start);
    let same = core.given.get(..at)? == word.text().get(..at)?;
    same.then(|| &core.given[at..])
}

/// The characters both begin with, and their bytes.
fn common(one: &str, other: &str) -> (usize, usize) {
    one.chars()
        .zip(other.chars())
        .take_while(|(one, other)| one == other)
        .fold((0, 0), |(count, bytes), (char, _)| {
            (count + 1, bytes + char.len_utf8())
        })
}

fn script_of(char: char) -> Script {
    match char {
        '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9d}' => Script::Kana,
        '\u{3005}'..='\u{3007}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' => Script::Han,
        '\u{ff10}'..='\u{ff19}' | '0'..='9' => Script::Digit,
        char if char.len_utf16() == 2 => Script::Pair,
        char if char.is_ascii_alphabetic() => Script::Latin,
        '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' if char.is_alphabetic() => Script::Latin,
        _ => Script::Other,
    }
}

/// One script for all of `text`, so that nothing shows where a word ends.
fn script(text: &str) -> Script {
    if text.chars().any(char::is_control) {
        return Script::Control;
    }
    if ends_in_syllable(text) {
        return Script::Hangul;
    }
    let digits = text
        .chars()
        .filter(|char| script_of(*char) == Script::Digit);
    match digits.count() {
        0 => text.chars().next_back().map_or(Script::Other, script_of),
        digits if digits == text.chars().count() => Script::Digit,
        _ => Script::Mixed,
    }
}

fn end(text: &str) -> (&str, End) {
    if let Some(text) = text.strip_suffix('\r') {
        (text, End::Return)
    } else if let Some(text) = text.strip_suffix('\n') {
        (text, End::Newline)
    } else {
        (text, End::Plain)
    }
}

/// A text that nothing the core holds is compared with.
pub(crate) fn new_text(text: &str) -> Said {
    let (text, end) = end(text);
    let mut said = Said {
        end,
        ..Said::default()
    };
    said.pieces[0] = new(text);
    said
}

fn new(text: &str) -> Option<Piece> {
    let count = text.chars().count().min(Said::LONGEST);
    (count > 0).then(|| Piece::New(script(text), Count::new(count)))
}

/// The structure of a text UIKit brings.
pub fn describe<T: Clone + PartialEq>(
    core: &Core<T>,
    old: &Old,
    range: Option<&Range<usize>>,
    text: &str,
) -> Said {
    let (body, end) = end(text);
    let mut said = Said {
        end,
        ..Said::default()
    };
    // The accent of a press comes at the end, or it is all there is.
    let accent = holds(core, Held::Accent, range);
    let (mut rest, accent) = match body.strip_suffix(accent) {
        Some(front) if !accent.is_empty() => (front, Some(accent.chars().count())),
        _ => (body, None),
    };
    let mut from = FIRST;
    let mut at = 0;
    // One place is left for what is new and one for what is last.
    while !rest.is_empty() && at < Said::PIECES - 2 {
        let mut best = (0, 0, Held::Marked);
        for held in from {
            let (count, bytes) = common(holds(core, *held, range), rest);
            if count > best.0 {
                best = (count, bytes, *held);
            }
        }
        let (count, bytes, held) = best;
        if count == 0 {
            break;
        }
        said.pieces[at] = Some(Piece::Same(held, Count::new(count)));
        at += 1;
        rest = &rest[bytes..];
        let whole = bytes == holds(core, held, range).len();
        let goes_on = matches!(
            held,
            Held::Dead | Held::Prefix | Held::Front | Held::Settled
        );
        if !(whole && goes_on) {
            break;
        }
        from = SECOND;
    }
    if at == 0 && accent.is_none() {
        let keys = jamo(rest);
        if !keys.is_empty() && core.took.starts_with(&keys) && core.took != keys {
            let keys = Count::new(keys.chars().count());
            said.pieces[0] = Some(Piece::Same(Held::Took, keys));
            return said;
        }
        let (count, bytes) = old.begins(rest);
        if count > 0 {
            said.pieces[0] = Some(Piece::Same(Held::Old, Count::new(count)));
            at = 1;
            rest = &rest[bytes..];
        }
    }
    let muted = core.muted.as_ref().filter(|muted| muted.emptied);
    let last = if let Some(accent) = accent {
        Some(Piece::Same(Held::Accent, Count::new(accent)))
    } else if let Some(front) = muted.and_then(|one| rest.strip_suffix(one.text.as_str())) {
        rest = front;
        Some(Piece::Same(Held::Muted, Count::new(1)))
    } else {
        None
    };
    for piece in [new(rest), last].into_iter().flatten() {
        said.pieces[at] = Some(piece);
        at += 1;
    }
    mind_the_gaps(core, body, &mut said);
    said
}

/// The core does not count the gaps between syllables as it looks whether a
/// composition got shorter. Where they decide it, the structure says so.
fn mind_the_gaps<T: Clone + PartialEq>(core: &Core<T>, text: &str, said: &mut Said) {
    let marked = holds(core, Held::Marked, None);
    if marked.is_empty() || text.is_empty() {
        return;
    }
    let shorter = is_shorter(text, marked);
    let seems = match said.pieces {
        [Some(Piece::Same(Held::Marked, count)), None, ..] => count.get() < marked.chars().count(),
        _ => false,
    };
    if shorter && !seems {
        let count = Count::new(text.chars().count());
        said.pieces = [Some(Piece::Same(Held::Shorter, count)), None, None, None];
    } else if seems && !shorter {
        let same = Count::new(text.chars().count() - 1);
        let gap = Some(Piece::New(Script::Other, Count::new(1)));
        said.pieces = if same.get() == 0 {
            [gap, None, None, None]
        } else {
            let same = Some(Piece::Same(Held::Marked, same));
            [same, gap, None, None]
        };
    }
}

/// Makes up a text of the structure `said` for what `core` holds.
pub fn spell<T: Clone + PartialEq>(
    core: &Core<T>,
    old: &Old,
    range: Option<&Range<usize>>,
    said: &Said,
    fresh: &mut impl FnMut(Wanted) -> char,
) -> String {
    let mut text = String::new();
    for piece in said.pieces.iter().flatten() {
        match piece {
            Piece::Same(Held::Old, count) => text.extend(old.0.chars().take(count.get())),
            Piece::Same(held @ (Held::Shorter | Held::Took), count) => {
                // Not all of it, whatever it is here.
                let whole = holds(core, *held, range);
                let most = whole.chars().count().saturating_sub(1);
                let part: String = whole.chars().take(count.get().min(most)).collect();
                text += &if *held == Held::Took {
                    syllables(&part)
                } else {
                    part
                };
            }
            Piece::Same(held, count) => {
                text.extend(holds(core, *held, range).chars().take(count.get()));
            }
            Piece::New(Script::Mixed, count) => {
                let others = count.get().saturating_sub(1);
                text.extend((0..others).map(|_| fresh(Wanted::Text(Script::Other))));
                text.push(fresh(Wanted::Text(Script::Digit)));
            }
            Piece::New(script, count) => {
                text.extend((0..count.get()).map(|_| fresh(Wanted::Text(*script))));
            }
        }
    }
    match said.end {
        End::Plain => {}
        End::Newline => text.push('\n'),
        End::Return => text.push('\r'),
    }
    text
}

/// The syllables whose keys are `keys`, as few as they fit in.
fn syllables(keys: &str) -> String {
    let mut text = String::new();
    let mut left = keys;
    while let Some(first) = left.chars().next() {
        let made = ('\u{ac00}'..='\u{d7a3}')
            .step_by(588)
            .filter(|lead| jamo(lead.encode_utf8(&mut [0; 4])).starts_with(first))
            .flat_map(|lead| {
                (0..588).filter_map(move |more| char::from_u32(u32::from(lead) + more))
            })
            .map(|one| (jamo(one.encode_utf8(&mut [0; 4])), one))
            .filter(|(keys, _)| left.starts_with(keys.as_str()))
            .max_by_key(|(keys, _)| keys.len());
        let (used, char) = made.map_or((first.len_utf8(), first), |(keys, one)| (keys.len(), one));
        text.push(char);
        left = &left[used..];
    }
    text
}

pub(crate) fn describe_range<T: Clone + PartialEq>(
    core: &Core<T>,
    range: Option<&Range<usize>>,
) -> Span {
    let Some(range) = range else {
        return Span::None;
    };
    let len = range.end.saturating_sub(range.start);
    let document = core.document();
    if document.is_some_and(|document| document.marked().as_ref() == Some(range)) {
        return Span::Marked;
    }
    if document.is_some_and(|document| document.selected() == (range.end..range.end)) {
        return Span::Back(Count::new(len));
    }
    Span::At(Count::new(range.start), Count::new(len))
}

/// The range `span` means in what `core` shows.
pub fn spell_range<T: Clone + PartialEq>(core: &Core<T>, span: Span) -> Option<Range<usize>> {
    match span {
        Span::None => None,
        Span::Marked => core.document().and_then(Document::marked),
        Span::Back(count) => {
            let caret = core
                .document()
                .map_or(0, |document| document.selected().start);
            Some(caret.saturating_sub(count.get())..caret)
        }
        Span::At(start, len) => Some(start.get()..start.get() + len.get()),
    }
}

fn class(stroke: &Stroke) -> Class {
    if stroke.interrupts() {
        return Class::Stop;
    }
    let command = stroke.mods.has(Mods::COMMAND);
    match stroke.key.as_str() {
        "enter" => return Class::Return,
        "escape" => return Class::Escape,
        "backspace" => return Class::Delete,
        "delete" => return Class::Forward,
        "tab" => return Class::Tab,
        "space" => return Class::Space,
        "left" => return Class::Left,
        "right" => return Class::Right,
        "up" => return Class::Up,
        "down" => return Class::Down,
        "home" => return Class::Home,
        "end" => return Class::End,
        "a" if command => return Class::All,
        "c" if command => return Class::Copy,
        "x" if command => return Class::Cut,
        "v" if command => return Class::Paste,
        _ => {}
    }
    let mut key = stroke.key.chars();
    let single = key.next().filter(|_| key.next().is_none());
    // Behind an accent stands what the key is for.
    let typed = stroke.text.as_deref().and_then(|text| text.chars().last());
    let alone = stroke
        .text
        .as_deref()
        .is_none_or(|text| text.chars().nth(1).is_none());
    match typed.filter(|char| !char.is_control()).or(single) {
        Some(_) if alone && stroke.may_be_dead() => match typed {
            Some(_) => Class::Accent,
            None if stroke.key.chars().any(char::is_alphanumeric) => Class::DeadLetter,
            None => Class::Dead,
        },
        Some(char) if char.is_numeric() => Class::Digit,
        Some(char) if char.is_alphabetic() => Class::Letter,
        Some(char) if char.is_whitespace() => Class::Space,
        Some(_) => Class::Sign,
        None if stroke
            .key
            .strip_prefix('f')
            .is_some_and(|number| number.chars().all(|char| char.is_ascii_digit())) =>
        {
            Class::Function
        }
        None => Class::Other,
    }
}

pub(crate) fn describe_key<T: Clone + PartialEq>(
    core: &Core<T>,
    stroke: &Stroke,
    repeat: bool,
) -> Key {
    let late = core
        .late
        .iter()
        .position(|late| late.stroke.key == stroke.key && !late.lifted)
        .filter(|_| repeat);
    let class = class(stroke);
    let accent = holds(core, Held::Dead, None);
    let types = match stroke.text.as_deref() {
        None => Types::Nothing,
        Some(text) if !accent.is_empty() && text == accent => Types::Accent,
        Some(text) if !accent.is_empty() && text.starts_with(accent) => Types::Behind,
        Some(text)
            if class.types()
                && class != Class::Space
                && text.to_lowercase() != stroke.key.to_lowercase() =>
        {
            Types::Other(Count::new(text.chars().count()))
        }
        Some(_) => Types::Itself,
    };
    Key {
        class,
        mods: stroke.mods,
        types,
        which: late.map_or_else(
            || held_key(core, &stroke.key),
            |at| Which::Late(Count::new(at)),
        ),
    }
}

fn held_key<T>(core: &Core<T>, key: &str) -> Which {
    let at = core.held.iter().position(|held| held.key == key);
    at.map_or(Which::New, |at| Which::Held(Count::new(at)))
}

pub(crate) fn describe_release<T>(core: &Core<T>, key: &str) -> Which {
    let late = core
        .late
        .iter()
        .rposition(|late| late.stroke.key == key && !late.lifted);
    late.map_or_else(|| held_key(core, key), |at| Which::Late(Count::new(at)))
}

/// The name of the key `which` in `core`.
pub fn spell_release<T>(core: &Core<T>, which: Which) -> Option<&str> {
    match which {
        Which::New => None,
        Which::Held(at) => core.held.get(at.get()).map(|held| held.key.as_str()),
        Which::Late(at) => core.late.get(at.get()).map(|late| late.stroke.key.as_str()),
    }
}

/// Makes up a press of the kind `key`. What a repeat types is not looked at.
pub fn spell_key<T: Clone + PartialEq>(
    core: &Core<T>,
    key: &Key,
    repeat: bool,
    fresh: &mut impl FnMut(Wanted) -> char,
) -> Stroke {
    let known = spell_release(core, key.which).map(str::to_owned);
    let new = known.is_none();
    let name = match key.class {
        Class::Letter
        | Class::Digit
        | Class::Sign
        | Class::Accent
        | Class::Dead
        | Class::DeadLetter => known.unwrap_or_else(|| fresh(Wanted::Key(key.class)).into()),
        class => name(class).into(),
    };
    let text = match (key.types, key.class) {
        (Types::Nothing, _) => None,
        (Types::Accent, _) => Some(holds(core, Held::Dead, None).to_owned()),
        (Types::Behind, _) => {
            let mut text = holds(core, Held::Dead, None).to_owned();
            text.push(fresh(Wanted::Key(key.class)));
            Some(text)
        }
        (Types::Other(count), class) => {
            let accents = (1..count.get()).map(|_| fresh(Wanted::Key(Class::Accent)));
            let mut text: String = accents.collect();
            text.push(fresh(Wanted::Key(class)));
            Some(text)
        }
        // The name is a word.
        (_, Class::Space) => Some(fresh(Wanted::Key(key.class)).into()),
        (Types::Itself, class) if class.types() && (new || repeat) => Some(name.clone()),
        (_, class) if class.types() => Some(fresh(Wanted::Key(class)).into()),
        (_, Class::Return) => Some("\r".into()),
        (_, Class::Tab) => Some("\t".into()),
        _ => Some("\u{1b}".into()),
    };
    Stroke {
        key: name,
        mods: key.mods,
        text,
    }
}

/// The key names of the classes that have only one.
fn name(class: Class) -> &'static str {
    match class {
        Class::Return => "enter",
        Class::Escape => "escape",
        Class::Delete => "backspace",
        Class::Forward => "delete",
        Class::Tab => "tab",
        Class::Space => "space",
        Class::Left => "left",
        Class::Right => "right",
        Class::Up => "up",
        Class::Down => "down",
        Class::Home => "home",
        Class::End => "end",
        Class::Function => "f1",
        Class::Stop | Class::Copy => "c",
        Class::All => "a",
        Class::Cut => "x",
        Class::Paste => "v",
        Class::Letter
        | Class::Digit
        | Class::Sign
        | Class::Accent
        | Class::Dead
        | Class::DeadLetter
        | Class::Other => "other",
    }
}
