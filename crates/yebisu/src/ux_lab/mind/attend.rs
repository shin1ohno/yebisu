//! Noticing: the eyes are on something else when an agent begins to wait.
//! What the person learns of it depends on what the change looks like
//! (`Person::notices`) and on looking the app over now and then.
use super::{
    Go, Mind,
    knows::{self, Does},
    picture::{Picture, THIN, Thing, Who, Words},
    question,
};
use crate::ux_lab::{
    goal::State,
    person::{Change, Colour, Hunt, Rect},
};
use std::collections::HashMap;

/// What the ears caught, among the cues.
const SOUND: &str = "a sound";
/// How often the person takes in what changed at the edge of sight.
const TICK: f64 = 0.25;
/// A page that gets this much lower at once carries its lines away from the
/// eyes that read them, points.
const PUSHED: f32 = 20.0;
/// An answered agent may look unanswered this long: the host reports each
/// second, and a practised user knows it.
pub(super) const STALE: f64 = 3.0;

/// Something on the screen that says that somebody waits.
#[derive(Clone, Debug)]
pub(super) struct Cue {
    /// What it says and where it belongs, to know it again.
    pub(super) key: String,
    pub(super) who: Option<Who>,
    at: Rect,
    contrast: f32,
    coloured: bool,
}

fn cue(key: String, who: Option<Who>, words: &Words, at: Rect) -> Cue {
    Cue {
        key,
        who,
        at,
        contrast: words.contrast,
        coloured: words.tint.is_some(),
    }
}

/// The words on a thing that call loudest.
fn loudest(thing: &Thing) -> Option<&Words> {
    let calling =
        |w: &&Words| knows::state_word(&w.text) == Some(State::Waiting) || knows::calls(&w.text);
    let loud = |w: &&Words| (w.filled, w.tint.is_some(), (w.at.w * w.at.h) as i32);
    let calls = thing.words.iter().filter(calling).max_by_key(loud);
    calls.or_else(|| thing.words.iter().max_by_key(loud))
}

/// The whole badge when the words stand on one.
fn filled(words: &Words) -> Rect {
    let around = if words.filled { words.size * 0.5 } else { 0.0 };
    Rect::new(
        words.at.x - around,
        words.at.y - around,
        words.at.w + 2.0 * around,
        words.at.h + 2.0 * around,
    )
}

/// The whole control when all its words stand on the same colour.
fn bar(thing: &Thing, words: &Words) -> Rect {
    if thing.words.iter().all(|w| w.filled) {
        thing.at
    } else {
        filled(words)
    }
}

fn number(text: &str) -> Option<usize> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

