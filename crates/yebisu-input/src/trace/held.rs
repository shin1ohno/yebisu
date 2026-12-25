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
    core::{Coming, Core, GAP, Late},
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
    /// UIKit is about to say `text`. `marks`: as marked text. Whether it is
    /// composed, and remembered.
    pub fn hears<T: Clone + PartialEq>(&mut self, core: &Core<T>, text: &str, marks: bool) -> bool {
        let composed = !text.is_empty() && (marks || core.front_composing());
        if composed {
            self.0 = text.into();
        }
        composed
    }
    /// How many letters `text` has of it at its beginning, and their bytes. A single one is chance, unless it is all there was.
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
const FIRST: &[Held] = &[Held::Marked, Held::Rest, Held::Given];

/// The text the core holds as `held`. `range` is what the callback replaces.
fn holds<'c, T: Clone + PartialEq>(
    core: &'c Core<T>,
    held: Held,
    range: Option<&Range<usize>>,
) -> &'c str {
    match held {
        Held::Marked | Held::Bare | Held::Shorter => core.document().map(Document::marked_text),
        Held::Over => Some(core.over.as_str()),
        Held::Rest => Some(core.rest.as_str()),
        Held::Accent => match core.coming.front() {
            Some(Coming::Dead(_, accent)) => Some(accent.as_str()),
            _ => None,
        },
        Held::Given => given_from(core, range),
        Held::Took => Some(core.took.as_str()),
        Held::Old => None,
    }
    .unwrap_or_default()
}

/// The accent of a dead key that waits for the next key.
fn waiting_accent<T>(core: &Core<T>) -> &str {
    core.accent
        .as_ref()
        .map_or("", |accent| accent.text.as_str())
}

/// What the program has of a Korean word from where the new text begins.
fn given_from<'c, T: Clone + PartialEq>(
    core: &'c Core<T>,
    range: Option<&Range<usize>>,
) -> Option<&'c str> {
    if !matches!(core.front, Place::Terminal(_)) {
        return None;
    }
    let word = &core.scratch;
    let start = range
        .filter(|range| range.end <= word.len())
        .map_or(word.selected().start, |range| range.start);
    let at = word.byte(start);
    let same = core.given.get(..at)? == word.text().get(..at)?;
    same.then(|| &core.given[at..])
}

/// The letters both begin with, and the bytes up to there. Gaps are not
/// counted: a replay can have them in other places.
fn common(one: &str, other: &str) -> (usize, usize) {
    one.chars()
        .zip(other.chars())
        .take_while(|(one, other)| one == other)
        .fold((0, 0), |(count, bytes), (char, _)| {
            (count + usize::from(char != GAP), bytes + char.len_utf8())
        })
}

