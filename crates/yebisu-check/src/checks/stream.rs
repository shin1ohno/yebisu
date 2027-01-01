//! The received input as one line of text, and the checks that compare it.
//!
//! Notation: committed text stands for itself; a key is `<ctrl-c>`, a repeat
//! `<up:repeat>`, a release `<ctrl-c:up>`; a paste is `<paste:TEXT>`, an image
//! `<image>`, anything else `<raw:HEX>`. A literal `<` is written `<lt>`, and
//! inside a paste a `>` is `<gt>`. A key that only types a character is that
//! character, because a host that asked for every key gets letters as keys and
//! any other host gets them as text; its own release is not written, but a
//! release without such a press is.
//!
//! An expected line may also hold
//! - `{commit}`: the next text that the input method confirmed, because the
//!   owner may pick another spelling than ours; `{commits}`: all of them;
//! - `{repeats}`: any number of repeats of the key right before it, also none:
//!   a hand that lets go early gets none, and `repeats_until_release` judges a
//!   key that was held and gave none;
//! - `{one}`: any one character, where only the layout knows which;
//! - `{last_commit}`: the text that the input method confirmed last;
//! - `{maybe:LINE}`: LINE or nothing.
use super::{Connection, Fact, LOST_MS, Pattern, Seen, Verdict, facts::before, seen::RACE_MS};
use crate::event::{At, Event, Field, KeyPhase, Received, Stamped, base, chord};
use std::collections::BTreeSet;

/// A host may note its input a moment before the app notes what it did, so
/// input without a cause is judged after this time.
pub(super) const JUST_NOW_MS: u64 = 100;

/// The character a key types by itself, without Control, Option or Command.
/// Shift with a symbol key types what the layout says, which its name does not.
pub(super) fn typed(chord: &str) -> Option<char> {
    let key = base(chord);
    let shift = match chord.strip_suffix(key)? {
        "" => false,
        "shift-" => true,
        _ => return None,
    };
    if key == "space" {
        return Some(' ');
    }
    let mut chars = key.chars();
    let (Some(char), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match (shift, char.is_alphabetic()) {
        (false, _) => Some(char),
        (true, true) => char.to_uppercase().next(),
        (true, false) => None,
    }
}

/// Whether a received key only typed a character.
pub(super) fn types(what: &Received) -> bool {
    matches!(what, Received::Key { chord: name, phase }
        if *phase != KeyPhase::Up && typed(&chord(name)).is_some())
}

fn character(char: char) -> String {
    match char {
        '<' => "<lt>".to_owned(),
        char => char.to_string(),
    }
}

fn key_token(name: &str, phase: KeyPhase) -> String {
    let name = chord(name);
    match phase {
        KeyPhase::Down => format!("<{name}>"),
        KeyPhase::Repeat => format!("<{name}:repeat>"),
        // Its modifiers may be up already.
        KeyPhase::Up => format!("<{}:up>", base(&name)),
    }
}

/// One received input as its characters and tokens; releases are left out
/// unless asked for.
pub(crate) fn units(what: &Received, releases: bool) -> Vec<String> {
    match what {
        Received::Text(text) => text.chars().map(character).collect(),
        Received::Paste(text) => {
            let text = text
                .replace('<', "\u{0}")
                .replace('>', "<gt>")
                .replace('\u{0}', "<lt>");
            vec![format!("<paste:{text}>")]
        }
        Received::Image { .. } => vec!["<image>".to_owned()],
        Received::Raw(hex) => vec![format!("<raw:{hex}>")],
        Received::Key { chord: name, phase } => match (typed(&chord(name)), phase) {
            (_, KeyPhase::Up) if !releases => Vec::new(),
            (_, KeyPhase::Up) | (None, _) => vec![key_token(name, *phase)],
            (Some(char), _) => vec![character(char)],
        },
    }
}

/// Everything the practice hosts received as characters and tokens. The
/// release of a key that typed a character belongs to that character.
fn all_units(events: &[Stamped], releases: bool) -> Vec<String> {
    let mut typing: Vec<String> = Vec::new();
    let mut all = Vec::new();
    for (_, _, what) in received(events) {
        if let Received::Key { chord: name, phase } = what {
            let name = chord(name);
            let key = base(&name);
            let held = typing.iter().position(|held| held == key);
            match (phase, held) {
                (KeyPhase::Up, Some(held)) => {
                    typing.remove(held);
                    continue;
                }
                (KeyPhase::Down, None) if typed(&name).is_some() => typing.push(key.to_owned()),
                _ => {}
            }
        }
        all.extend(units(what, releases));
    }
    all
}

/// What the practice hosts received, as one line.
pub fn line(events: &[Stamped], releases: bool) -> String {
    all_units(events, releases).concat()
}

pub(super) fn received(events: &[Stamped]) -> impl Iterator<Item = (&Stamped, &At, &Received)> {
    events.iter().filter_map(|event| match &event.event {
        Event::Received { at, what, .. } => Some((event, at, what)),
        _ => None,
    })
}

fn received_seqs(events: &[Stamped]) -> Vec<u64> {
    received(events).map(|(event, _, _)| event.seq).collect()
}

/// A step of an expected line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Want {
    /// Exactly this character or token.
    Unit(String),
    /// Any number of these.
    Any(String),
    /// Any one character.
    One,
    /// One of the two: a host that is not told of repeats takes one for a press.
    Either(String, String),
    /// What follows may be left out, this many steps.
    Optional(usize),
    /// A confirmation that did not come yet; nothing can stand here.
    Missing,
}