impl Mind<'_> {
    /// Whether the person answered this one moments ago and takes what the
    /// screen still says for old.
    pub(super) fn just_handled(&self, who: &Who) -> bool {
        let now = self.now();
        self.handled
            .iter()
            .any(|h| h.who.is(who) && now - h.at < STALE)
    }

    /// How many were answered so lately that a count may still hold them.
    fn recent(&self) -> usize {
        let now = self.now();
        self.handled.iter().filter(|h| now - h.at < STALE).count()
    }

    /// Everything on the screen that says that somebody waits, without those
    /// just answered.
    pub(super) fn cues(&self, pic: &Picture) -> Vec<Cue> {
        let recent = self.recent();
        let old_count = |text: &str| number(text).is_some_and(|n| n <= recent);
        let mut cues = Vec::new();
        for thing in &pic.things {
            let Some(words) = loudest(thing) else {
                continue;
            };
            match thing.does {
                Does::Agent | Does::Card | Does::Space => {
                    let calls = thing.asks() || thing.words.iter().any(|w| knows::calls(&w.text));
                    let who = thing.who();
                    if !calls || self.just_handled(&who) {
                        continue;
                    }
                    let at = if thing.does == Does::Card {
                        thing.at
                    } else {
                        filled(words)
                    };
                    cues.push(cue(format!("{:?} {who}", thing.does), Some(who), words, at));
                }
                Does::Next | Does::ShowWaiting | Does::List | Does::Tab | Does::Fold => {
                    let text = thing.text();
                    let counts =
                        thing.does == Does::ShowWaiting && number(&text).is_some_and(|n| n > 0);
                    let calls = counts || thing.words.iter().any(|w| knows::calls(&w.text));
                    if !calls || old_count(&text) {
                        continue;
                    }
                    let at = if words.filled {
                        bar(thing, words)
                    } else {
                        words.at
                    };
                    cues.push(cue(format!("{:?} {text}", thing.does), None, words, at));
                }
                _ => {}
            }
        }
        for words in &pic.loose {
            if knows::calls(&words.text) && !old_count(&words.text) {
                cues.push(cue(words.text.clone(), None, words, words.at));
            }
        }
        cues
    }

    fn change(&self, cue: &Cue, moving: bool) -> Change {
        let points_per_mm = self.screen.device.points_per_mm;
        Change {
            width: f64::from(cue.at.w / points_per_mm),
            height: f64::from(cue.at.h / points_per_mm),
            contrast: f64::from(cue.contrast),
            coloured: cue.coloured,
            degrees: self
                .person
                .degrees(self.gaze, cue.at.centre(), points_per_mm),
            moving,
            others: 0,
        }
    }

    /// What appeared in one moment, as the edge of sight takes it: as large as
    /// the largest part, coloured when any part is; and its loudest part.
    fn event(&self, fresh: &[(Cue, bool)]) -> Option<(Change, String)> {
        let changes = fresh
            .iter()
            .map(|(cue, moving)| (self.change(cue, *moving), &cue.key));
        let changes: Vec<(Change, &String)> = changes.collect();
        let missed = |c: &Change| self.person.chance_missed(c);
        let (loudest, key) = changes
            .iter()
            .min_by(|a, b| missed(&a.0).total_cmp(&missed(&b.0)))?;
        let mut whole = *loudest;
        for (part, _) in &changes {
            if part.width * part.height > whole.width * whole.height {
                (whole.width, whole.height) = (part.width, part.height);
            }
            whole.coloured |= part.coloured;
            whole.contrast = whole.contrast.max(part.contrast);
            whole.degrees = whole.degrees.min(part.degrees);
        }
        Some((whole, (*key).clone()))
    }

    /// Reads on until the person knows that somebody waits: because a change
    /// caught the eye, because it happened where the eyes were, or because
    /// the person looked the app over.
    pub(super) fn attend(&mut self, reading: Option<&str>) -> Go {
        if reading.is_some() {
            self.make_room()?;
        }
        let mut start = self.now();
        self.look()?;
        // Nothing to read: the person looks for it.
        if reading.is_none() && self.look_over(true)? {
            self.takes_note(0.0);
            return Ok(());
        }
        let mut known: HashMap<String, Seen> = HashMap::new();
        let mut caught: Option<(f64, String)> = None;
        let mut check = self.now() + self.next_check(reading);
        let mut checks = 0;
        let mut lost_place = f64::NEG_INFINITY;
        loop {
            self.move_gaze(self.now() - start);
            self.wait(TICK)?;
            let page = self.pic.terminal.map(|at| at.h);
            self.look()?;
            let now = self.now();
            // Something lay down over the text being read, or pushed it away.
            let lost = match (page, self.pic.terminal) {
                (Some(before), Some(at)) => (before - at.h).abs() > PUSHED,
                (_, None) => reading.is_some(),
                _ => false,
            };
            if lost {
                lost_place = now;
            }
            let mut fresh: Vec<(Cue, bool)> = Vec::new();
            let cues = self.cues(&self.pic);
            for cue in cues {
                let seen = known.entry(cue.key.clone()).or_insert(Seen {
                    first: now,
                    at: cue.at,
                    changes: 0,
                    told: false,
                    told_moving: false,
                });
                let moved = seen.at != cue.at;
                seen.changes = if moved { seen.changes + 1 } else { 0 };
                seen.at = cue.at;
                let moving = seen.changes >= 3;
                if !seen.told || (moving && !seen.told_moving) {
                    seen.told = true;
                    seen.told_moving |= moving;
                    fresh.push((cue, moving));
                }
            }
            // Several cues of one moment are one event.
            if let Some((change, key)) = self.event(&fresh) {
                match self.person.notices(&change) {
                    Some(delay) if caught.as_ref().is_none_or(|(at, _)| now + delay < *at) => {
                        caught = Some((now + delay, key));
                    }
                    Some(_) => {}
                    None => self.note("missed", key),
                }
            }
            if let Some(delay) = self.hears() {
                known.entry(SOUND.into()).or_insert(Seen::first(now));
                if caught.as_ref().is_none_or(|(at, _)| now + delay < *at) {
                    caught = Some((now + delay, SOUND.into()));
                }
            }
            // The question came up in the very text being read.
            let asked = question::asked(&self.pic.lines).is_some() && !self.shown_is_handled();
            if asked || (now - lost_place < 2.0 && !known.is_empty()) {
                let seconds = self.person.react();
                self.wait(seconds)?;
                let key = known.keys().next().cloned().unwrap_or("terminal".into());
                return self.noticed(start, now, &known, key, reading);
            }
            if caught.as_ref().is_some_and(|(at, _)| *at <= now) {
                let key = caught.take().map(|(_, key)| key).unwrap_or_default();
                return self.noticed(start, now, &known, key, reading);
            }
            if now >= check {
                self.note_since(start, "read", reading.unwrap_or_default().into());
                checks += 1;
                if self.look_over(checks % 3 == 2)? {
                    let key = self.cues(&self.pic).first().map(|c| c.key.clone());
                    let now = self.now();
                    return self.noticed(now, now, &known, key.unwrap_or_default(), None);
                }
                check = self.now() + self.next_check(reading);
                start = self.now();
            }
        }
    }

    fn next_check(&mut self, reading: Option<&str>) -> f64 {
        // Without anything else to do the eyes stay on the app.
        if reading.is_some() {
            self.person.until_check()
        } else {
            1.0
        }
    }

    /// The eyes go down the page they read.
    fn move_gaze(&mut self, reading_for: f64) {
        let (width, height) = (self.screen.device.width, self.screen.device.height);
        let page = self.pic.terminal.unwrap_or(Rect::new(
            width * 0.3,
            height * 0.1,
            width * 0.6,
            height * 0.5,
        ));
        let part = (reading_for / 40.0).fract() as f32;
        self.gaze = (page.x + page.w * 0.3, page.y + page.h * (0.1 + 0.8 * part));
    }

    fn noticed(
        &mut self,
        start: f64,
        now: f64,
        known: &HashMap<String, Seen>,
        key: String,
        reading: Option<&str>,
    ) -> Go {
        if let Some(reading) = reading {
            self.note_since(start, "read", reading.into());
        }
        let first = known.get(&key).map_or(now, |seen| seen.first);
        self.takes_note(self.now() - first);
        if key == SOUND && !self.remembers_waiting() {
            self.one_more(self.now() - first);
        }
        Ok(())
    }

    /// Whether the app called since the last time, and in how many seconds the
    /// person turns to it. Only a request calls; what else sounds, such as the
    /// tone of a finished agent, is known and left alone.
    fn hears(&mut self) -> Option<f64> {
        let calls = |sound: &&'static str| sound.contains("request");
        let called = crate::ux_lab::take_sounds().iter().any(calls);
        called.then(|| self.person.hears()).flatten()
    }

    /// Between two acts: a call tells that one more waits than is known.
    pub(super) fn listen(&mut self) {
        let known = self.waiting.len();
        if self.hears().is_some() && self.heard_of == known {
            self.one_more(0.0);
        }
        self.heard_of = self.waiting.len();
    }

    /// Somebody waits; who it is has not been seen yet.
    fn one_more(&mut self, after: f64) {
        self.out.noticed.push(after);
        self.note("notice", "one more".into());
        self.waiting.push((Who::default(), true));
    }

    /// The software keyboard lies over half of the app: most people who want
    /// to read for a while, or to go through a list, put it away first.
    pub(super) fn make_room(&mut self) -> Go {
        if self.person.hides_keyboard && self.screen.hands.keyboard.is_up() {
            self.hide_keyboard()?;
        }
        Ok(())
    }

    /// The eyes are on the app now: whoever is seen to wait is known from here
    /// on. `after` is how long the news had been on the screen. A count tells
    /// that others wait whose names are not in sight.
    pub(super) fn takes_note(&mut self, after: f64) {
        let asks: Vec<(Does, Who)> = self
            .pic
            .things
            .iter()
            .filter(|t| matches!(t.does, Does::Agent | Does::Card | Does::Space | Does::Next))
            .filter(|t| t.asks() || t.words.iter().any(|w| knows::calls(&w.text)))
            .map(|t| (t.does, t.who()))
            .filter(|(_, who)| !who.name.is_empty() && !self.just_handled(who))
            .collect();
        // Two rows of one list are two agents, even if their names were cut
        // alike; a row and a card can be one.
        let mut met: Vec<(Does, usize)> = Vec::new();
        for (does, who) in asks {
            let waits = |(at, (known, open)): (usize, &(Who, bool))| {
                (*open && known.is(&who) && !met.contains(&(does, at))).then_some(at)
            };
            if let Some(at) = self.waiting.iter().enumerate().find_map(waits) {
                met.push((does, at));
                continue;
            }
            // One of those known by their count or by a sound gets a name.
            let unnamed = |(w, open): &(Who, bool)| *open && w.name.is_empty();
            if let Some(at) = self.waiting.iter().position(unnamed) {
                self.waiting[at].0 = who;
                met.push((does, at));
                continue;
            }
            self.out.noticed.push(after);
            self.note("notice", who.to_string());
            met.push((does, self.waiting.len()));
            self.waiting.push((who, true));
        }
        let told = |w: &Words| knows::calls(&w.text).then(|| number(&w.text)).flatten();
        let words = self.pic.things.iter().filter(|t| t.does != Does::Card);
        let all = words.flat_map(|t| t.words.iter()).chain(&self.pic.loose);
        let count = all.filter_map(told).max().unwrap_or(0);
        // The count may still hold those answered a moment ago.
        let count = count.saturating_sub(self.recent());
        while self.waiting.iter().filter(|(_, open)| *open).count() < count {
            self.one_more(after);
        }
    }

    /// Somebody is known to wait still, in sight or not.
    pub(super) fn remembers_waiting(&self) -> bool {
        self.waiting.iter().any(|(_, open)| *open)
    }

    /// Looks the app over for somebody who waits. `thorough` goes through the
    /// whole list, further down and up again.
    fn look_over(&mut self, thorough: bool) -> Go<bool> {
        let seconds = self.person.glance();
        self.spend(seconds, "look", "over the app")?;
        self.look()?;
        if self.find_cue()? {
            return Ok(true);
        }
        if !thorough {
            return Ok(false);
        }
        let mut away = false;
        while let Some(list) = self.list() {
            let page = self.page_of(list);
            if self.past_waiting() || !self.flick(list, page)? {
                break;
            }
            away = true;
            if self.find_cue()? {
                return Ok(true);
            }
        }
        // Back to the top, where some designs show who waits; the eyes follow
        // the list on its way.
        for _ in 0..6 {
            let Some(list) = self.list().filter(|_| away) else {
                break;
            };
            away = self.flick(list, -2.5)?;
            if !self.cues(&self.pic).is_empty() && self.find_cue()? {
                return Ok(true);
            }
        }
        // Twice through the whole list for nothing: it does not say who waits.
        self.scans += 1;
        if self.scans < 2 {
            return Ok(false);
        }
        self.patrol()
    }

    /// The list of agents puts those that wait first, and a daily user knows
    /// it: once a row is in sight that does not wait, none does.
    pub(super) fn past_waiting(&self) -> bool {
        let whole = |t: &&Thing| t.aim.h > THIN && !t.asks() && !self.just_handled(&t.who());
        self.pic.doing(Does::Agent).any(|t| whole(&t))
    }

    /// Rows with a coloured word: the eye must tell them from a waiting one.
    pub(super) fn tinted_rows(&self) -> usize {
        let rows = self
            .pic
            .things
            .iter()
            .filter(|t| matches!(t.does, Does::Agent | Does::Card | Does::Space));
        rows.filter(|t| t.words.iter().any(|w| w.tint.is_some()))
            .count()
    }

    /// One look over what is on the screen now.
    fn find_cue(&mut self) -> Go<bool> {
        let rows = self
            .pic
            .things
            .iter()
            .filter(|t| matches!(t.does, Does::Agent | Does::Card | Does::Space))
            .count();
        let cues = self.cues(&self.pic);
        let Some(first) = cues.first() else {
            let seconds = self.person.no_mark(rows, self.tinted_rows());
            self.spend(seconds, "look", "nobody waits here")?;
            return Ok(false);
        };
        let colour = if first.coloured {
            Colour::Unique
        } else {
            Colour::None
        };
        let hunt = Hunt {
            rank: 1,
            of: rows.max(1),
            colour,
            visits: 0,
        };
        let seconds = self.person.search(&hunt);
        self.gaze = first.at.centre();
        let key = first.key.clone();
        self.spend(seconds, "search", key)?;
        Ok(true)
    }

    /// No list says who waits: the person opens agent after agent and looks
    /// at their terminals.
    fn patrol(&mut self) -> Go<bool> {
        for _ in 0..4 {
            self.look()?;
            let next = self
                .pic
                .doing(Does::Agent)
                .find(|t| {
                    t.state != Some(State::Working)
                        && !self.visited.contains(&t.who().to_string())
                        && t.aim.h > 16.0
                })
                .cloned();
            let Some(next) = next else {
                self.visited.clear();
                return Ok(false);
            };
            self.visited.insert(next.who().to_string());
            self.open(&next)?;
            if question::asked(&self.pic.lines).is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The list that shows who waits, as far as it is visible.
    pub(super) fn list(&self) -> Option<Rect> {
        self.list_of(&[Does::Card, Does::Agent, Does::Space, Does::Host, Does::Fold])
    }

    /// The list of all agents: cards may stand in it, or somewhere else.
    pub(super) fn whole_list(&self) -> Option<Rect> {
        self.list_of(&[Does::Agent, Does::Space, Does::Host, Does::Fold, Does::Card])
    }

    /// The list that holds things of the first of these kinds in sight.
    fn list_of(&self, kinds: &[Does]) -> Option<Rect> {
        let rows = |does: &Does| self.pic.doing(*does).map(|t| t.at).collect::<Vec<_>>();
        let found = kinds.iter().map(rows).find(|rows| !rows.is_empty())?;
        let widest = found.iter().copied().max_by(|a, b| a.w.total_cmp(&b.w))?;
        let mut area = Rect::new(widest.x, f32::MAX, widest.w, 0.0);
        let inside = |t: &&Thing| t.at.x >= area.x - 2.0 && t.at.right() <= area.right() + 2.0;
        let all: Vec<Rect> = self
            .pic
            .things
            .iter()
            .filter(|t| {
                matches!(
                    t.does,
                    Does::Card
                        | Does::Agent
                        | Does::Space
                        | Does::Host
                        | Does::Fold
                        | Does::AnswerCard
                )
            })
            .filter(inside)
            .map(|t| t.at)
            .collect();
        let top = all.iter().map(|r| r.y).fold(f32::MAX, f32::min);
        let bottom = all.iter().map(Rect::bottom).fold(0.0, f32::max);
        area.y = top;
        area.h = bottom - top;
        (area.h > 80.0).then_some(area)
    }
}

impl Seen {
    /// Something without a place on the screen.
    fn first(now: f64) -> Self {
        Self {
            first: now,
            at: Rect::default(),
            changes: 0,
            told: true,
            told_moving: true,
        }
    }
}

/// What the edge of sight knows of a cue.
struct Seen {
    /// When it was first drawn while the person read on.
    first: f64,
    at: Rect,
    /// Looks in a row in which it moved.
    changes: usize,
    told: bool,
    told_moving: bool,
}