/// The first `count` letters of `text`, with the gaps between them.
fn first(text: &str, count: Count) -> &str {
    let mut behind = text.char_indices().filter(|(_, char)| *char != GAP);
    let end = match behind.nth(count.get()) {
        Some((at, _)) => at,
        None => return text,
    };
    text[..end].trim_end_matches(GAP)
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

/// `text` as letters, gaps and letters. One gap is where it was; all the
/// others are said to be there too.
fn new_with_gaps(text: &str) -> [Option<Piece>; 3] {
    let (front, behind) = text.split_once(GAP).unwrap_or((text, ""));
    let gaps = text.matches(GAP).count().min(Said::LONGEST);
    let gap = (gaps > 0).then(|| Piece::New(Script::Gap, Count::new(gaps)));
    [new(front), gap, new(&behind.replace(GAP, ""))]
}

/// The structure of a text UIKit brings. `marks`: as marked text.
pub fn describe<T: Clone + PartialEq>(
    core: &Core<T>,
    old: &Old,
    range: Option<&Range<usize>>,
    text: &str,
    marks: bool,
) -> Said {
    let (body, end) = end(text);
    let mut said = Said {
        end,
        ..Said::default()
    };
    let mut pieces = Vec::with_capacity(Said::PIECES);
    let mut rest = body;
    // The core takes these two off the front, in this order, whatever else
    // the text may be.
    let mut take = |held, applies: bool| {
        let text = holds(core, held, range);
        if applies
            && !text.is_empty()
            && let Some(behind) = rest.strip_prefix(text)
        {
            pieces.push(Piece::Same(held, Count::new(letters(text))));
            rest = behind;
        }
    };
    let alone = range.is_none();
    take(Held::Over, marks || alone || body == core.over);
    take(Held::Accent, !marks && alone);
    if let Some(piece) = shorter(core, rest) {
        pieces.push(piece);
        rest = "";
    }
    let mut best = (0, 0, Held::Marked);
    for held in FIRST {
        let (count, bytes) = common(holds(core, *held, range), rest);
        if count > best.0 {
            best = (count, bytes, *held);
        }
    }
    let (mut count, mut bytes, held) = best;
    if marks && held == Held::Marked && bytes == rest.len() && !rest.ends_with(GAP) {
        let marked = holds(core, held, range);
        if letters(&marked[bytes..]) > 0 && !is_shorter(rest, marked) {
            // Only an apostrophe went, which is no letter to the core. Its
            // last letter is called new, so that it is no Delete here either.
            let last = rest.chars().next_back().map_or(0, char::len_utf8);
            (count, bytes) = (count - 1, bytes - last);
        }
    }
    if count > 0 {
        pieces.push(Piece::Same(held, Count::new(count)));
        rest = &rest[bytes..];
    }
    if pieces.is_empty() {
        let keys = jamo(rest);
        if !keys.is_empty() && core.took.starts_with(&keys) && core.took != keys {
            pieces.push(Piece::Same(Held::Took, Count::new(keys.chars().count())));
            rest = "";
        }
        let (count, bytes) = old.begins(rest);
        if count > 0 {
            pieces.push(Piece::Same(Held::Old, Count::new(count)));
            rest = &rest[bytes..];
        }
    }
    pieces.extend(new_with_gaps(rest).into_iter().flatten());
    for (piece, free) in pieces.into_iter().zip(&mut said.pieces) {
        *free = Some(piece);
    }
    said
}

fn letters(text: &str) -> usize {
    text.chars().filter(|char| *char != GAP).count()
}

/// The core does not count the gaps between syllables as it looks whether a
/// composition got shorter, nor as it ends one. Where a text is what is
/// marked but for them, only this says so.
fn shorter<T: Clone + PartialEq>(core: &Core<T>, text: &str) -> Option<Piece> {
    let marked = holds(core, Held::Marked, None);
    if marked.is_empty() || text.is_empty() || text == marked {
        return None;
    }
    let count = Count::new(letters(text));
    if marked.contains(GAP) && text == marked.replace(GAP, "") {
        return Some(Piece::Same(Held::Bare, count));
    }
    let seems = marked
        .strip_prefix(text)
        .is_some_and(|gone| letters(gone) > 0);
    (is_shorter(text, marked) && !seems).then_some(Piece::Same(Held::Shorter, count))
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
            Piece::Same(Held::Old, count) => text += first(&old.0, *count),
            Piece::Same(Held::Bare, _) => {
                text += &holds(core, Held::Bare, range).replace(GAP, "");
            }
            Piece::Same(held @ (Held::Shorter | Held::Took), count) => {
                // Not all of it, whatever it is here.
                let whole = holds(core, *held, range).replace(GAP, "");
                let most = whole.chars().count().saturating_sub(1);
                let part: String = whole.chars().take(count.get().min(most)).collect();
                text += &if *held == Held::Took {
                    syllables(&part)
                } else {
                    part
                };
            }
            Piece::Same(held, count) => text += first(holds(core, *held, range), *count),
            Piece::New(Script::Gap, count) => {
                text.extend(std::iter::repeat_n(GAP, count.get()));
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
            None if stroke.accent().is_empty() => Class::Silent,
            None if stroke.accent() == stroke.key => Class::Dead,
            None => Class::DeadLetter,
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
        .position(|late| waits_down(late, &stroke.key))
        .filter(|_| repeat);
    let class = class(stroke);
    let accent = waiting_accent(core);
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

/// Whether `key` waits in `late` and is still down.
fn waits_down(late: &Late, key: &str) -> bool {
    matches!(late, Late::Key { stroke, lifted: false, .. } if stroke.key == key)
}

fn held_key<T>(core: &Core<T>, key: &str) -> Which {
    let at = core.held.iter().position(|held| held.key == key);
    at.map_or(Which::New, |at| Which::Held(Count::new(at)))
}

pub(crate) fn describe_release<T>(core: &Core<T>, key: &str) -> Which {
    let late = core.late.iter().rposition(|late| waits_down(late, key));
    late.map_or_else(|| held_key(core, key), |at| Which::Late(Count::new(at)))
}

/// The name of the key `which` in `core`.
pub fn spell_release<T>(core: &Core<T>, which: Which) -> Option<&str> {
    match which {
        Which::New => None,
        Which::Held(at) => core.held.get(at.get()).map(|held| held.key.as_str()),
        Which::Late(at) => match core.late.get(at.get())? {
            Late::Key { stroke, .. } => Some(stroke.key.as_str()),
            _ => None,
        },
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
        | Class::DeadLetter
        | Class::Silent => known.unwrap_or_else(|| fresh(Wanted::Key(key.class)).into()),
        class => name(class).into(),
    };
    let text = match (key.types, key.class) {
        (Types::Nothing, _) => None,
        (Types::Accent, _) => Some(waiting_accent(core).to_owned()),
        (Types::Behind, _) => {
            let mut text = waiting_accent(core).to_owned();
            text.push(fresh(Wanted::Key(key.class)));
            Some(text)
        }
        (Types::Other(count), class) => {
            let accents = (1..count.get()).map(|_| fresh(Wanted::Key(Class::Accent)));
            let mut text: String = accents.collect();
            text.push(fresh(Wanted::Key(class)));
            Some(text)
        }
        // The core takes a space behind an accent for one, whatever it types.
        (_, Class::Space) if core.accent.is_some() => Some(" ".into()),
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
        | Class::Silent
        | Class::Other => "other",
    }
}
