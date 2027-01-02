//! The rounds of a cycle (`catalog/cycle.rs`). A round counts when the hand did
//! exactly what the card asked for while the settings were the ones it is about: one
//! press, or one contact from cell to cell. Anything else the hand did, such as a
//! second press, spoils that round, and the card asks for it again. What a press gave
//! is judged in every round, so a fault of yebisu's is never asked away.
use super::{Check, LOST_MS, Lack, Seen, Verdict, facts, keys, printed, selects, stream};
use crate::{
    catalog::cycle::{
        Ask, Copies, Cycle, Gives, KEY_REPORTS, Key, Place, Round, State, Target, holds,
    },
    event::{
        Button, Cell, Event, KeyPhase, Origin, Outcome, Received, Spot, Stamped, TouchPhase, base,
        chord,
    },
};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap};

mod asked;
use asked::{asked_for, slipped};

/// A repeat that left before the release may still arrive this long after it.
const IN_FLIGHT_MS: u64 = 250;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The hand, or what its press gives, is still to come.
    Open,
    Clean,
    /// The hand did something else. It is asked again.
    Spoiled(&'static str),
    Wrong {
        why: String,
        at: Vec<u64>,
    },
}

/// One time that the card asked for a round.
#[derive(Clone, Debug)]
pub(crate) struct Window {
    pub(crate) step: usize,
    /// The positions of its first event and of the one behind its last, once it is
    /// over.
    pub(crate) from: usize,
    pub(crate) to: Option<usize>,
    pub(crate) standing: Standing,
    /// The hand did its motion, whatever came of it.
    pub(crate) reached: bool,
    /// The owner said that nothing came of what the hand did.
    pub(crate) gave_up: bool,
    /// The app may go on to the next round.
    pub(crate) through: bool,
}

/// The windows of a record as it stood once. Every claim of a cycle asks for them, and
/// a long one has hundreds.
#[derive(Debug)]
pub(crate) struct Told {
    of: (usize, usize, u64),
    windows: Vec<Window>,
}

impl Told {
    pub(crate) fn new(seen: &Seen<'_>, cycle: &Cycle) -> Self {
        Self {
            of: seen.stands_at(),
            windows: every(seen, cycle),
        }
    }
}

/// One press of a hardware key with what followed it.
struct Press<'a> {
    down: &'a Stamped,
    chord: String,
    outcome: &'a Outcome,
    up: Option<u64>,
    repeats: usize,
    /// The settings when it went down; `None` once one changed before it went up.
    state: Option<State>,
    /// Another key went down before this one went up.
    crossed: bool,
    /// What the hosts received until the next press.
    received: Vec<&'a Stamped>,
    /// The letters that UIKit handed over meanwhile: it repeats a held letter by
    /// itself, without another press.
    handed: usize,
}

/// The settings that the cycle varies, as the record tells them.
struct Settings<'a> {
    cycle: &'a Cycle,
    now: State,
}

impl<'a> Settings<'a> {
    fn before(seen: &Seen<'_>, cycle: &'a Cycle, rounds: &[Round<'_>]) -> Self {
        let mut names: Vec<&String> = Vec::new();
        for round in rounds {
            if let Round::Press(_, state) = round {
                names.extend(state.keys());
            }
        }
        names.sort_unstable();
        names.dedup();
        let known = names.into_iter().filter_map(|name| {
            let value = facts::value(&fact(name), seen.before)?;
            Some((name.clone(), value))
        });
        Self {
            cycle,
            now: known.collect(),
        }
    }

    /// Takes what `event` tells; whether anything is another value now.
    fn take(&mut self, event: &Event) -> bool {
        let (name, value) = match event {
            Event::Screen { key, value } => match key.strip_prefix("mode.options.") {
                Some(name) => (name, value.clone()),
                None => return false,
            },
            Event::Host { host, did, .. } if *host == self.cycle.host => match did.as_str() {
                "report_keys" => (KEY_REPORTS, json!(true)),
                "report_keys off" => (KEY_REPORTS, json!(false)),
                // It begins anew, and is told anew what the round is about.
                "open" | "restart" => return self.now.remove(KEY_REPORTS).is_some(),
                _ => return false,
            },
            // The practice hosts ended with the process.
            Event::Launch { .. } => return self.now.remove(KEY_REPORTS).is_some(),
            _ => return false,
        };
        let old = self.now.insert(name.to_owned(), value.clone());
        old.as_ref() != Some(&value)
    }
}

/// The screen fact of a setting. Key reports are the host's, and no fact tells them
/// from before the gesture: the app sets them anew.
fn fact(name: &str) -> facts::Fact {
    facts::Fact::Screen(format!("mode.options.{name}"))
}

/// What of `state` is not in force by the record.
pub(crate) fn missing(seen: &Seen<'_>, cycle: &Cycle, state: &State) -> State {
    let rounds = cycle.rounds();
    let mut settings = Settings::before(seen, cycle, &rounds);
    for event in seen.events {
        settings.take(&event.event);
    }
    let there = |(name, value): &(&String, &Value)| settings.now.get(*name) == Some(*value);
    let missing = state.iter().filter(|one| !there(one));
    missing
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// Every time the card asked, in order.
pub(crate) fn windows<'a>(seen: &Seen<'a>, cycle: &Cycle) -> Cow<'a, [Window]> {
    match seen.told() {
        Some(told) if told.of == seen.stands_at() => Cow::Borrowed(&told.windows),
        _ => Cow::Owned(every(seen, cycle)),
    }
}

