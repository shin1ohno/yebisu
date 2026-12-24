//! What a person makes of one look: words grouped with the control they are
//! on, states told by words or colours, and what the terminal shows. Words too
//! small or too faint to read are left out here, once for every use.
use super::knows::{self, Does};
use crate::ux_lab::{
    goal::State,
    person::{Person, Rect},
    screen::Look,
};
use gpui::{Bounds, Pixels, Rgba};

/// Colours people name; greys have none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tint {
    Red,
    Yellow,
    Green,
    Blue,
}

fn tint(c: Rgba) -> Option<Tint> {
    let (high, low) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    // Text of this app is slightly blue; a tint is clearly coloured.
    if high < 0.35 || (high - low) / high < 0.28 {
        return None;
    }
    let span = high - low;
    let hue = if high == c.r {
        ((c.g - c.b) / span).rem_euclid(6.0) * 60.0
    } else if high == c.g {
        ((c.b - c.r) / span + 2.0) * 60.0
    } else {
        ((c.r - c.g) / span + 4.0) * 60.0
    };
    Some(match hue {
        25.0..75.0 => Tint::Yellow,
        75.0..165.0 => Tint::Green,
        165.0..290.0 => Tint::Blue,
        _ => Tint::Red,
    })
}

pub(super) fn rect(b: &Bounds<Pixels>) -> Rect {
    Rect::new(
        b.origin.x.into(),
        b.origin.y.into(),
        b.size.width.into(),
        b.size.height.into(),
    )
}

/// Words of one print on one line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Words {
    pub(crate) text: String,
    pub(crate) at: Rect,
    pub(crate) size: f32,
    pub(crate) contrast: f32,
    /// Its own colour or the one behind it.
    pub(crate) tint: Option<Tint>,
    /// The colour behind it is a strong one, as on a badge.
    pub(crate) filled: bool,
    /// How light the ground behind it is, 0 to 1: the row now shown differs
    /// from its neighbours in this.
    pub(crate) ground: f32,
    /// How well it can be read (`Person::ease`); above 0 always.
    pub(crate) ease: f64,
}

impl Words {
    /// The app cut the words here.
    pub(crate) fn cut(&self) -> bool {
        let text = self.text.trim_end();
        text.ends_with('…') || text.ends_with("...")
    }
}

/// A control with what is written on it.
#[derive(Clone, Debug)]
pub(crate) struct Thing {
    pub(crate) name: String,
    pub(crate) does: Does,
    /// All of it that is visible.
    pub(crate) at: Rect,
    /// The part to aim at: free of the controls lying on it.
    pub(crate) aim: Rect,
    /// In reading order, without the words of controls lying on it.
    pub(crate) words: Vec<Words>,
    pub(crate) state: Option<State>,
}

impl Thing {
    /// What a person calls it: the first words that are no state.
    pub(crate) fn label(&self) -> &str {
        self.words
            .iter()
            .find(|w| knows::state_word(&w.text).is_none())
            .map_or("", |w| w.text.trim())
    }

    /// Whose it is, as far as it says so: the name, and "space · host".
    pub(crate) fn who(&self) -> Who {
        let name = self.label().to_owned();
        let place = self
            .words
            .iter()
            .rev()
            .find(|w| w.text.contains(" · ") && w.text.trim() != name);
        let place = place.map(|w| w.text.trim().to_owned());
        match (self.does, place) {
            // A space says "agent · state · branch" about its first agent.
            (Does::Space, Some(detail)) => {
                let agent = detail.split(" · ").next().unwrap_or_default();
                Who {
                    name: agent.to_owned(),
                    place: None,
                }
            }
            (Does::Next, _) => Who {
                name: self.next_name(),
                place: None,
            },
            (_, place) => Who { name, place },
        }
    }

    /// Of "3 waiting · Fix the login page · Next": the name.
    fn next_name(&self) -> String {
        let other = |w: &&Words| {
            let text = w.text.to_lowercase();
            !knows::calls(&text) && !text.starts_with("next") && !text.contains(" · ")
        };
        let name = self.words.iter().find(other);
        name.map(|w| w.text.trim().to_owned()).unwrap_or_default()
    }

