//! A cycle as it goes on: which round the card asks for, and what the app sets up
//! for the next one.
use super::Session;
use crate::{
    catalog::{
        Act,
        cycle::{Cycle, KEY_REPORTS, Round, State, holds},
    },
    checks::cycle::{Standing, glyphs_of, missing, windows},
    event::{Event, Pointer, Spot, Stamped},
};
use serde_json::Value;

/// A setting that does not show in the record by now will not. What the hand does
/// then is judged by what the record says, so yebisu answers for it.
const IN_FORCE_MS: u64 = 1000;

/// What the card asks for in a cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// The key as the card draws it, or the characters to begin and to end at.
    pub sign: String,
    /// What a text is to be selected with.
    pub by: Option<Pointer>,
    /// The cells of the two marks on the painted grid, by row and column.
    pub marks: Option<[(u16, u16); 2]>,
    /// Rounds still to do, this one included.
    pub left: usize,
    /// The app is through with its part: the hand can go on.
    pub ready: bool,
}

/// What the app has to do and to write down for a cycle.
#[derive(Debug, Default)]
pub struct Turned {
    /// Recorded already, for the file.
    pub events: Vec<Stamped>,
    pub acts: Vec<Act>,
}

impl Session {
    /// The cycle's next move. `arranged`: everything it asked for before is done.
    pub fn turn_cycle(&mut self, arranged: bool, ms: u64) -> Turned {
        self.clock(ms);
        let mut turned = Turned::default();
        let Some(gesture) = self.gesture() else {
            return turned;
        };
        let Some(cycle) = &gesture.cycle else {
            return turned;
        };
        let seen = self.seen(gesture);
        if let Some((step, since)) = self.arranging {
            let rounds = cycle.rounds();
            let Some(round) = rounds.get(step) else {
                return turned;
            };
            let state = state_of(round);
            let late = self.ms >= since + IN_FORCE_MS;
            if arranged && (late || missing(&seen, cycle, &state).is_empty()) {
                let what = round.name().to_owned();
                let left = self.left(cycle);
                self.arranging = None;
                turned.events.push(self.push_round(step, what, left, false));
            }
            return turned;
        }
        let last = self.record[self.start..]
            .iter()
            .rev()
            .find_map(|event| match event.event {
                Event::Round { step, over, .. } => Some((step, over)),
                _ => None,
            });
        let next = match last {
            None if cycle
                .when
                .as_ref()
                .is_some_and(|when| seen.first(when).is_none()) =>
            {
                return turned;
            }
            None => self.next_round(cycle, None),
            // The app was started again between two rounds.
            Some((step, true)) => self.next_round(cycle, Some(step)),
            Some((step, false)) => {
                let over = windows(&seen, cycle)
                    .last()
                    .is_some_and(|last| last.through);
                if !over {
                    return turned;
                }
                let rounds = cycle.rounds();
                let name = rounds.get(step).map(|round| round.name().to_owned());
                if let Some(round) = rounds.get(step) {
                    turned.acts.extend(round.own_acts().1.iter().cloned());
                }
                let left = self.left(cycle);
                let over = self.push_round(step, name.unwrap_or_default(), left, true);
                turned.events.push(over);
                let Some(cycle) = self.gesture().and_then(|gesture| gesture.cycle.as_ref()) else {
                    return turned;
                };
                self.next_round(cycle, Some(step))
            }
        };
        if let Some(step) = next {
            turned.acts.extend(self.acts_for(step));
            self.arranging = Some((step, self.ms));
        }
        turned
    }

    fn push_round(&mut self, step: usize, what: String, left: usize, over: bool) -> Stamped {
        let round = Event::Round {
            step,
            what,
            left,
            over,
        };
        self.push(round, self.ms)
    }

