//! Every act of the eyes, fingers and hands: it takes the person's time on
//! the app's clock, so that the app goes on meanwhile, and it is written down.
use super::{
    Go, Mind, Stop,
    knows::{self, Does},
    picture::{Picture, Thing, Words},
};
use crate::ux_lab::{
    hands::FRAME,
    person::{self, Colour, Hunt, Keys, Rect, Stroke},
};
use gpui::{Keystroke, Modifiers, Pixels, Point, point, px};

/// The last part of a movement that can no longer be changed.
const BLIND: f64 = 0.25;

/// Points a second at which rows can be read as they pass (4 degrees a second,
/// slow for the following eye), and at which a list seems to stand (a fifth of
/// a degree a second). A touch on a rolling list only stops it. Judgement.
const READABLE: f32 = 150.0;
const STANDING: f32 = 8.0;

/// What a touch came to, as the person saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Touched {
    /// The finger was lifted where it was aimed; the app decides what it hit.
    Down,
    /// The target moved or left before the finger came down, or the finger
    /// gave an answer that stands beside it.
    Gone,
}

fn at((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

impl Mind<'_> {
    // Time

    /// Lets `seconds` of simulated time go by.
    pub(super) fn wait(&mut self, seconds: f64) -> Go {
        self.owed += seconds;
        let frame = FRAME.as_secs_f64();
        while self.owed >= frame {
            self.owed -= frame;
            self.screen.hands.frame();
        }
        if self.now() > self.limit {
            return Err(Stop::Limit);
        }
        Ok(())
    }

    /// An act of `seconds`; a person who is called away then is away after it.
    pub(super) fn spend(&mut self, seconds: f64, what: &'static str, on: impl Into<String>) -> Go {
        let start = self.now();
        let done = self.wait(seconds);
        self.note_since(start, what, on.into());
        done?;
        if let Some(away) = self.person.interruption(seconds) {
            let start = self.now();
            let done = self.wait(away);
            self.note_since(start, "away", String::new());
            done?;
            let back = self.person.resume(away);
            let start = self.now();
            let done = self.wait(back);
            self.note_since(start, "resume", String::new());
            done?;
        }
        Ok(())
    }

    // Eyes

    /// Takes in the screen as it is now. The time it takes belongs to what
    /// the person looks for (`search`, `read`).
    pub(super) fn look(&mut self) -> Go {
        self.pic = self.picture()?;
        if self.habits.hosts_first.is_none() {
            // A list shows its top when it is opened for the first time.
            self.habits.hosts_first = self.pic.hosts_first();
        }
        Ok(())
    }

    fn picture(&mut self) -> Go<Picture> {
        let look = self
            .screen
            .look()
            .map_err(|e| Stop::Failed(e.to_string()))?;
        Ok(Picture::of(
            &look,
            self.person,
            self.screen.device.points_per_mm,
        ))
    }

    /// Finds a thing by eye among those that look like it.
    pub(super) fn search(&mut self, thing: &Thing) -> Go {
        let alike: Vec<&Thing> = self
            .pic
            .things
            .iter()
            .filter(|t| t.does == thing.does)
            .collect();
        let rank = alike.iter().position(|t| t.at == thing.at).unwrap_or(0) + 1;
        let tint = thing.words.iter().find_map(|w| w.tint);
        let colour = match tint {
            Some(tint) => {
                let same = |t: &&&Thing| t.words.iter().any(|w| w.tint == Some(tint));
                match alike.iter().filter(same).count() {
                    0 | 1 => Colour::Unique,
                    more => Colour::Shared(more - 1),
                }
            }
            None => Colour::None,
        };
        let crowding = crowding(&alike);
        let hunt = Hunt {
            rank,
            of: alike.len(),
            colour,
            visits: self.visits(thing),
        };
        let seconds = self.person.search(&hunt) * crowding;
        self.gaze = thing.aim.centre();
        self.spend(seconds, "search", describe(thing))
    }

    /// How often this thing was found at this very place; a thing that moved
    /// starts anew. Fixed controls were learned long before today.
    fn visits(&mut self, thing: &Thing) -> u32 {
        let fixed = !matches!(
            thing.does,
            Does::Agent | Does::Card | Does::AnswerCard | Does::Space
        );
        if fixed {
            return 40;
        }
        // Of cards the next one is looked for, whoever it is.
        let key = match thing.does {
            Does::Card => "card".to_owned(),
            does => format!("{does:?} {}", thing.who()),
        };
        let place = (thing.at.x, thing.at.y);
        let entry = self.places.entry(key).or_insert((place, 0));
        if (entry.0.0 - place.0).hypot(entry.0.1 - place.1) > 8.0 {
            *entry = (place, 0);
        }
        entry.1 += 1;
        entry.1 - 1
    }

    /// Reads words where they stand; what the programs say every time is only
    /// recognised.
    pub(super) fn read(&mut self, words: &[Words], what: &'static str) -> Go {
        let Some(first) = words.first() else {
            return Ok(());
        };
        self.gaze = first.at.centre();
        let start = self.now();
        let lines: Vec<&str> = words.iter().map(|w| w.text.trim()).collect();
        let parted = knows::parted(&lines);
        let ease = words.iter().map(|w| w.ease).fold(1.0, f64::min);
        let mut seconds = 0.0;
        for (known, shown) in &parted.known {
            seconds += self.person.read_as(known, shown, ease);
        }
        for (part, fresh) in words.iter().zip(&parted.fresh) {
            if !fresh.is_empty() {
                seconds += self.person.read(fresh, part.ease);
            }
        }
        let text = super::picture::join(words.iter());
        self.gaze = words.last().map_or(self.gaze, |w| w.at.centre());
        let done = self.wait(seconds);
        // What was only seen takes no time and no step.
        if seconds > 0.0 {
            self.note_since(start, what, text);
        }
        done
    }

    pub(super) fn think(&mut self, about: impl Into<String>) -> Go {
        let seconds = self.person.think();
        self.spend(seconds, "think", about)
    }

    pub(super) fn choose(&mut self, n: usize, about: impl Into<String>) -> Go {
        let seconds = self.person.choose(n);
        self.spend(seconds, "choose", about)
    }

    /// Watches the screen until `seen` holds, at most `patience` seconds, and
    /// then needs the time of a reaction.
    pub(super) fn watch(
        &mut self,
        patience: f64,
        on: impl Into<String>,
        seen: impl Fn(&Picture) -> bool,
    ) -> Go<bool> {
        let start = self.now();
        let mut found = false;
        while self.now() - start < patience {
            self.look()?;
            if seen(&self.pic) {
                found = true;
                break;
            }
            self.wait(0.05)?;
        }
        if found && self.now() > start {
            let seconds = self.person.react();
            self.wait(seconds)?;
            self.look()?;
        }
        self.note_since(start, "wait", on.into());
        Ok(found)
    }

    // Fingers

    /// Counts touches on the glass outside the software keyboard.
    pub(super) fn touched(&mut self, count: usize) {
        self.out.taps += count;
        let now = self.now();
        self.out.touched.extend(std::iter::repeat_n(now, count));
    }

    /// Counts touches on the software keyboard, and keys of a hardware one.
    pub(super) fn typed(&mut self, count: usize) {
        self.out.keys += count;
        let now = self.now();
        self.out.touched.extend(std::iter::repeat_n(now, count));
    }

    /// The hand leaves the hardware keyboard for the glass.
    pub(super) fn to_glass(&mut self) -> Go {
        if std::mem::take(&mut self.on_keys) {
            let seconds = self.person.homing();
            self.spend(seconds, "hand", "to the glass")?;
        }
        Ok(())
    }

    /// Taps a control seen in the last look. The finger travels while the app
    /// goes on; until the last quarter second the person can still see that
    /// the target moved.
    pub(super) fn tap(&mut self, thing: &Thing) -> Go<Touched> {
        self.to_glass()?;
        let alike = self.neighbours(thing);
        let mut thing = thing.clone();
        if self.person.slips(alike.len() + 1, false) {
            let other = self.person.pick(alike.len());
            if let Some(other) = alike.into_iter().nth(other) {
                self.note(
                    "slip",
                    format!("{} for {}", describe(&other), describe(&thing)),
                );
                thing = other;
            }
        }
        if self.stand_still()? {
            let whole = |t: &&Thing| t.at.h > thing.at.h * 0.6 && t.label() == thing.label();
            match self.pic.again(&thing).filter(whole) {
                Some(again) => thing = again.clone(),
                // It went on over the edge of the list.
                None => return Ok(Touched::Gone),
            }
        }
        let start = self.now();
        let points_per_mm = self.screen.device.points_per_mm;
        let (seconds, landing) = self.person.tap(self.finger, thing.aim, points_per_mm);
        let contact = self.person.contact();
        self.gaze = thing.aim.centre();
        self.wait((seconds - contact - BLIND).max(0.0))?;
        let now = self.picture()?;
        let moved = now.again(&thing).is_none_or(|n| {
            let (a, b) = (n.at.centre(), thing.at.centre());
            (a.0 - b.0).hypot(a.1 - b.1) > thing.aim.h.min(thing.aim.w) * 0.3
        });
        if moved && self.person.sees_target_move() {
            self.pic = now;
            self.note_since(start, "stop", describe(&thing));
            self.finger = landing;
            return Ok(Touched::Gone);
        }
        self.wait(BLIND.min((seconds - contact).max(0.0)))?;
        self.finger = landing;
        // The whole window can take presses for the app's own use.
        let hit = self.screen.control_at(at(landing));
        let hit = hit.filter(|hit| hit != "shell-frame");
        self.touched(1);
        self.missed = true;
        match &hit {
            Some(hit) if knows::same_effect(hit, &thing.name) => self.missed = false,
            Some(hit) if knows::does(hit).0 == Does::Part && thing.at.holds(landing) => {
                self.missed = false;
            }
            Some(hit) => {
                self.out.wrong_taps += 1;
                let label = self.pic.find(hit).map(|t| t.label().to_owned());
                self.missed_tap = Some(label.unwrap_or_default());
                self.note("hit another", format!("{hit} for {}", thing.name));
            }
            None => {
                self.out.dead_taps += 1;
                self.note("hit nothing", thing.name.clone());
            }
        }
        self.touch(landing, contact);
        self.note_since(start, "tap", describe(&thing));
        let astray = |hit: &String| {
            let does = knows::does(hit).0;
            does == Does::Other || (does == Does::NewSpace && !knows::same_effect(hit, &thing.name))
        };
        if hit.as_ref().is_some_and(astray) {
            self.leave()?;
        }
        // What opens a card stands close to what answers one.
        let answers = |hit: &String| knows::does(hit).0 == Does::AnswerCard;
        if hit.as_ref().is_some_and(answers)
            && thing.does != Does::AnswerCard
            && self.answered_astray()?
        {
            return Ok(Touched::Gone);
        }
        if self.now() > self.limit {
            return Err(Stop::Limit);
        }
        Ok(Touched::Down)
    }

    /// Closes the page or the sheet that a finger beside its target opened,
    /// such as the settings below the list.
    fn leave(&mut self) -> Go {
        let close = |p: &Picture| {
            let cancel = |t: &&Thing| t.label() == "Cancel";
            let cancel = || p.doing(Does::MenuItem).find(cancel).cloned();
            p.first(Does::Leave).or_else(cancel)
        };
        if self.watch(0.6, "what came", |p| close(p).is_some())?
            && let Some(close) = close(&self.pic)
        {
            let seconds = self.person.react();
            self.spend(seconds, "look", "not what was meant")?;
            self.tap(&close)?;
            self.wait(0.4)?;
            self.look()?;
        }
        Ok(())
    }

    fn touch(&mut self, landing: (f32, f32), contact: f64) {
        let contact = std::time::Duration::from_secs_f64(contact);
        self.screen.hands.tap(at(landing), contact);
    }

    /// Controls beside this one that differ from it by their words only.
    fn neighbours(&self, thing: &Thing) -> Vec<Thing> {
        let (x, y) = thing.at.centre();
        let near = |t: &&Thing| {
            let (a, b) = t.at.centre();
            t.does == thing.does
                && t.name != thing.name
                && ((a - x).abs() < thing.at.w * 0.5 && (b - y).abs() < thing.at.h * 1.6
                    || (b - y).abs() < thing.at.h * 0.5 && (a - x).abs() < thing.at.w * 1.6)
        };
        self.pic.things.iter().filter(near).cloned().collect()
    }

    /// Seconds a tap there is expected to take.
    pub(super) fn reach(&self, target: Rect) -> f64 {
        let homing = if self.on_keys {
            self.person.traits.homing_s
        } else {
            0.0
        };
        let points_per_mm = self.screen.device.points_per_mm;
        homing + self.person.mean_tap(self.finger, target, points_per_mm)
    }

    /// How far to move `list` at once, as a share of it: so that a row cut by
    /// one edge is whole after it, which in a low list is less than usual.
    pub(super) fn page_of(&self, list: Rect) -> f32 {
        const ROWS: [Does; 4] = [Does::Agent, Does::Card, Does::Space, Does::Host];
        let rows = self.pic.things.iter().filter(|t| ROWS.contains(&t.does));
        let rows = rows.filter(|t| list.holds(t.at.centre())).map(|t| t.at.h);
        let tallest = rows.fold(0.0, f32::max);
        (1.0 - 1.2 * tallest / list.h.max(1.0)).clamp(0.4, 0.8)
    }

    /// Scrolls the list in `area` by about `share` of its height; positive
    /// shows what is further down. Returns whether the list moved.
    pub(super) fn flick(&mut self, area: Rect, share: f32) -> Go<bool> {
        self.to_glass()?;
        let start = self.now();
        let points_per_mm = self.screen.device.points_per_mm;
        // The finger goes on moving the list after it left: with a steady
        // flick of 0.2 s the list goes 3.5 times the way of the finger.
        let way = area.h * share / 3.5;
        self.rolls_page = self.pic.terminal == Some(area);
        self.scrolled_back |= self.rolls_page && share < 0.0;
        let zone = Rect::new(
            area.x + area.w * 0.2,
            area.y + area.h * if share > 0.0 { 0.55 } else { 0.2 },
            area.w * 0.6,
            area.h * 0.25,
        );
        let (seconds, from) = self.person.tap(self.finger, zone, points_per_mm);
        self.wait(seconds - self.person.contact())?;
        let before = self.pic.clone();
        let from = (
            from.0.clamp(area.x + 4.0, area.right() - 4.0),
            from.1.clamp(area.y + 4.0, area.bottom() - 4.0),
        );
        let to = (
            from.0,
            (from.1 - way).clamp(4.0, self.screen.device.height - 4.0),
        );
        let swing = self.person.flick();
        let stroke = std::time::Duration::from_secs_f64(0.2);
        self.wait((swing - 0.2).max(0.0))?;
        let hands = &mut self.screen.hands;
        let finger = hands.finger_down(at(from));
        hands.finger_to(finger, at(from), at(to), stroke);
        hands.finger_up(finger, at(to));
        self.finger = to;
        self.out.scrolls += 1;
        self.settle(READABLE)?;
        self.rolling = true;
        let way = if share > 0.0 { "down" } else { "up" };
        self.note_since(start, "scroll", way.into());
        let place = |p: &Picture| -> Vec<(String, i32)> {
            let on = p.things.iter().filter(|t| area.holds(t.at.centre()));
            on.map(|t| (t.name.clone(), t.at.y as i32 / 4)).collect()
        };
        Ok(place(&before) != place(&self.pic))
    }

    /// Waits until what was flicked last stands; whether it still rolled.
    pub(super) fn stand_still(&mut self) -> Go<bool> {
        if !std::mem::take(&mut self.rolling) {
            return Ok(false);
        }
        let start = self.now();
        self.settle(STANDING)?;
        self.note_since(start, "wait", "the list stops".into());
        Ok(true)
    }

    /// Follows a moving list, or the terminal's page when that was flicked,
    /// until it is no faster than `slow` points a second in two looks.
    fn settle(&mut self, slow: f32) -> Go {
        const STEP: f64 = 0.05;
        let mut calm = 0;
        loop {
            let before = self.pic.clone();
            self.wait(STEP)?;
            self.look()?;
            let fastest = if self.rolls_page {
                before.page_moved(&self.pic)
            } else {
                before.list_moved(&self.pic)
            };
            calm = if fastest <= slow * STEP as f32 {
                calm + 1
            } else {
                0
            };
            if calm == 2 {
                return Ok(());
            }
        }
    }

    /// Finds and taps a control until the screen shows that it worked: a tap
    /// beside it, or one the app did not take, is seen by its missing effect.
    pub(super) fn tap_until(
        &mut self,
        on: &'static str,
        find: impl Fn(&Picture) -> Option<Thing>,
        worked: impl Fn(&Picture) -> bool,
    ) -> Go<bool> {
        for _ in 0..4 {
            self.look()?;
            if worked(&self.pic) {
                return Ok(true);
            }
            let Some(control) = find(&self.pic) else {
                return Ok(false);
            };
            self.search(&control)?;
            if self.tap(&control)? == Touched::Gone {
                continue;
            }
            let patience = self.person.patience().max(1.0);
            if self.watch(patience, on, &worked)? {
                return Ok(true);
            }
            self.note("no effect", describe(&control));
        }
        Ok(false)
    }

    // Keys

    /// Which keyboard the hands would use now.
    pub(super) fn keys(&self) -> Keys {
        if self.screen.hands.keyboard.hardware {
            Keys::Hardware
        } else {
            Keys::Glass
        }
    }

    fn window(&self) -> (f32, f32) {
        (self.screen.device.width, self.screen.device.height)
    }

    /// Seconds until a single key could be pressed.
    pub(super) fn key_cost(&self) -> f64 {
        match self.keys() {
            Keys::Hardware => {
                0.25 + if self.on_keys {
                    0.0
                } else {
                    self.person.traits.homing_s
                }
            }
            Keys::Glass => {
                let height = self.screen.hands.keyboard.height;
                let key = self.reach(person::key_rect('1', self.window(), height));
                let up = self.screen.hands.keyboard.is_up();
                let plane = if self.digits || person::has_digits(self.window()) {
                    0.0
                } else {
                    0.4
                };
                key + plane + if up { 0.0 } else { 1.0 }
            }
        }
    }

    /// Makes sure that typed text goes to the terminal: the software keyboard
    /// must be up, and a tap on the terminal brings it.
    pub(super) fn ready_to_type(&mut self) -> Go<bool> {
        if self.keys() == Keys::Hardware {
            if !self.on_keys {
                let seconds = self.person.homing();
                self.spend(seconds, "hand", "to the keyboard")?;
                self.on_keys = true;
            }
            return Ok(true);
        }
        // The keyboard comes by itself after a change of the agent, unless
        // this design keeps it away; whoever has seen that taps at once.
        let start = self.now();
        let mut tapped = 0;
        while !self.screen.hands.keyboard.is_up() {
            let key = self.pic.first(Does::Keyboard);
            let patience = if key.is_some() || !self.habits.keyboard_comes {
                0.0
            } else {
                0.8
            };
            if self.now() - start >= patience {
                if tapped == 3 {
                    break;
                }
                tapped += 1;
                self.look()?;
                let terminal = || self.pic.first(Does::Terminal);
                let Some(target) = key.or_else(terminal) else {
                    return Ok(false);
                };
                // It stays away when the person hid it and opened nothing since.
                self.habits.keyboard_comes &= self.hid_keyboard_at > self.opened_at;
                self.tap(&target)?;
                self.wait(0.4)?;
                continue;
            }
            self.wait(0.05)?;
        }
        if self.now() > start {
            self.note_since(start, "wait", "keyboard".into());
        }
        Ok(self.screen.hands.keyboard.is_up())
    }

    /// Presses one key that is known by heart: a digit or Return.
    pub(super) fn press(&mut self, key: char) -> Go {
        let start = self.now();
        if self.keys() == Keys::Hardware {
            let seconds = self.person.key();
            self.wait(seconds)?;
            self.typed(1);
            self.screen.hands.press(keystroke(key), true);
            self.note_since(start, "key", name(key));
            return Ok(());
        }
        let digit = key.is_ascii_digit();
        if digit && !self.digits && !person::has_digits(self.window()) {
            self.glass_key('#')?;
            self.digits = true;
        }
        let Some(hit) = self.glass_key(key)? else {
            self.out.dead_taps += 1;
            self.note_since(start, "key", format!("nothing for {}", name(key)));
            return Ok(());
        };
        if hit == '\n' {
            self.screen.hands.return_key();
            self.digits = false;
        } else {
            self.screen.hands.insert(&hit.to_string());
        }
        self.note_since(start, "key", name(hit));
        Ok(())
    }

    /// One aimed touch on the software keyboard; the key it hit.
    fn glass_key(&mut self, key: char) -> Go<Option<char>> {
        let (window, height) = (self.window(), self.screen.hands.keyboard.height);
        let target = person::key_rect(key, window, height);
        let points_per_mm = self.screen.device.points_per_mm;
        let (seconds, landing) = self.person.tap(self.finger, target, points_per_mm);
        self.wait(seconds)?;
        self.finger = landing;
        self.gaze = target.centre();
        self.typed(1);
        let beside = key.is_ascii_digit().then_some('1'..='9');
        let hit = std::iter::once(key)
            .chain(beside.into_iter().flatten())
            .find(|k| person::key_rect(*k, window, height).holds(landing));
        Ok(hit)
    }

    /// Sends the line that was typed; a Return that missed its key leaves the
    /// terminal as it was, and the person presses again.
    pub(super) fn send(&mut self) -> Go<bool> {
        for _ in 0..3 {
            self.press('\n')?;
            // The last letters have arrived by now, and nothing of the Return.
            self.look()?;
            // Of a terminal under a keyboard there is nothing to see it by.
            if self.is_low() {
                return Ok(true);
            }
            let before = self.pic.terminal_text();
            let patience = self.person.patience();
            if self.watch(patience, "it is sent", |p| p.terminal_text() != before)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn backspace(&mut self) -> Go {
        let seconds = self.person.key();
        self.wait(seconds)?;
        self.typed(1);
        let hardware = self.keys() == Keys::Hardware;
        self.screen.hands.press(keystroke('\u{8}'), hardware);
        Ok(())
    }

    /// Types `text` where the typing goes now. Whoever sees after some keys
    /// that nothing appears taps the terminal and begins again.
    pub(super) fn type_text(&mut self, text: &str) -> Go {
        self.look()?;
        let before = self.pic.all_words();
        let before = (!self.is_low()).then_some(before);
        if self.type_from(text, before.as_deref())? {
            return Ok(());
        }
        let seconds = self.person.react();
        self.spend(seconds, "look", "nothing appears")?;
        if let Some(terminal) = self.pic.first(Does::Terminal) {
            self.tap(&terminal)?;
            self.wait(0.3)?;
        }
        self.ready_to_type()?;
        self.type_from(text, None)?;
        Ok(())
    }

    /// Whether the text went on the screen, as far as it was looked at.
    fn type_from(&mut self, text: &str, before: Option<&str>) -> Go<bool> {
        /// Keys after which the eyes go to the text.
        const SEEN: usize = 6;
        let start = self.now();
        let (keys, digits) = (self.keys(), person::has_digits(self.window()));
        for (count, press) in self
            .person
            .type_text(text, keys, digits)
            .into_iter()
            .enumerate()
        {
            self.wait(press.seconds)?;
            self.typed(press.touches);
            let hands = &mut self.screen.hands;
            match press.stroke {
                Stroke::Insert(text) if keys == Keys::Hardware && text.is_ascii() => {
                    if let Some(key) = text.chars().next() {
                        hands.press(keystroke(key), true);
                    }
                }
                Stroke::Insert(text) | Stroke::Commit(text) => {
                    hands.insert(&text);
                }
                Stroke::Mark(text) => {
                    hands.mark(&text);
                }
                Stroke::Backspace => {
                    hands.press(keystroke('\u{8}'), keys == Keys::Hardware);
                }
            }
            if count == SEEN
                && let Some(before) = before
            {
                self.look()?;
                // The host's echo takes a moment.
                let appears = |p: &Picture| p.all_words() != before;
                if !appears(&self.pic) && !self.watch(0.8, "the text", appears)? {
                    self.note_since(start, "type", text.into());
                    return Ok(false);
                }
            }
        }
        self.finger = (self.window().0 * 0.5, self.window().1 * 0.85);
        self.note_since(start, "type", text.into());
        Ok(true)
    }
}

/// How much longer the eye needs in rows that stand close: none when a row is
/// 1.4 times its print or higher, half as long again at 0.93 (judgement).
pub(super) fn crowding(rows: &[&Thing]) -> f64 {
    let first = |t: &&Thing| t.words.first().map(|w| (w.at.centre().1, w.size));
    let mut at: Vec<(f32, f32)> = rows.iter().filter_map(first).collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let tight = at.windows(2).map(|pair| {
        let pitch = (pair[1].0 - pair[0].0).max(1.0);
        // Neighbours on one line do not crowd each other.
        if pitch < 4.0 {
            1.0
        } else {
            pair[1].1 * 1.4 / pitch
        }
    });
    f64::from(tight.fold(1.0, f32::max).min(2.0))
}

fn name(key: char) -> String {
    if key == '\n' {
        "return".into()
    } else {
        key.to_string()
    }
}

fn keystroke(key: char) -> Keystroke {
    let (name, text) = match key {
        '\n' => ("enter".to_owned(), None),
        '\u{8}' => ("backspace".to_owned(), None),
        ' ' => ("space".to_owned(), Some(" ".to_owned())),
        _ => (key.to_lowercase().collect(), Some(key.to_string())),
    };
    Keystroke {
        modifiers: Modifiers {
            shift: key.is_uppercase(),
            ..Modifiers::default()
        },
        key: name,
        key_char: text,
    }
}

pub(super) fn describe(thing: &Thing) -> String {
    let label = thing.label();
    if label.is_empty() {
        thing.name.clone()
    } else {
        format!("{:?} {label}", thing.does)
    }
}
