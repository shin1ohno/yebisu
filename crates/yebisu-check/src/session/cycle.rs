//! A cycle as it goes on: which round the card asks for, and what the app sets up
//! for the next one.
use super::Session;
use crate::{
    catalog::{
        Act,
        cycle::{Ask, Cycle, KEY_REPORTS, Round, State, holds},
    },
    checks::{
        Seen,
        cycle::{Standing, Window, glyphs_of, missing, windows},
    },
    event::{Event, Pointer, Spot, Stamped},
};
use serde_json::Value;

/// A setting that does not show in the record by now will not. What the hand does
/// then is judged by what the record says, so yebisu answers for it.
const IN_FORCE_MS: u64 = 1000;

/// What the card asks for in a cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// The round's place among those of the cycle.
    pub step: usize,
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
                let rounds = windows(&seen, cycle);
                let over = |last: &Window| last.through || self.is_stuck(&seen, last);
                if !rounds.last().is_some_and(over) {
                    return turned;
                }
                let rounds = cycle.rounds();
                let name = rounds.get(step).map(|round| round.name().to_owned());
                if let Some(round) = rounds.get(step) {
                    turned.acts.extend(round.own_acts().1.iter().cloned());
                }
                let left = undone(self.open_rounds(cycle, true)).len();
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

    /// A round that does not end by itself must not cost the owner the rest: iPadOS kept
    /// the key for itself, and the owner says so, or the hand did its motion and yebisu
    /// did nothing.
    fn is_stuck(&self, seen: &Seen<'_>, last: &Window) -> bool {
        if last.gave_up {
            return true;
        }
        let Some(gesture) = self.gesture().filter(|_| last.reached) else {
            return false;
        };
        let rounds = gesture.cycle.as_ref().map(Cycle::rounds);
        let Some(name) = rounds.as_ref().and_then(|all| all.get(last.step)) else {
            return false;
        };
        let round = (name.name(), last.from);
        let mut claims = gesture.claims.iter();
        claims.any(|claim| claim.is_owed_a_round(seen, gesture.settle_ms, round))
    }

    /// The rounds that nothing was decided about yet, each with how often the owner said
    /// that nothing came of it. `ends`: as they are once the last one is over.
    fn open_rounds(&self, cycle: &Cycle, ends: bool) -> Vec<(usize, usize)> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let mut windows = windows(&self.seen(gesture), cycle).into_owned();
        if let Some(last) = windows.last_mut().filter(|_| ends) {
            last.to = last.to.or(Some(usize::MAX));
        }
        let of = |step: usize| windows.iter().filter(move |window| window.step == step);
        let done = |window: &Window| {
            let silent = window.reached && window.standing == Standing::Open;
            matches!(window.standing, Standing::Clean | Standing::Wrong { .. })
                || silent && window.to.is_some()
        };
        // The card asked, the owner said so, and the record agrees.
        let nothing = |window: &&Window| window.to.is_some() && window.gave_up && !window.reached;
        (0..cycle.rounds().len())
            .filter(|step| !of(*step).any(done))
            .map(|step| (step, of(step).filter(nothing).count()))
            .collect()
    }

    fn undone(&self, cycle: &Cycle) -> Vec<(usize, usize)> {
        undone(self.open_rounds(cycle, false))
    }

    /// The cycle is over, and the record has nothing of some rounds.
    pub(super) fn has_lost_rounds(&self) -> bool {
        let cycle = self.gesture().and_then(|gesture| gesture.cycle.as_ref());
        cycle.is_some_and(|cycle| {
            let open = self.open_rounds(cycle, false);
            !open.is_empty() && open.iter().all(|(_, nothing)| *nothing >= 2)
        })
    }

    fn left(&self, cycle: &Cycle) -> usize {
        self.undone(cycle).len()
    }

    /// The round behind `last`. What the hand missed comes again: a key when all the
    /// others were asked for, marks at once, because they lie where the hand is. What
    /// gave nothing at all comes behind everything else.
    fn next_round(&self, cycle: &Cycle, last: Option<usize>) -> Option<usize> {
        let from = match last {
            Some(last) if cycle.keys.is_empty() => last,
            Some(last) => last + 1,
            None => 0,
        };
        let undone = self.undone(cycle).into_iter();
        let next = undone.min_by_key(|(step, nothing)| (*nothing, *step < from, *step));
        next.map(|(step, _)| step)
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
        let before = cycle.before.iter();
        let before = before.filter(|before| holds(&state, &before.when));
        // First, because a host that is opened begins anew.
        let mut acts: Vec<Act> = before.flat_map(|before| before.acts.clone()).collect();
        let opens = |act: &Act| matches!(act, Act::Open { host, .. } if *host == cycle.host);
        let mut missing = missing(&self.seen(gesture), cycle, &state);
        if acts.iter().any(opens)
            && let Some(reports) = state.get(KEY_REPORTS)
        {
            missing.insert(KEY_REPORTS.to_owned(), reports.clone());
        }
        acts.extend(missing.into_iter().map(|(name, value)| match value {
            Value::Bool(on) if name == KEY_REPORTS => Act::ReportKeys {
                host: cycle.host.clone(),
                on,
            },
            value => Act::Set {
                option: name,
                value,
            },
        }));
        acts.extend(round.own_acts().0.iter().cloned());
        acts
    }

    /// The word that the card asks for now, where the round is one.
    pub fn asked_word(&self) -> Option<&Ask> {
        let (step, _) = self.round_now()?;
        let cycle = self.gesture()?.cycle.as_ref()?;
        match cycle.rounds().get(step)? {
            Round::Do(ask) => Some(*ask),
            Round::Press(..) | Round::Select(_) => None,
        }
    }

    /// The round that the card asks for, or that the app sets up, and whether it is
    /// through with that.
    fn round_now(&self) -> Option<(usize, bool)> {
        if let Some((step, _)) = self.arranging {
            return Some((step, false));
        }
        let mut events = self.record[self.start..].iter().rev();
        let last = events.find_map(|event| match event.event {
            Event::Round { step, over, .. } => Some((step, over)),
            _ => None,
        });
        last.filter(|(_, over)| !over).map(|(step, _)| (step, true))
    }

    /// What the card asks for now; `None` without a cycle, before it begins and after
    /// its last round.
    pub fn asked_round(&self) -> Option<Asked> {
        let gesture = self.gesture()?;
        let cycle = gesture.cycle.as_ref()?;
        let (step, ready) = self.round_now()?;
        let undone = self.undone(cycle);
        // A round that rests is done, and the app not through with it: were the number
        // lower now, the hand would press the next key too early.
        let rests = ready && !undone.iter().any(|(at, _)| *at == step);
        let left = undone.len() + usize::from(rests);
        if left == 0 {
            return None;
        }
        let rounds = cycle.rounds();
        Some(match rounds.get(step)? {
            Round::Press(key, _) => Asked {
                step,
                sign: key.label.clone().unwrap_or_else(|| signs(&key.press)),
                by: None,
                marks: None,
                left,
                ready,
            },
            Round::Do(ask) => Asked {
                step,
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
                    step,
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

/// Those that the card may still ask for. One that gave nothing comes once more.
fn undone(mut open: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    open.retain(|(_, nothing)| *nothing < 2);
    open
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