fn every(seen: &Seen<'_>, cycle: &Cycle) -> Vec<Window> {
    let rounds = cycle.rounds();
    let asked: Vec<(usize, usize)> = seen
        .events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event.event {
            Event::Round {
                step, over: false, ..
            } => Some((index, step)),
            _ => None,
        })
        .collect();
    let presses = presses(seen, cycle, &rounds);
    let windows = asked
        .iter()
        .enumerate()
        .filter_map(|(number, (from, step))| {
            let round = rounds.get(*step)?;
            let next = asked.get(number + 1).map(|(next, _)| *next);
            let over = seen.events.iter().enumerate().skip(*from).find(|(_, e)| {
            matches!(e.event, Event::Round { step: done, over: true, .. } if done == *step)
        });
            let to = over.map(|(over, _)| over).into_iter().chain(next).min();
            let part = seen.part(*from, to);
            let (standing, through, reached) = match round {
                Round::Press(key, state) => {
                    let (standing, through) = pressed(seen, &part, cycle, (key, state), &presses);
                    (standing, through, through)
                }
                Round::Select(target) => selected(&part, seen.now, target),
                Round::Do(ask) => asked_for(&part, seen.now, ask),
            };
            Some(Window {
                step: *step,
                from: *from,
                to,
                standing,
                reached,
                gave_up: part
                    .events
                    .iter()
                    .any(|e| e.event == Event::NothingHappened),
                through,
            })
        });
    windows.collect()
}

/// The presses of the hardware keyboard, each with what came until the next one: a
/// late or doubled input belongs to the press before it, also when the card is at the
/// next round already.
fn presses<'a>(seen: &Seen<'a>, cycle: &Cycle, rounds: &[Round<'_>]) -> Vec<Press<'a>> {
    let mut settings = Settings::before(seen, cycle, rounds);
    let mut all: Vec<Press<'a>> = Vec::new();
    for stamped in keys::causal(seen) {
        if settings.take(&stamped.event)
            && let Some(last) = all.last_mut().filter(|last| last.up.is_none())
        {
            last.state = None;
        }
        match &stamped.event {
            Event::Key {
                phase,
                chord: name,
                origin: Origin::Hardware,
                outcome,
                ..
            } => {
                let name = chord(name);
                match phase {
                    KeyPhase::Down => {
                        let held = all.last().is_some_and(|last| last.up.is_none());
                        if let Some(last) = all.last_mut().filter(|_| held) {
                            last.crossed = true;
                        }
                        all.push(Press {
                            down: stamped,
                            chord: name,
                            outcome,
                            up: None,
                            repeats: 0,
                            state: Some(settings.now.clone()),
                            crossed: held,
                            received: Vec::new(),
                            handed: 0,
                        });
                    }
                    KeyPhase::Repeat => {
                        let same = all.iter_mut().rev().find(|press| press.chord == name);
                        if let Some(press) = same.filter(|press| press.up.is_none()) {
                            press.repeats += 1;
                        }
                    }
                    KeyPhase::Up => {
                        let same = |press: &&mut Press<'_>| {
                            press.up.is_none() && base(&press.chord) == base(&name)
                        };
                        if let Some(press) = all.iter_mut().rev().find(same) {
                            press.up = Some(stamped.ms);
                        }
                    }
                }
            }
            Event::Received { what, .. } => {
                // A release that comes right before the next press is not that one's.
                let released = match what {
                    Received::Key {
                        chord: name,
                        phase: KeyPhase::Up,
                    } => all.iter().rposition(|press| {
                        press.up.is_some() && base(&press.chord) == base(&chord(name))
                    }),
                    _ => None,
                };
                let last = released.or(all.len().checked_sub(1));
                if let Some(press) = last.and_then(|last| all.get_mut(last)) {
                    press.received.push(stamped);
                }
            }
            Event::Commit { accepted: true, .. } => {
                if let Some(last) = all.last_mut() {
                    last.handed += 1;
                }
            }
            _ => {}
        }
    }
    all
}

