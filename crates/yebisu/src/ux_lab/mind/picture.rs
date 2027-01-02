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

/// A row of which less is in sight, points, lies under the edge of its list.
pub(super) const THIN: f32 = 13.0;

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
    /// No part of it is cut away, as at the edge of a list.
    pub(crate) whole: bool,
}

/// A control with what is written on it.
#[derive(Clone, Debug)]
pub(crate) struct Thing {
    pub(crate) name: String,
    pub(crate) does: Does,
    /// All of it that is visible.
    pub(crate) at: Rect,
    /// Its upper edge is in sight, and its lower one: nothing of it lies
    /// further up or down.
    pub(crate) begins: bool,
    pub(crate) ends: bool,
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
    /// Nobody when the name is half cut away.
    pub(crate) fn who(&self) -> Who {
        if let Some(name) = self.shared_name() {
            return Who { name, place: None };
        }
        let named = |w: &&Words| knows::state_word(&w.text).is_none();
        if self.words.iter().find(named).is_some_and(|w| !w.whole) || self.headless() {
            return Who::default();
        }
        let name = self.label().to_owned();
        let place = self
            .words
            .iter()
            .rev()
            .find(|w| w.whole && w.text.contains(" · ") && w.text.trim() != name);
        // A title says "Shown now" in the same print before the place.
        let place = place.map(|w| w.text.trim().trim_start_matches("Shown now ").to_owned());
        match (self.does, place) {
            // A space says "agent · state · branch" about its first agent.
            (Does::Space, Some(detail)) => {
                let agent = detail.split(" · ").next().unwrap_or_default();
                Who {
                    name: agent.to_owned(),
                    place: None,
                }
            }
            // That line is cut away: the name is the space's own.
            (Does::Space, None) => Who::default(),
            (Does::Next, _) => Who {
                name: self.next_name(),
                place: None,
            },
            // A search adds the folder: "space · host · /home/me/src".
            (_, place) => {
                let end = place.as_deref().and_then(|p| p.match_indices(" · ").nth(1));
                let end = end.map(|(at, _)| at);
                Who {
                    name,
                    place: place.map(|p| p[..end.unwrap_or(p.len())].to_owned()),
                }
            }
        }
    }

    /// A card whose first line lies above the edge of its list: that line ends
    /// with how long the agent has waited, or how far the answer got.
    fn headless(&self) -> bool {
        self.name.starts_with("attention-card-") && !self.words.iter().any(|w| time(&w.text))
    }

    /// A card for several is nobody's: it is known by what it asks. Each of its
    /// rows is somebody's.
    fn shared_name(&self) -> Option<String> {
        let telling = |w: &&Words| w.text.chars().any(char::is_alphanumeric);
        match self.does {
            Does::Card if self.label().ends_with(" agents ask this") => {
                let words = self.words.iter().filter(|w| !time(&w.text));
                Some(join(words))
            }
            // Its folder stands first and lightest, then the name.
            Does::Member => {
                let about = |w: &&Words| telling(w) && !w.text.starts_with("on ");
                let light = self.words.iter().filter(about).map(|w| w.contrast);
                let light = light.fold(0.0, f32::max);
                let first = self.words.iter().find(about)?;
                let muted = |w: &&Words| about(w) && w.contrast < light * 0.8;
                let name = self.words.iter().find(muted).unwrap_or(first);
                Some(name.text.trim().to_owned())
            }
            _ => None,
        }
    }