    /// The rounds that nothing was decided about yet.
    fn undone(&self, cycle: &Cycle) -> Vec<usize> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let windows = windows(&self.seen(gesture), cycle);
        let done = |step: &usize| {
            windows.iter().any(|window| {
                window.step == *step
                    && matches!(window.standing, Standing::Clean | Standing::Wrong { .. })
            })
        };
        (0..cycle.rounds().len())
            .filter(|step| !done(step))
            .collect()
    }

    fn left(&self, cycle: &Cycle) -> usize {
        self.undone(cycle).len()
    }

    /// The round behind `last`. What the hand missed comes again: a key when all the
    /// others were asked for, marks at once, because they lie where the hand is.
    fn next_round(&self, cycle: &Cycle, last: Option<usize>) -> Option<usize> {
        let undone = self.undone(cycle);
        let Some(last) = last else {
            return undone.first().copied();
        };
        let again = cycle.keys.is_empty();
        let from = if again { last } else { last + 1 };
        let ahead = undone.iter().copied().find(|step| *step >= from);
        ahead.or_else(|| undone.first().copied())
    }

    /// What brings the settings of a round about, and its text.
    fn acts_for(&self, step: usize) -> Vec<Act> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let Some(cycle) = &gesture.cycle else {
            return Vec::new();
        };
        let rounds = cycle.rounds();
        let Some(round) = rounds.get(step) else {
            return Vec::new();
        };
        let state = state_of(round);
        let missing = missing(&self.seen(gesture), cycle, &state);
        let mut acts: Vec<Act> = missing
            .into_iter()
            .map(|(name, value)| match value {
                Value::Bool(on) if name == KEY_REPORTS => Act::ReportKeys {
                    host: cycle.host.clone(),
                    on,
                },
                value => Act::Set {
                    option: name,
                    value,
                },
            })
            .collect();
        let before = cycle.before.iter();
        let before = before.filter(|before| holds(&state, &before.when));
        acts.extend(before.flat_map(|before| before.acts.iter().cloned()));
        acts.extend(round.own_acts().0.iter().cloned());
        acts
    }

    /// What the card asks for now; `None` without a cycle, before it begins and after
    /// its last round.
    pub fn asked_round(&self) -> Option<Asked> {
        let gesture = self.gesture()?;
        let cycle = gesture.cycle.as_ref()?;
        let last = self.record[self.start..]
            .iter()
            .rev()
            .find_map(|event| match event.event {
                Event::Round {
                    step, over: false, ..
                } => Some(step),
                Event::Round { over: true, .. } => None,
                _ => None,
            });
        let (step, ready) = match self.arranging {
            Some((step, _)) => (step, false),
            None => (last?, true),
        };
        let left = self.left(cycle);
        if left == 0 {
            return None;
        }
        let rounds = cycle.rounds();
        Some(match rounds.get(step)? {
            Round::Press(key, _) => Asked {
                sign: key.label.clone().unwrap_or_else(|| signs(&key.press)),
                by: None,
                marks: None,
                left,
                ready,
            },
            Round::Do(ask) => Asked {
                sign: ask.say.clone(),
                by: None,
                marks: None,
                left,
                ready,
            },
            Round::Select(target) => {
                let spot = self.printed();
                let columns = spot.map_or(u16::MAX, |spot| spot.columns);
                let (from, to) = glyphs_of(target, columns)?;
                let cell = |place| {
                    spot.and_then(|spot| crate::checks::cycle::place_of(&target.block, spot, place))
                };
                Asked {
                    sign: if target.from == target.to {
                        from
                    } else {
                        format!("{from} → {to}")
                    },
                    by: Some(target.by),
                    marks: cell(&target.from).zip(cell(&target.to)).map(<[_; 2]>::from),
                    left,
                    ready,
                }
            }
        })
    }

    /// Where the practice host printed a text last.
    fn printed(&self) -> Option<&Spot> {
        let mut events = self.record.iter().rev();
        events.find_map(|event| match &event.event {
            Event::Host {
                did,
                spot: Some(spot),
                ..
            } if did == "block" => Some(spot),
            _ => None,
        })
    }
}

fn state_of(round: &Round<'_>) -> State {
    match round {
        Round::Press(_, state) => State::clone(state),
        Round::Select(_) | Round::Do(_) => State::new(),
    }
}

/// A chord in the signs that the setup pages explain: `⇧⌘V`, `←`.
pub fn signs(chord: &str) -> String {
    let chord = crate::event::chord(chord);
    let key = crate::event::base(&chord);
    let held = chord.strip_suffix(key).unwrap_or_default();
    let mut all = String::new();
    for (name, sign) in [
        ("fn-", "fn "),
        ("ctrl-", "⌃"),
        ("alt-", "⌥"),
        ("shift-", "⇧"),
        ("cmd-", "⌘"),
    ] {
        if held.contains(name) {
            all.push_str(sign);
        }
    }
    all.push_str(&match key {
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "enter" => "Return".to_owned(),
        "escape" => "Esc".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "space" => "スペース".to_owned(),
        "tab" => "Tab".to_owned(),
        key => key.to_uppercase(),
    });
    all
}