/// How the round of a key stands, and whether the app may go on.
fn pressed(
    seen: &Seen<'_>,
    part: &Seen<'_>,
    cycle: &Cycle,
    (key, state): (&Key, &State),
    presses: &[Press<'_>],
) -> (Standing, bool) {
    let wanted = chord(&key.press);
    let inside = |press: &&Press<'_>| {
        let first = part.events.first().map_or(u64::MAX, |event| event.seq);
        let last = part.events.last().map_or(0, |event| event.seq);
        (first..=last).contains(&press.down.seq)
    };
    let mine: Vec<&Press<'_>> = presses
        .iter()
        .filter(inside)
        .filter(|press| press.chord == wanted)
        .collect();
    if mine.is_empty() {
        return (Standing::Open, false);
    }
    let Some(gives) = key.in_state(state) else {
        return (Standing::Spoiled("nobody says what it gives"), false);
    };
    let mut standing = Standing::Clean;
    for press in &mine {
        // A slip of the hand does not say what it has to give.
        let about = press.state.as_ref().is_some_and(|now| holds(now, state)) && !press.crossed;
        let one = if about {
            gave(seen.now, press, key, gives)
        } else if press.crossed {
            Standing::Spoiled("another key was down with it")
        } else {
            Standing::Spoiled("the settings changed while it was down")
        };
        match one {
            Standing::Wrong { .. } | Standing::Open => {
                standing = one;
                break;
            }
            Standing::Spoiled(_) if standing == Standing::Clean => standing = one,
            _ => {}
        }
    }
    if standing == Standing::Clean
        && let Some(wrong) = beside(seen, part, (&mine, presses), gives)
    {
        standing = wrong;
    }
    if standing == Standing::Clean && mine.len() > 1 {
        standing = Standing::Spoiled("it was pressed more than once");
    }
    let held = presses
        .iter()
        .filter(inside)
        .any(|press| press.up.is_none());
    let rested = mine.iter().filter_map(|press| press.up).max();
    let rested = rested.is_some_and(|up| seen.now >= up + cycle.rest_ms);
    let through = standing != Standing::Open && rested && !held;
    (standing, through)
}

/// What one press gave a host, against what it has to give.
fn gave(now: u64, press: &Press<'_>, key: &Key, gives: &Gives) -> Standing {
    let Some(up) = press.up else {
        return Standing::Open;
    };
    let ran = match press.outcome {
        Outcome::Command(name) => name.as_str(),
        _ => "none",
    };
    if gives.runs.as_ref().is_some_and(|wanted| wanted != ran) {
        return Standing::Wrong {
            why: format!("{} ran {ran}", press.chord),
            at: vec![press.down.seq],
        };
    }
    // UIKit repeats a letter without another press.
    let repeats = press.repeats.max(press.handed.saturating_sub(1));
    if repeats < key.repeats {
        return Standing::Spoiled("it was not held for long enough");
    }
    let events: Vec<Stamped> = press.received.iter().map(|one| (*one).clone()).collect();
    let late = events.iter().find(|event| {
        let release = matches!(&event.event, Event::Received { what, .. } if !event.event.is_input()
            && matches!(what, Received::Key { .. }));
        key.repeats > 0 && !release && event.ms > up + IN_FLIGHT_MS
    });
    if let Some(late) = late {
        return Standing::Wrong {
            why: format!("{} went on after its release", press.chord),
            at: vec![press.down.seq, late.seq],
        };
    }
    let other = events.iter().find_map(|event| match &event.event {
        Event::Received {
            what: Received::Image { width, height, .. },
            ..
        } if gives
            .image
            .is_some_and(|wanted| wanted != (*width, *height)) =>
        {
            Some((event.seq, *width, *height))
        }
        _ => None,
    });
    if let Some((seq, width, height)) = other {
        return Standing::Wrong {
            why: format!("{} gave an image of {width} x {height}", press.chord),
            at: vec![press.down.seq, seq],
        };
    }
    match stream::gave(&events, &gives.input, repeats) {
        stream::Gave::All => Standing::Clean,
        stream::Gave::Some if now <= up + LOST_MS => Standing::Open,
        _ => Standing::Wrong {
            why: format!(
                "{} gave {:?}, wanted {:?}{}",
                press.chord,
                stream::line(&events, true),
                gives.input,
                match repeats {
                    0 => String::new(),
                    repeats => format!(" with {repeats} repeats"),
                }
            ),
            at: std::iter::once(press.down.seq)
                .chain(events.iter().map(|event| event.seq))
                .collect(),
        },
    }
}