    /// Of "3 waiting · Fix the login page · Next" or "3 left · Fix ..": the
    /// name.
    fn next_name(&self) -> String {
        let other = |w: &&Words| {
            let text = w.text.to_lowercase();
            let place = text.contains(" · ") || text.trim().ends_with(" left");
            !knows::calls(&text) && !text.starts_with("next") && !place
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

/// How long somebody has waited, or how far an answer got.
fn time(text: &str) -> bool {
    match last_word(text) {
        Some("now" | "Sent" | "Sending…") => true,
        Some("min" | "h") => {
            let count = text.split_whitespace().rev().nth(1);
            count.is_some_and(|count| count.parse::<u32>().is_ok())
        }
        _ => false,
    }
}

fn last_word(text: &str) -> Option<&str> {
    text.split_whitespace().next_back()
}

/// A name without the place that the app adds to tell namesakes of one space
/// apart, " · tab 3 · pane p2", however much of it is left before the "…".
pub(crate) fn bare(name: &str) -> &str {
    let added = |rest: &str| {
        let rest = rest.trim_start_matches(" ·").trim_end_matches('…').trim();
        ["tab ", "pane "]
            .iter()
            .any(|word| word.starts_with(rest) || rest.starts_with(word))
    };
    let mut places = name.match_indices(" ·").map(|(at, _)| at);
    let end = places.find(|at| added(&name[*at..]));
    end.map_or(name, |at| &name[..at])
}

/// Whether two texts can be the same one, cut at different places.
pub(crate) fn agree(a: &str, b: &str) -> bool {
    // Namesakes with their places are told apart by them.
    let one_with_place = (bare(a) == a) != (bare(b) == b);
    alike(a, b) || (one_with_place && alike(bare(a), bare(b)))
}

fn alike(a: &str, b: &str) -> bool {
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
    /// Where the terminal is open to the eye and the finger: the pane that
    /// takes the keys.
    pub(crate) terminal: Option<Rect>,
    /// Its lines from top to bottom.
    pub(crate) lines: Vec<Words>,
    /// The lines of every pane drawn, from left to right.
    pub(crate) pages: Vec<Vec<Words>>,
    /// Its words that stand on another ground than the rest: a selection.
    pub(crate) marked: Vec<Words>,
}

/// "Pane 2" on the frame of a pane, for those not renamed.
fn pane_name(text: &str) -> bool {
    let number = text.trim().strip_prefix("Pane ");
    number.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The panes of a split tab, and whether each takes the keys: the frame of
/// that one is coloured, and so is its name. None for a terminal alone.
fn frames(words: &[Words], terminal: Rect) -> Vec<(Rect, bool)> {
    let names: Vec<&Words> = words.iter().filter(|w| pane_name(&w.text)).collect();
    if names.len() < 2 {
        return Vec::new();
    }
    let frame = |name: &&Words| {
        let (x, y) = (name.at.x, name.at.y);
        // The names stand at the left end of the upper edge of their frames.
        let beside = names.iter().filter(|o| o.at.x > x + 60.0).map(|o| o.at.x);
        let below = names.iter().filter(|o| o.at.y > y + 60.0);
        let below = below.filter(|o| (o.at.x - x).abs() < 60.0).map(|o| o.at.y);
        let edge = name.size * 1.5;
        let right = beside.fold(terminal.right() + edge, f32::min) - edge;
        let bottom = below.fold(terminal.bottom(), f32::min);
        let left = (x - edge).max(terminal.x);
        let top = name.at.bottom();
        let at = Rect::new(left, top, right - left, bottom - top);
        (at, name.tint.is_some())
    };
    let mut frames: Vec<(Rect, bool)> = names.iter().map(frame).collect();
    frames.sort_by(|a, b| {
        (a.0.x, a.0.y)
            .partial_cmp(&(b.0.x, b.0.y))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    frames
}

/// The words of the terminal on another ground than most of its rows: in a
/// low one a long marked row holds more than the others together.
fn marked(words: &[Words]) -> Vec<Words> {
    let near = |a: f32, b: f32| (a - b).abs() < 0.02;
    let rows = |ground: f32| {
        let same = words.iter().filter(|w| near(w.ground, ground));
        let rows: std::collections::BTreeSet<i32> = same
            .map(|w| (w.at.centre().1 / w.size.max(1.0)) as i32)
            .collect();
        rows.len()
    };
    let usual = words
        .iter()
        .map(|w| (w.ground, rows(w.ground)))
        .max_by_key(|(_, rows)| *rows);
    let Some((usual, _)) = usual else {
        return Vec::new();
    };
    let mut marked: Vec<Words> = words.to_vec();
    marked.retain(|w| !near(w.ground, usual));
    in_reading_order(&mut marked);
    marked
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
        letters.clone().count() > 2 && letters.clone().all(char::is_uppercase)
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
                    whole: seen.visible > 0.95,
                })
            })
            .collect();
        let terminal = look
            .controls
            .iter()
            .find(|c| knows::does(&c.name).0 == Does::Terminal)
            .map(|c| rect(&c.at));
        let mut controls: Vec<(Rect, &str, Does, (bool, bool))> = look
            .controls
            .iter()
            .map(|c| {
                let does = knows::does(&c.name).0;
                (rect(&c.at), c.name.as_str(), does, (c.begins, c.ends))
            })
            .filter(|(at, _, does, _)| *does != Does::Terminal && at.w > 8.0 && at.h > 8.0)
            // What lies behind the open terminal takes presses for the app's
            // own use; to the eye it is the window.
            .filter(|(at, ..)| !terminal.is_some_and(|terminal| holds(at, &terminal)))
            .collect();
        // Small controls first: words belong to the innermost one.
        controls.sort_by(|a, b| (a.0.w * a.0.h).total_cmp(&(b.0.w * b.0.h)));
        let mut things: Vec<Thing> = Vec::with_capacity(controls.len());
        for (index, (at, name, does, (begins, ends))) in controls.iter().enumerate() {
            // Two parts with one effect (a row and the name on it) are one.
            let over: Vec<Rect> = controls[..index]
                .iter()
                .filter(|(_, _, does, _)| *does != Does::Part)
                .filter(|(inner, other, ..)| holds(at, inner) && !knows::same_effect(other, name))
                .map(|(inner, ..)| *inner)
                .collect();
            let on = |w: &Words| {
                let centre = w.at.centre();
                at.holds(centre) && !over.iter().any(|o| o.holds(centre))
            };
            let mut mine: Vec<Words> = words.iter().filter(|w| on(w)).cloned().collect();
            in_reading_order(&mut mine);
            let mine = rejoin(mine);
            let mut state = mine.iter().find_map(|w| knows::state_word(&w.text));
            // A card answered a moment ago can keep its place and say "Sent".
            let sent = |w: &Words| matches!(last_word(&w.text), Some("Sent" | "Sending…"));
            let out = |w: &Words| sent(w) || w.text.trim_end().ends_with("asked alone");
            if *does == Does::Member && !mine.iter().any(out) {
                state = Some(State::Waiting);
            }
            if *does == Does::Next || (*does == Does::Card && !mine.iter().any(sent)) {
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
                begins: *begins,
                ends: *ends,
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
        let frames = terminal.map_or(Vec::new(), |at| frames(&inside, at));
        let page = |at: Rect| {
            let on = inside.iter().filter(|w| at.holds(w.at.centre()));
            on.cloned().collect::<Vec<Words>>()
        };
        let keys = frames.iter().position(|(_, keys)| *keys).unwrap_or(0);
        let shown = frames.get(keys).map(|(at, _)| *at).or(terminal);
        let words = shown.map_or(Vec::new(), page);
        // The terminal is a control as well: a tap gives it the keyboard.
        things.extend(shown.map(|at| Thing {
            name: "terminal-input".into(),
            does: Does::Terminal,
            at,
            begins: true,
            ends: true,
            aim: at,
            words: Vec::new(),
            state: None,
        }));
        let marked = marked(&words);
        let lines = lines(words);
        let mut pages: Vec<Vec<Words>> = frames
            .iter()
            .map(|(at, _)| self::lines(page(*at)))
            .collect();
        if pages.is_empty() {
            pages.push(lines.clone());
        }
        Self {
            things,
            loose,
            terminal: shown,
            lines,
            pages,
            marked,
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

    /// The terminal shows another page than `before`: most of its lines are
    /// gone. A clock or a spinner that goes on is no new page.
    pub(crate) fn turned(&self, before: &Self) -> bool {
        if self.terminal.is_none() || self.lines.is_empty() {
            return false;
        }
        let now: Vec<String> = self.lines.iter().map(|l| plain(&l.text)).collect();
        let stayed = |l: &&Words| now.contains(&plain(&l.text));
        let old = before.lines.len();
        old == 0 || before.lines.iter().filter(stayed).count() * 2 < old
    }

    /// The farthest any row of the lists has moved since this look.
    pub(crate) fn list_moved(&self, now: &Self) -> f32 {
        now.things
            .iter()
            .filter(|t| {
                matches!(
                    t.does,
                    Does::Agent | Does::Card | Does::Space | Does::Fold | Does::MenuItem
                )
            })
            .filter_map(|t| Some((t.at.bottom() - self.find(&t.name)?.at.bottom()).abs()))
            .fold(0.0, f32::max)
    }

    /// How far the terminal's page has moved since this look: by the line
    /// with the most words that both show.
    pub(crate) fn page_moved(&self, now: &Self) -> f32 {
        let same = |line: &Words| {
            let text = plain(&line.text);
            let alike = |l: &&Words| plain(&l.text) == text;
            let mut there = self.lines.iter().filter(alike);
            let (first, more) = (there.next()?, there.next());
            more.is_none()
                .then(|| (text.len(), (first.at.y - line.at.y).abs()))
        };
        let longest = now
            .lines
            .iter()
            .filter_map(same)
            .max_by_key(|(len, _)| *len);
        longest.map_or(0.0, |(_, way)| way)
    }

    /// How many panes are drawn beside or below each other.
    pub(crate) fn panes(&self) -> usize {
        self.pages.len()
    }

    /// The screen says that the tab has more panes than are drawn.
    pub(crate) fn hides_panes(&self) -> bool {
        let says = |text: &str| {
            let numbers = text.trim().strip_prefix("Pane ")?.split_once(" of ");
            numbers.map(|(_, of)| of.trim() != "1")
        };
        self.panes() == 1 && self.loose.iter().any(|w| says(&w.text) == Some(true))
    }

    /// Whether the list begins with the hosts, when it shows its rows.
    pub(crate) fn hosts_first(&self) -> Option<bool> {
        self.things.iter().find_map(|t| match t.does {
            Does::Host | Does::Space => Some(true),
            Does::Fold if t.name.starts_with("sidebar-hosts-line") => Some(true),
            Does::Agent | Does::Fold => Some(false),
            _ => None,
        })
    }

    /// "space · host" of a space in the list: two hosts may have spaces of
    /// one name, and the name of the host stands above them.
    pub(crate) fn place_of(&self, space: &Thing) -> String {
        let above = |t: &&Thing| t.at.y < space.at.y && t.at.x < space.at.right();
        let hosts = self.doing(Does::Host).filter(above);
        let host = hosts.max_by(|a, b| a.at.y.total_cmp(&b.at.y));
        format!("{} · {}", space.label(), host.map_or("", Thing::label))
    }

    /// Every word on the screen, to tell whether anything appeared.
    pub(crate) fn all_words(&self) -> String {
        let on_things = self.things.iter().flat_map(|t| &t.words);
        join(self.lines.iter().chain(&self.loose).chain(on_things))
    }

    /// The list of all agents: cards may stand in it, or somewhere else.
    pub(crate) fn whole_list(&self) -> Option<Rect> {
        self.list_of(&[Does::Agent, Does::Space, Does::Host, Does::Fold, Does::Card])
    }

    /// The list that holds things of the first of these kinds in sight. One
    /// host alone, above its spaces, does not say how wide its list is.
    pub(crate) fn list_of(&self, kinds: &[Does]) -> Option<Rect> {
        const ROWS: [Does; 6] = [
            Does::Card,
            Does::Agent,
            Does::Space,
            Does::Host,
            Does::Fold,
            Does::AnswerCard,
        ];
        kinds.iter().find_map(|does| {
            let rows = self.doing(*does).map(|t| t.at);
            let widest = rows.max_by(|a, b| a.w.total_cmp(&b.w))?;
            let inside = |t: &&Thing| {
                let (left, right) = (widest.x - 2.0, widest.right() + 2.0);
                ROWS.contains(&t.does) && t.at.x >= left && t.at.right() <= right
            };
            let all = || self.things.iter().filter(inside).map(|t| t.at);
            let top = all().map(|r| r.y).fold(f32::MAX, f32::min);
            let bottom = all().map(|r| r.bottom()).fold(0.0, f32::max);
            let height = bottom - top;
            (height > 80.0).then(|| Rect::new(widest.x, top, widest.w, height))
        })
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

fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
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
                last.whole &= next.whole;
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
                line.whole &= next.whole;
                line.tint = line.tint.or(next.tint);
                continue;
            }
        }
        lines.push(next);
    }
    lines
}