/// The token at the start of `text`, which begins with `<`, and what follows.
fn token_of(text: &str) -> (&str, &str) {
    let mut depth = 0_usize;
    for (index, char) in text.char_indices() {
        match char {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return text.split_at(index + char.len_utf8());
        }
    }
    (text, "")
}

/// A token of an expected line, spelled as a received one is.
fn spelled(token: &str) -> String {
    let inner = token
        .strip_prefix('<')
        .and_then(|token| token.strip_suffix('>'))
        .unwrap_or(token);
    if matches!(inner, "lt" | "gt" | "image")
        || inner.starts_with("paste:")
        || inner.starts_with("raw:")
    {
        return token.to_owned();
    }
    match inner.rsplit_once(':') {
        Some((name, "repeat")) => key_token(name, KeyPhase::Repeat),
        Some((name, "up")) => key_token(name, KeyPhase::Up),
        _ => key_token(inner, KeyPhase::Down),
    }
}

/// The steps of `expected`, with the confirmed texts filled in as `commits`
/// brings them.
fn steps(expected: &str, commits: &mut std::vec::IntoIter<&str>) -> Vec<Want> {
    let text = |text: &str| -> Vec<Want> {
        text.chars()
            .map(|char| Want::Unit(character(char)))
            .collect()
    };
    let mut wanted = Vec::new();
    let mut rest = expected;
    while let Some(first) = rest.chars().next() {
        if first == '<' {
            let (token, after) = token_of(rest);
            wanted.push(Want::Unit(spelled(token)));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{commit}") {
            match commits.next() {
                Some(commit) => wanted.extend(text(commit)),
                None => wanted.push(Want::Missing),
            }
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{commits}") {
            let all: Vec<&str> = commits.by_ref().collect();
            if all.is_empty() {
                wanted.push(Want::Missing);
            }
            wanted.extend(all.into_iter().flat_map(text));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{last_commit}") {
            match commits.as_slice().last() {
                Some(commit) => wanted.extend(text(commit)),
                None => wanted.push(Want::Missing),
            }
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{one}") {
            wanted.push(Want::One);
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{repeats}")
            && let Some(Want::Unit(key)) = wanted.last()
        {
            // A letter that is repeated is the letter again.
            let repeat = if key.ends_with('>') && key != "<lt>" {
                spelled(&key.replace('>', ":repeat>"))
            } else {
                key.clone()
            };
            wanted.push(Want::Any(repeat));
            rest = after;
        } else if let Some((inside, after)) = rest
            .strip_prefix("{maybe:")
            .and_then(|rest| rest.split_once('}'))
        {
            let inside = steps(inside, &mut Vec::new().into_iter());
            wanted.push(Want::Optional(inside.len()));
            wanted.extend(inside);
            rest = after;
        } else {
            wanted.push(Want::Unit(character(first)));
            rest = &rest[first.len_utf8()..];
        }
    }
    wanted
}

/// An expected line with its tokens spelled as received ones are, for a reason
/// that shows both: a release is written without its modifiers.
fn legible(expected: &str) -> String {
    let mut line = String::new();
    let mut rest = expected;
    while let Some(first) = rest.chars().next() {
        if first == '<' {
            let (token, after) = token_of(rest);
            line.push_str(&spelled(token));
            rest = after;
        } else {
            line.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    line
}

/// Adds the step `at` and those reached from it without input.
fn reach(wanted: &[Want], at: usize, places: &mut BTreeSet<usize>) {
    if !places.insert(at) {
        return;
    }
    match wanted.get(at) {
        Some(Want::Any(_)) => reach(wanted, at + 1, places),
        Some(Want::Optional(steps)) => {
            reach(wanted, at + 1, places);
            reach(wanted, at + 1 + steps, places);
        }
        _ => {}
    }
}

/// The places in `wanted` that `got` may have led to: empty when it is
/// neither the whole line nor the beginning of it.
fn follow(wanted: &[Want], got: &[String]) -> BTreeSet<usize> {
    let mut places = BTreeSet::new();
    reach(wanted, 0, &mut places);
    for unit in got {
        let mut next = BTreeSet::new();
        for place in places {
            match wanted.get(place) {
                Some(Want::Unit(want)) if want == unit => reach(wanted, place + 1, &mut next),
                Some(Want::Any(want)) if want == unit => reach(wanted, place, &mut next),
                Some(Want::One) if is_character(unit) => reach(wanted, place + 1, &mut next),
                Some(Want::Either(one, other)) if one == unit || other == unit => {
                    reach(wanted, place + 1, &mut next);
                }
                _ => {}
            }
        }
        places = next;
    }
    places
}

/// Whether a received unit is a character and not a key or a paste.
fn is_character(unit: &str) -> bool {
    unit == "<lt>" || unit.chars().count() == 1
}

/// How much of what it has to give a press gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gave {
    All,
    /// The beginning of it.
    Some,
    /// Something else, or more.
    Not,
}

/// What `events` brought against `expected`, in which `{repeats}` stands for exactly
/// this many.
pub(super) fn gave(events: &[Stamped], expected: &str, repeats: usize) -> Gave {
    let mut wanted: Vec<Want> = Vec::new();
    for want in steps(expected, &mut Vec::new().into_iter()) {
        match (want, wanted.last()) {
            (Want::Any(repeat), Some(Want::Unit(press))) => {
                let one = Want::Either(press.clone(), repeat);
                wanted.extend(std::iter::repeat_n(one, repeats));
            }
            (want, _) => wanted.push(want),
        }
    }
    let places = follow(&wanted, &all_units(events, true));
    if places.contains(&wanted.len()) {
        Gave::All
    } else if places.is_empty() {
        Gave::Not
    } else {
        Gave::Some
    }
}

pub(super) fn receives(
    seen: &Seen<'_>,
    expected: &str,
    at: Option<&str>,
    releases: bool,
) -> Verdict {
    let mut pane: Option<&At> = None;
    for (event, place, _) in received(seen.events) {
        if at.is_some_and(|at| place.to_string() != at) {
            return Verdict::fail(format!("{place} received input"), [event.seq]);
        }
        if let Some(first) = pane
            && first != place
        {
            return Verdict::fail(
                format!("both {first} and {place} received input"),
                [event.seq],
            );
        }
        pane = Some(place);
    }
    let got = all_units(seen.events, releases);
    if got.is_empty() {
        return Verdict::Pending;
    }
    let commits: Vec<&str> = seen
        .events
        .iter()
        .filter_map(|event| match &event.event {
            // What another field took is not for a host.
            Event::Commit {
                field: Field::Terminal,
                text,
                composing: true,
                accepted: true,
                ..
            } if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let wanted = steps(expected, &mut commits.clone().into_iter());
    let places = follow(&wanted, &got);
    if places.contains(&wanted.len()) {
        return Verdict::Pass;
    }
    let just_now = received(seen.events)
        .last()
        .is_some_and(|(event, _, _)| seen.now < event.ms + JUST_NOW_MS);
    if !places.is_empty() || (wanted.contains(&Want::Missing) && just_now) {
        return Verdict::Pending;
    }
    let mut why = format!(
        "received {:?}, wanted {:?}",
        got.concat(),
        legible(expected)
    );
    if !commits.is_empty() {
        why.push_str(&format!(", confirmed {commits:?}"));
    } else if wanted.contains(&Want::Missing) {
        why.push_str(", and the input method confirmed nothing");
    }
    Verdict::fail(why, received_seqs(seen.events))
}

pub(super) fn receives_nothing(
    seen: &Seen<'_>,
    given: &Pattern,
    until: Option<&Pattern>,
) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let end = until.and_then(|until| seen.hits(until).into_iter().find(|index| *index > from));
    let mut events = &seen.events[from..end.unwrap_or(seen.events.len())];
    // What the end itself caused (the confirmation) may be noted before it.
    let after_end = end.map(|end| seen.events[end].ms.saturating_sub(RACE_MS));
    while let [rest @ .., last] = events
        && after_end.is_some_and(|ms| last.ms >= ms)
    {
        events = rest;
    }
    let leaked = received_seqs(events);
    if !leaked.is_empty() {
        let just_now = received(events)
            .next()
            .is_some_and(|(event, _, _)| seen.now < event.ms + JUST_NOW_MS);
        if until.is_some() && end.is_none() && just_now {
            return Verdict::Pending;
        }
        return Verdict::fail(format!("received {:?}", line(events, true)), leaked);
    }
    if until.is_some() && end.is_none() {
        return Verdict::Pending;
    }
    Verdict::Pass
}

/// Every input came over the connection that was there before, or over a later
/// one, as the host counts them.
pub(super) fn came_over(seen: &Seen<'_>, wanted: Connection) -> Verdict {
    let mut any = false;
    for (event, at, _) in received(seen.events) {
        let old = before(seen, &Fact::Connection(at.host.clone()), 0).and_then(|old| old.as_u64());
        let Event::Received {
            link: Some(link), ..
        } = &event.event
        else {
            return Verdict::Pending;
        };
        let Some(old) = old else {
            return Verdict::Pending;
        };
        let right = match wanted {
            Connection::Same => *link == old,
            Connection::New => *link > old,
        };
        if !right {
            return Verdict::fail(
                format!("it came over connection {link}, the one before was {old}"),
                [event.seq],
            );
        }
        any = true;
    }
    if any { Verdict::Pass } else { Verdict::Pending }
}

/// Every input went to this pane.
pub(super) fn lands_in(seen: &Seen<'_>, wanted: &str) -> Verdict {
    let mut any = false;
    for (event, at, _) in received(seen.events) {
        if at.to_string() != wanted {
            return Verdict::fail(format!("{at} received input"), [event.seq]);
        }
        any = true;
    }
    if any { Verdict::Pass } else { Verdict::Pending }
}

/// Stands for a key that moves the cursor or does something else to a line.
const OTHER_KEY: char = '\u{fffc}';

/// The text the hosts have after Backspace took back what it deletes, one
/// submitted line a line.
fn edited(events: &[Stamped]) -> String {
    let mut text = String::new();
    for (_, _, what) in received(events) {
        match what {
            Received::Text(typed) => text.push_str(typed),
            Received::Key {
                phase: KeyPhase::Up,
                ..
            } => {}
            Received::Key { chord: name, .. } => {
                let name = chord(name);
                match (typed(&name), name.as_str()) {
                    (Some(char), _) => text.push(char),
                    (None, "backspace") if !text.ends_with('\n') => {
                        text.pop();
                    }
                    (None, "enter") => text.push('\n'),
                    _ => text.push(OTHER_KEY),
                }
            }
            _ => text.push(OTHER_KEY),
        }
    }
    text
}

/// This line, its slips corrected with Backspace, was sent with Return once.
/// Another line is a slip of the hand that the hand may repair; a character
/// lost or doubled on the way is for `each_press_once` to find.
pub(super) fn line_once(seen: &Seen<'_>, line: &str) -> Verdict {
    let text = edited(seen.events);
    let sent = text.rsplit_once('\n').map_or(0, |(lines, _)| {
        lines.split('\n').filter(|sent| *sent == line).count()
    });
    match sent {
        0 => Verdict::Pending,
        1 => Verdict::Pass,
        _ => Verdict::fail(
            format!("{line:?} was sent {sent} times"),
            received_seqs(seen.events),
        ),
    }
}

/// The text reached the hosts once, and the hosts received all the typed text
/// as the input method handed it over, however the wire split it: a piece too
/// much is wrong too. Without `text` it is the one text that no key types: an
/// emoji from the picker.
pub(super) fn text_once(seen: &Seen<'_>, text: Option<&str>) -> Verdict {
    let mut arrived = String::new();
    let mut handed = String::new();
    let mut picked = Vec::new();
    let mut last = None;
    for event in seen.events {
        match &event.event {
            Event::Received {
                what: Received::Text(text),
                ..
            } => arrived.push_str(text),
            // Text that yebisu refuses is lost too.
            Event::Commit {
                field: Field::Terminal,
                text,
                ..
            } if !event.event.is_refused_leftover() => {
                handed.push_str(text);
                if !text.is_ascii() {
                    picked.push(text.as_str());
                }
            }
            _ => continue,
        }
        last = Some(event);
    }
    let Some(last) = last else {
        return Verdict::Pending;
    };
    if arrived.len() > handed.len()
        && arrived.starts_with(&handed)
        && seen.now < last.ms + JUST_NOW_MS
    {
        return Verdict::Pending;
    }
    let lost = arrived != handed && seen.now > last.ms + LOST_MS;
    if !handed.starts_with(&arrived) || lost {
        return Verdict::fail(
            format!("{handed:?} was handed over and {arrived:?} arrived"),
            [last.seq],
        );
    }
    // Counted before Backspace: a hand that takes a second one back hides it.
    let times = match text {
        Some(text) => handed.matches(text).count(),
        None => picked.len(),
    };
    if times > 1 {
        return Verdict::fail(
            format!("the text was handed over {times} times"),
            [last.seq],
        );
    }
    let kept = text
        .or(picked.first().copied())
        .filter(|text| !text.is_empty())
        .map(|text| edited(seen.events).matches(text).count());
    if arrived == handed && kept == Some(1) {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}