/// What the presses of the key did to the pasteboard, when that is not what each of
/// them has to do. What another key did behind them is that one's, and what comes when
/// the card has gone on already is still theirs, as the input of a host is.
fn beside(
    seen: &Seen<'_>,
    part: &Seen<'_>,
    (mine, presses): (&[&Press<'_>], &[Press<'_>]),
    gives: &Gives,
) -> Option<Standing> {
    let now = seen.now;
    let press = mine.last()?;
    let times = mine.len();
    let of_mine = |seq: u64| {
        let by = presses.iter().rev().find(|press| press.down.seq < seq);
        by.is_some_and(|by| mine.iter().any(|press| press.down.seq == by.down.seq))
    };
    let after = seen.events.iter().filter(|event| of_mine(event.seq));
    let mut copied = Vec::new();
    let mut read = Vec::new();
    let mut foreign = None;
    for event in after {
        match &event.event {
            Event::Clipboard { text, own, .. } if *own != Some(false) => {
                copied.push((event.seq, text.as_deref()));
            }
            // iPadOS has commands of its own on these chords.
            Event::Clipboard {
                put: Some(false), ..
            } => foreign = foreign.or(Some(event.seq)),
            Event::PasteboardRead { .. } => read.push(event.seq),
            _ => {}
        }
    }
    let wrong = |why: String, at: Vec<u64>| Some(Standing::Wrong { why, at });
    let waits = press.up.is_none_or(|up| now <= up + LOST_MS);
    let wanted = match &gives.copies {
        None => None,
        Some(Copies::Text(text)) => Some(text.clone()),
        Some(Copies::Block { block, lines }) => {
            let spot = printed::spot(part, 0);
            match spot.map(|spot| selects::whole(block, spot, *lines)) {
                Some(text) => Some(text),
                None => return Some(Standing::Spoiled("nobody knows where the text lies")),
            }
        }
    };
    let chord = &press.chord;
    if let Some(seq) = foreign {
        return wrong(
            format!("{chord} changed the pasteboard without yebisu"),
            vec![press.down.seq, seq],
        );
    }
    match (&wanted, copied.as_slice()) {
        (None, []) => {}
        (None, [(seq, text), ..]) => {
            return wrong(format!("{chord} copied {text:?}"), vec![*seq]);
        }
        (Some(_), all) if all.len() < times && waits => return Some(Standing::Open),
        (Some(_), all) if all.len() != times => {
            let at = std::iter::once(press.down.seq).chain(all.iter().map(|(seq, _)| *seq));
            return wrong(
                match all.len() {
                    0 => format!("{chord} copied nothing"),
                    copies => format!("{chord} copied {copies} times, pressed {times} times"),
                },
                at.collect(),
            );
        }
        (Some(wanted), all) => {
            let same = |text: &str| selects::trimmed(text) == selects::trimmed(wanted);
            let other = all.iter().find(|(_, text)| !text.is_some_and(same));
            if let Some((seq, text)) = other {
                return wrong(
                    format!("{chord} copied {text:?}, wanted {wanted:?}"),
                    vec![*seq],
                );
            }
        }
    }
    match (gives.reads, read.first()) {
        (Some(false), Some(_)) => wrong(format!("{chord} read the pasteboard"), read),
        (Some(true), _) if read.len() < times && waits => Some(Standing::Open),
        (Some(true), _) if read.len() < times => wrong(
            format!("{chord} did not read the pasteboard"),
            vec![press.down.seq],
        ),
        _ => None,
    }
}