    pub(crate) fn text(&self) -> String {
        join(self.words.iter())
    }

    pub(crate) fn asks(&self) -> bool {
        self.state == Some(State::Waiting)
    }
}

/// An agent as a person tells it from others: by the words on the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Who {
    pub(crate) name: String,
    pub(crate) place: Option<String>,
}

/// Whether two texts can be the same one, cut at different places.
pub(crate) fn agree(a: &str, b: &str) -> bool {
    let short = |t: &str| t.trim_end_matches(['…', '.']).trim_end().to_owned();
    let (cut_a, cut_b) = (a.ends_with('…'), b.ends_with('…'));
    let (a, b) = (short(a), short(b));
    a == b || (cut_a && b.starts_with(&a)) || (cut_b && a.starts_with(&b))
}

impl Who {
    pub(crate) fn is(&self, other: &Self) -> bool {
        let same_place = match (&self.place, &other.place) {
            (Some(a), Some(b)) => agree(a, b),
            _ => true,
        };
        !self.name.is_empty() && agree(&self.name, &other.name) && same_place
    }
}

impl std::fmt::Display for Who {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.place {
            Some(place) => write!(f, "{} ({place})", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

pub(crate) fn join<'a>(words: impl Iterator<Item = &'a Words>) -> String {
    words.map(|w| w.text.trim()).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Picture {
    pub(crate) things: Vec<Thing>,
    /// Readable words on no control: headings, the status bar.
    pub(crate) loose: Vec<Words>,
    /// Where the terminal is open to the eye and the finger.
    pub(crate) terminal: Option<Rect>,
    /// Its lines from top to bottom.
    pub(crate) lines: Vec<Words>,
}

fn holds(outer: &Rect, inner: &Rect) -> bool {
    outer.x <= inner.x + 0.5
        && outer.y <= inner.y + 0.5
        && outer.right() >= inner.right() - 0.5
        && outer.bottom() >= inner.bottom() - 0.5
}

/// The state a group's heading gives its rows, such as "FAILED · 2".
fn heading_above(words: &[Words], at: Rect) -> Option<State> {
    let above =
        |w: &&Words| w.at.bottom() <= at.y + 2.0 && w.at.x >= at.x - 4.0 && w.at.x < at.x + 60.0;
    let heads = words.iter().filter(above).filter(|w| {
        let letters = w.text.chars().filter(|c| c.is_alphabetic());
        letters.clone().count() > 2 && letters.clone().all(|c| !c.is_lowercase())
    });
    let nearest = heads.max_by(|a, b| a.at.y.total_cmp(&b.at.y))?;
    knows::state_in(&nearest.text)
}

/// The largest full-width band of `at` that no control of `over` lies on.
fn free_part(at: Rect, over: &[Rect]) -> Rect {
    let mut edges = vec![at.y, at.bottom()];
    for other in over {
        edges.extend([other.y, other.bottom()].map(|y| y.clamp(at.y, at.bottom())));
    }
    edges.sort_by(f32::total_cmp);
    let mut best = Rect::new(at.x, at.y, at.w, 0.0);
    let mut start = at.y;
    for pair in edges.windows(2) {
        let middle = (pair[0] + pair[1]) / 2.0;
        if over.iter().any(|o| o.y < middle && o.bottom() > middle) {
            start = pair[1];
        } else if pair[1] - start > best.h {
            best = Rect::new(at.x, start, at.w, pair[1] - start);
        }
    }
    // Controls beside each other leave the part left or right of them.
    if best.h < 12.0 {
        let left = over.iter().map(|o| o.x).fold(at.right(), f32::min);
        let right = over.iter().map(Rect::right).fold(at.x, f32::max);
        best = if left - at.x >= at.right() - right {
            Rect::new(at.x, at.y, left - at.x, at.h)
        } else {
            Rect::new(right, at.y, at.right() - right, at.h)
        };
    }
    best
}

impl Picture {
    pub(crate) fn of(look: &Look, person: &Person, points_per_mm: f32) -> Self {
        let mut words: Vec<Words> = look
            .texts
            .iter()
            .filter_map(|seen| {
                // Print of which a part is cut away is read more slowly.
                let ease = person.ease(seen.font_size, seen.contrast, points_per_mm)
                    * f64::from(seen.visible);
                let (own, behind) = (tint(seen.fg), tint(seen.bg));
                (ease > 0.0 && !seen.text.trim().is_empty()).then(|| Words {
                    text: seen.text.clone(),
                    at: rect(&seen.bounds),
                    size: seen.font_size,
                    contrast: seen.contrast,
                    tint: behind.or(own),
                    filled: behind.is_some(),
                    ground: (seen.bg.r + seen.bg.g + seen.bg.b) / 3.0,
                    ease,
                })
            })
            .collect();
        let terminal = look
            .controls
            .iter()
            .find(|c| knows::does(&c.name).0 == Does::Terminal)
            .map(|c| rect(&c.at));
        let mut controls: Vec<(Rect, &str, Does)> = look
            .controls
            .iter()
            .map(|c| (rect(&c.at), c.name.as_str(), knows::does(&c.name).0))
            .filter(|(at, _, does)| *does != Does::Terminal && at.w > 8.0 && at.h > 8.0)
            .collect();
        // Small controls first: words belong to the innermost one.
        controls.sort_by(|a, b| (a.0.w * a.0.h).total_cmp(&(b.0.w * b.0.h)));
        let mut things: Vec<Thing> = Vec::with_capacity(controls.len());
        for (index, (at, name, does)) in controls.iter().enumerate() {
            // Two parts with one effect (a row and the name on it) are one.
            let over: Vec<Rect> = controls[..index]
                .iter()
                .filter(|(_, _, does)| *does != Does::Part)
                .filter(|(inner, other, _)| holds(at, inner) && !knows::same_effect(other, name))
                .map(|(inner, _, _)| *inner)
                .collect();
            let on = |w: &Words| {
                let centre = w.at.centre();
                at.holds(centre) && !over.iter().any(|o| o.holds(centre))
            };
            let mut mine: Vec<Words> = words.iter().filter(|w| on(w)).cloned().collect();
            in_reading_order(&mut mine);
            let mine = rejoin(mine);
            let mut state = mine.iter().find_map(|w| knows::state_word(&w.text));
            if matches!(does, Does::Card | Does::Next) {
                state = Some(State::Waiting);
            }
            if state.is_none() && *does == Does::Agent {
                state = heading_above(&words, *at);
            }
            if state.is_none() && matches!(does, Does::Agent | Does::Tab) {
                state = look
                    .marks
                    .iter()
                    .filter(|m| at.holds(rect(&m.at).centre()) && m.contrast > 1.5)
                    .find_map(|m| match tint(m.color)? {
                        Tint::Red => Some(State::Waiting),
                        Tint::Yellow => Some(State::Working),
                        Tint::Green => Some(State::Finished),
                        Tint::Blue => None,
                    });
            }
            things.push(Thing {
                name: (*name).into(),
                does: *does,
                at: *at,
                aim: free_part(*at, &over),
                words: mine,
                state,
            });
        }
        // A part of a larger control with the same effect is not a control of
        // its own.
        let parts: Vec<bool> = things
            .iter()
            .enumerate()
            .map(|(index, thing)| {
                things[index + 1..].iter().any(|o| {
                    holds(&o.at, &thing.at)
                        && (thing.does == Does::Part || knows::same_effect(&o.name, &thing.name))
                })
            })
            .collect();
        let mut keep = parts.iter().map(|part| !part);
        things.retain(|_| keep.next().unwrap_or(true));
        things.sort_by(|a, b| {
            (a.at.y, a.at.x)
                .partial_cmp(&(b.at.y, b.at.x))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        words.retain(|w| !things.iter().any(|t| t.at.holds(w.at.centre())));
        let (inside, loose): (Vec<_>, Vec<_>) = words
            .into_iter()
            .partition(|w| terminal.is_some_and(|t| t.holds(w.at.centre())));
        Self {
            things,
            loose,
            terminal,
            lines: lines(inside),
        }
    }

    pub(crate) fn find(&self, name: &str) -> Option<&Thing> {
        self.things.iter().find(|t| t.name == name)
    }

    /// The same control in this look: the nearest one of its name, for some
    /// share one.
    pub(crate) fn again(&self, thing: &Thing) -> Option<&Thing> {
        let far = |t: &&Thing| {
            let (a, b) = (t.at.centre(), thing.at.centre());
            (a.0 - b.0).hypot(a.1 - b.1)
        };
        self.things
            .iter()
            .filter(|t| t.name == thing.name)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    pub(crate) fn doing(&self, does: Does) -> impl Iterator<Item = &Thing> {
        self.things.iter().filter(move |t| t.does == does)
    }

    pub(crate) fn first(&self, does: Does) -> Option<Thing> {
        self.doing(does).next().cloned()
    }

    /// A control of this kind on another one.
    pub(crate) fn on(&self, outer: &Thing, does: Does) -> Option<Thing> {
        self.doing(does).find(|t| holds(&outer.at, &t.at)).cloned()
    }

    /// What the terminal shows, to tell whether it changed.
    pub(crate) fn terminal_text(&self) -> String {
        join(self.lines.iter())
    }

    /// The answers lying on a card.
    pub(crate) fn answers_on(&self, card: &Thing) -> Vec<&Thing> {
        self.doing(Does::AnswerCard)
            .filter(|b| holds(&card.at, &b.at))
            .collect()
    }

    /// The one of its kind that stands out from the others by its ground: the
    /// space or tab shown now.
    pub(crate) fn current(&self, does: Does) -> Option<&Thing> {
        let ground = |t: &Thing| t.words.first().map(|w| w.ground);
        let mut all: Vec<(&Thing, f32)> = self
            .doing(does)
            .filter_map(|t| Some((t, ground(t)?)))
            .collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        let ((_, usual), (lightest, light)) = (all.first()?, all.last()?);
        (light - usual > 0.02).then_some(*lightest)
    }
}

/// Lines from top to bottom, words of one line from left to right.
fn in_reading_order(words: &mut [Words]) {
    words.sort_by(|a, b| a.at.centre().1.total_cmp(&b.at.centre().1));
    let mut start = 0;
    for index in 1..=words.len() {
        let same = index < words.len() && {
            let (first, this) = (&words[start], &words[index]);
            this.at.centre().1 - first.at.centre().1 < first.size.max(this.size) * 0.6
        };
        if !same {
            words[start..index].sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
            start = index;
        }
    }
}

/// Joins neighbours of one print that differ only in their font, such as
/// Japanese and Latin letters in one name.
fn rejoin(words: Vec<Words>) -> Vec<Words> {
    let mut joined: Vec<Words> = Vec::with_capacity(words.len());
    for next in words {
        if let Some(last) = joined.last_mut() {
            let gap = next.at.x - last.at.right();
            let row = (next.at.centre().1 - last.at.centre().1).abs() < next.size * 0.5;
            let print = next.size == last.size
                && next.tint == last.tint
                && next.filled == last.filled
                && (next.contrast - last.contrast).abs() < 0.5;
            if row && print && gap > -next.size && gap < next.size * 0.7 {
                if gap > next.size * 0.25 {
                    last.text.push(' ');
                }
                last.text.push_str(&next.text);
                last.at.w = next.at.right() - last.at.x;
                continue;
            }
        }
        joined.push(next);
    }
    joined
}

/// Joins the runs of one terminal row; a wide gap parts two panes.
fn lines(mut words: Vec<Words>) -> Vec<Words> {
    in_reading_order(&mut words);
    let mut lines: Vec<Words> = Vec::new();
    for next in words {
        if let Some(line) = lines.last_mut() {
            let gap = next.at.x - line.at.right();
            let row = (next.at.centre().1 - line.at.centre().1).abs() < next.size * 0.6;
            if row && gap > -next.size && gap < next.size * 4.0 {
                line.text.push(' ');
                line.text.push_str(&next.text);
                let (right, bottom) = (
                    line.at.right().max(next.at.right()),
                    line.at.bottom().max(next.at.bottom()),
                );
                line.at.y = line.at.y.min(next.at.y);
                line.at.w = right - line.at.x;
                line.at.h = bottom - line.at.y;
                line.ease = line.ease.min(next.ease);
                line.tint = line.tint.or(next.tint);
                continue;
            }
        }
        lines.push(next);
    }
    lines
}