/// A contact on the terminal by its first and its last cell.
struct Contact<'a> {
    from: &'a Cell,
    to: &'a Cell,
    began: usize,
    lifted: u64,
}

/// How the round of a text stands, whether the app may go on, and whether a contact
/// went from mark to mark.
fn selected(part: &Seen<'_>, now: u64, target: &Target) -> (Standing, bool, bool) {
    let ends = part.hits(&target.ends);
    let contacts = contacts(part, target);
    // The range that Copy takes is the one before it.
    let end = ends
        .iter()
        .copied()
        .find(|end| contacts.iter().any(|contact| contact.began < *end));
    let last = contacts
        .iter()
        .rev()
        .find(|contact| end.is_none_or(|end| contact.began < end));
    let Some(contact) = last else {
        return (Standing::Open, false, false);
    };
    let spot = printed::spot(part, contact.began);
    let Some(spot) = spot.filter(|spot| spot.pane == contact.from.pane) else {
        return (
            Standing::Spoiled("nobody knows where the text lies"),
            false,
            false,
        );
    };
    let on = |place: &Place, cell: &Cell| {
        place_of(&target.block, spot, place).is_some_and(|(row, column)| {
            cell.row == row && cell.column.abs_diff(column) <= place.near
        })
    };
    let slip = selects::is_a_slip(part, contact.began, target.by);
    let hit = !slip && on(&target.from, contact.from) && on(&target.to, contact.to);
    let Some(end) = end else {
        return (Standing::Open, false, hit && !waits_for_copy(part, contact));
    };
    let rested = part
        .events
        .get(end)
        // A selection is there from the first cell on.
        .is_some_and(|event| now >= event.ms.max(contact.lifted) + target.rest_ms);
    if hit {
        let standing = if rested {
            Standing::Clean
        } else {
            Standing::Open
        };
        (standing, rested, true)
    } else {
        let why = if slip {
            "it was a tap or a scroll"
        } else {
            "it did not begin and end at the marks"
        };
        (Standing::Spoiled(why), rested, false)
    }
}

/// Whether the contact selected something, the edit bar stands there and the hand took
/// nothing of it yet: what is missing then is the hand's.
fn waits_for_copy(part: &Seen<'_>, contact: &Contact<'_>) -> bool {
    let bar = facts::Fact::Menu("edit_bar".into());
    let open = facts::before(part, &bar, part.events.len()).is_some_and(|bar| !bar.is_null());
    let mut behind = part.events[contact.began..].iter();
    let selected = behind.any(|e| matches!(e.event, Event::Selection { text: Some(_), .. }));
    let lifted = behind.filter(|event| event.ms >= contact.lifted);
    open && selected
        && !lifted.map(|event| &event.event).any(|event| {
            matches!(
                event,
                Event::Menu {
                    picked: Some(_),
                    ..
                } | Event::Key {
                    phase: KeyPhase::Down,
                    origin: Origin::Hardware,
                    ..
                }
            )
        })
}

fn contacts<'a>(part: &Seen<'a>, target: &Target) -> Vec<Contact<'a>> {
    let mut all = Vec::new();
    let mut open: Option<(usize, &Cell)> = None;
    for (index, event) in part.events.iter().enumerate() {
        let Event::Touch {
            phase,
            pointer,
            cell,
            button,
            ..
        } = &event.event
        else {
            continue;
        };
        if event.event.is_off_the_app() || *pointer != target.by {
            continue;
        }
        match phase {
            TouchPhase::Began if *button == Some(Button::Secondary) => open = None,
            TouchPhase::Began => open = cell.as_ref().map(|cell| (index, cell)),
            TouchPhase::Ended => {
                if let (Some((began, from)), Some(to)) = (open.take(), cell) {
                    all.push(Contact {
                        from,
                        to,
                        began,
                        lifted: event.ms,
                    });
                }
            }
            TouchPhase::Cancelled => open = None,
            TouchPhase::Moved | TouchPhase::Hover => {}
        }
    }
    all
}

/// The cell of a place in a printed text, on the whole grid.
pub(crate) fn place_of(block: &str, spot: &Spot, place: &Place) -> Option<(u16, u16)> {
    let rows = printed::grid::rows(block, spot.columns);
    let count = i32::try_from(rows.len()).ok()?;
    let index = if place.row < 0 {
        count + place.row
    } else {
        place.row
    };
    let row = rows.get(usize::try_from(index).ok()?)?;
    let end = row.glyphs.last().map_or(0, |glyph| glyph.last());
    let column = place.column.unwrap_or(end / 2);
    (column < spot.columns).then_some((
        spot.row.checked_add(u16::try_from(index).ok()?)?,
        spot.column.checked_add(column)?,
    ))
}

/// The characters at the two places of a target, for the card.
pub(crate) fn glyphs_of(target: &Target, columns: u16) -> Option<(String, String)> {
    let spot = Spot {
        pane: String::new(),
        row: 0,
        column: 0,
        columns,
        text: None,
    };
    let rows = printed::grid::rows(&target.block, columns);
    let at = |place: &Place| {
        let (row, column) = place_of(&target.block, &spot, place)?;
        let glyphs = &rows.get(usize::from(row))?.glyphs;
        let covers =
            |glyph: &&printed::grid::Glyph| (glyph.column..=glyph.last()).contains(&column);
        glyphs.iter().find(covers).map(|glyph| glyph.text.clone())
    };
    Some((at(&target.from)?, at(&target.to)?))
}

fn told(state: &State) -> String {
    let parts = state.iter().map(|(name, value)| match value {
        Value::String(text) => format!("{name}={text}"),
        value => format!("{name}={value}"),
    });
    parts.collect::<Vec<_>>().join(" ")
}

/// Every round of `press` (of every key without it) whose state holds `within` was
/// done once as it was asked, and gave exactly what it has to give.
pub(super) fn keys(seen: &Seen<'_>, press: Option<&str>, within: &State) -> Verdict {
    let Some(cycle) = seen.cycle() else {
        return Verdict::Pending;
    };
    let wanted = press.map(chord);
    let rounds = cycle.rounds();
    let windows = windows(seen, cycle);
    let mut asked = false;
    let mut open = false;
    for (step, round) in rounds.iter().enumerate() {
        let Round::Press(key, state) = round else {
            continue;
        };
        if wanted
            .as_ref()
            .is_some_and(|wanted| chord(&key.press) != *wanted)
            || !holds(state, within)
        {
            continue;
        }
        asked = true;
        let mut clean = false;
        for window in windows.iter().filter(|window| window.step == step) {
            match &window.standing {
                Standing::Wrong { why, at } => {
                    return Verdict::fail(format!("{} ({why})", told(state)), at.clone());
                }
                Standing::Clean => clean = true,
                Standing::Open | Standing::Spoiled(_) => {}
            }
        }
        open |= !clean;
    }
    if asked && !open {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The part of the gesture in which the hand did the round `name` as it was asked, and
/// whether that is over: then what is missing in it will not come any more.
fn done<'a>(seen: &Seen<'a>, name: &str) -> Option<(Seen<'a>, bool)> {
    let cycle = seen.cycle()?;
    let rounds = cycle.rounds();
    let windows = windows(seen, cycle);
    let mut mine = windows.iter().rev().filter(|window| {
        let round = rounds.get(window.step);
        round.is_some_and(|round| round.name() == name) && window.standing == Standing::Clean
    });
    let window = mine.next()?;
    Some((seen.part(window.from, window.to), window.to.is_some()))
}

/// The same for what is written down about it.
pub(super) fn part<'a>(seen: &Seen<'a>, name: &str) -> Option<Seen<'a>> {
    done(seen, name).map(|(part, _)| part)
}

pub(super) fn in_round(seen: &Seen<'_>, name: &str, checks: &[Check]) -> Verdict {
    if let Some(wrong) = wrong(seen, name, checks) {
        return wrong;
    }
    match done(seen, name) {
        None => given_up(seen, name, checks).unwrap_or(Verdict::Pending),
        Some((part, true)) => super::during::closed(&part, checks),
        Some((part, false)) => Verdict::all(checks.iter().map(|check| check.judge(&part))),
    }
}

/// What went wrong in a round `name` although it was asked for again or never ended well:
/// that takes nothing back.
fn wrong(seen: &Seen<'_>, name: &str, checks: &[Check]) -> Option<Verdict> {
    let cycle = seen.cycle()?;
    let rounds = cycle.rounds();
    let mine = |window: &&Window| rounds.get(window.step).map(Round::name) == Some(name);
    windows(seen, cycle).iter().filter(mine).find_map(|window| {
        match (&window.standing, rounds.get(window.step)) {
            (Standing::Wrong { why, at }, _) => Some(Verdict::fail(why.clone(), at.clone())),
            // What the hand did right before it did it again.
            (Standing::Spoiled(_), Some(Round::Do(ask))) => {
                let part = seen.part(window.from, window.to);
                let slip = slipped(&part, ask)?;
                part.first(&ask.hand).filter(|hand| *hand < slip)?;
                let first = part.part(0, Some(slip));
                let found = Verdict::all(checks.iter().map(|check| check.judge(&first)));
                Some(found).filter(|found| matches!(found, Verdict::Fail { .. }))
            }
            _ => None,
        }
    })
}

/// The hand did the motion, nothing came of it, and the card went on: what is missing
/// then does not come any more, whatever other rounds the claim is about.
fn given_up(seen: &Seen<'_>, name: &str, checks: &[Check]) -> Option<Verdict> {
    let rounds = seen.cycle()?.rounds();
    let windows = windows(seen, seen.cycle()?);
    let window = windows.iter().rev().find(|window| {
        rounds
            .get(window.step)
            .is_some_and(|round| round.name() == name)
            && window.reached
            && window.to.is_some()
            && window.standing == Standing::Open
    })?;
    let part = seen.part(window.from, window.to);
    let last = part.events.iter().rev().find(|e| !e.event.is_passive());
    match missing_in(&part, checks, false, window.gave_up) {
        Lack::Effect(why) => Some(Verdict::fail(why, last.map(|last| last.seq))),
        Lack::Hand | Lack::Unknown => None,
    }
}

/// What is missing. The hand that went from mark to mark and finds no Copy to press
/// did its part, once the owner says so: until then it may still be on its way there.
pub(super) fn lack(seen: &Seen<'_>, name: &str, checks: &[Check]) -> Lack {
    let (part, ended) = match part(seen, name) {
        Some(part) => (part, true),
        None => match reached(seen, name) {
            Some(part) => (part, false),
            None => return Lack::Hand,
        },
    };
    let last = seen.events.last().map(|last| &last.event);
    missing_in(&part, checks, ended, last == Some(&Event::NothingHappened))
}

/// The same in a round that `ended` as it should, or that did not. `said`: the owner
/// said that nothing came.
fn missing_in(part: &Seen<'_>, checks: &[Check], ended: bool, said: bool) -> Lack {
    let on_its_way = !ended && !said;
    let part = part.closed();
    let checks = checks.iter().map(|check| match check {
        Check::Selects { pointer, block, .. } if on_its_way => Cow::Owned(Check::Selects {
            pointer: *pointer,
            block: block.clone(),
            clipboard: None,
        }),
        check => Cow::Borrowed(check),
    });
    let mut pending: Vec<Cow<'_, Check>> = Vec::new();
    for check in checks {
        match check.judge(&part) {
            // Something else came, so what the round waits for does not.
            Verdict::Fail { why, .. } => return Lack::Effect(why),
            Verdict::Pending => pending.push(check),
            _ => {}
        }
    }
    let mut found = Lack::Unknown;
    for lack in pending.iter().map(|check| check.lack(&part)) {
        match lack {
            Lack::Hand if ended => return Lack::Hand,
            Lack::Effect(_) if found == Lack::Unknown => found = lack,
            _ => {}
        }
    }
    found
}

/// The round that waits for its end although the hand did its motion.
fn reached<'a>(seen: &Seen<'a>, name: &str) -> Option<Seen<'a>> {
    let cycle = seen.cycle()?;
    let rounds = cycle.rounds();
    let windows = windows(seen, cycle);
    let last = windows.last()?;
    let named = rounds.get(last.step)?.name() == name;
    (named && last.reached).then(|| seen.part(last.from, last.to))
}

/// Whether `index` lies in the round `name`, and that is not over, or ended without what
/// it waited for, or behind what the hand did in one that it slipped in. What came in the
/// first is judged later, what came in the second failed it, and the third is asked for
/// again: no claim about another round has to fail for that.
pub(super) fn is_unfinished(seen: &Seen<'_>, name: &str, index: usize) -> bool {
    let Some(cycle) = seen.cycle() else {
        return false;
    };
    let rounds = cycle.rounds();
    windows(seen, cycle).iter().any(|window| {
        let round = rounds.get(window.step);
        let inside = (window.from..window.to.unwrap_or(usize::MAX)).contains(&index);
        inside
            && round.map(Round::name) == Some(name)
            && match (&window.standing, round) {
                (Standing::Open, _) => window.to.is_none() || window.reached,
                (Standing::Wrong { .. }, Some(Round::Do(_))) => true,
                (Standing::Spoiled(_), Some(Round::Do(ask))) => {
                    let part = seen.part(window.from, window.to);
                    let acts = [part.first(&ask.hand), slipped(&part, ask)];
                    let first = acts.into_iter().flatten().min();
                    first.is_some_and(|first| window.from + first <= index)
                }
                _ => false,
            }
    })
}

/// Whether the input at `index` came of what the hand did in the way of the round `name`
/// while the card asked for nothing: between two rounds, or behind the last one.
pub(super) fn is_between(seen: &Seen<'_>, name: &str, index: usize) -> bool {
    let Some(cycle) = seen.cycle() else {
        return false;
    };
    let mut asks = cycle.asks.iter();
    let slip = asks
        .find(|ask| ask.name == name)
        .and_then(|ask| ask.slip.as_ref());
    let Some(slip) = slip else {
        return false;
    };
    let last = seen.events[..index]
        .iter()
        .rposition(|event| matches!(event.event, Event::Round { .. }));
    let over =
        last.filter(|last| matches!(seen.events[*last].event, Event::Round { over: true, .. }));
    over.is_some_and(|over| {
        seen.hits(slip)
            .iter()
            .any(|slip| (over..index).contains(slip))
    })
}

/// The part of the gesture that `in_round` looks at, with the position of `index` in
/// it.
pub(super) fn inside<'a>(seen: &Seen<'a>, name: &str, index: usize) -> Option<(Seen<'a>, usize)> {
    let part = part(seen, name)?;
    let from = part.before.len().checked_sub(seen.before.len())?;
    let inside = (from..from + part.events.len()).contains(&index);
    inside.then(|| (part, index - from))
}

/// Whether the input at `index` came after a press of the hand in the cycle. What it
/// has to be says the round; a key that slipped in gives what it gives.
pub(super) fn explains(seen: &Seen<'_>, index: usize) -> bool {
    let Some(input) = seen.events.get(index) else {
        return false;
    };
    let began = seen
        .events
        .iter()
        .find(|event| matches!(event.event, Event::Round { .. }));
    let Some(began) = began.filter(|began| began.seq < input.seq) else {
        return false;
    };
    seen.events.iter().any(|event| {
        event.seq > began.seq
            && event.ms <= input.ms + super::seen::RACE_MS
            && matches!(
                event.event,
                Event::Key {
                    phase: KeyPhase::Down,
                    origin: Origin::Hardware,
                    ..
                }
            )
    })
}

/// What each round asked for and what came of it: the chord that the keyboard sent,
/// by the key that the card named.
pub(super) fn notes(seen: &Seen<'_>) -> Option<Value> {
    let cycle = seen.cycle()?;
    let rounds = cycle.rounds();
    let presses = presses(seen, cycle, &rounds);
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for window in windows(seen, cycle).iter() {
        let Some(Round::Press(key, _)) = rounds.get(window.step) else {
            continue;
        };
        let asked = key.label.clone().unwrap_or_else(|| key.press.clone());
        let came = all.entry(asked).or_default();
        let part = seen.part(window.from, window.to);
        let range = part.events.first().map_or(0, |event| event.seq)
            ..=part.events.last().map_or(0, |event| event.seq);
        for press in presses
            .iter()
            .filter(|press| range.contains(&press.down.seq))
        {
            if !came.contains(&press.chord) {
                came.push(press.chord.clone());
            }
        }
    }
    (!all.is_empty()).then(|| json!(all))
}
