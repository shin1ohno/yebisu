//! The rarer things: starting an agent, sending a long prompt with a picture,
//! copying a line, opening a link, and two agents side by side.
use super::{
    Go, Mind,
    act::Touched,
    find::Wanted,
    knows::Does,
    picture::{Picture, Thing, Words},
};
use crate::ux_lab::person::Rect;

fn says(thing: &Thing, words: &str) -> bool {
    matches!(thing.does, Does::MenuItem | Does::Edit | Does::Reply)
        && thing.words.first().is_some_and(|w| w.text.trim() == words)
}

impl Mind<'_> {
    /// The control of an open menu, sheet or bar that begins with these words;
    /// its shortcut may stand behind them.
    fn item(&self, words: &str) -> Option<Thing> {
        self.pic.things.iter().find(|t| says(t, words)).cloned()
    }

    /// Waits for a menu item, finds it and taps it.
    fn choose_item(&mut self, words: &str) -> Go<bool> {
        let patience = self.person.patience().max(1.0);
        let there = |p: &Picture| p.things.iter().any(|t| says(t, words));
        self.watch(patience, words, there)?;
        for _ in 0..3 {
            let Some(item) = self.item(words) else {
                return Ok(false);
            };
            self.search(&item)?;
            if self.tap(&item)? == Touched::Down {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn press_control(&mut self, does: Does) -> Go<bool> {
        for _ in 0..3 {
            self.look()?;
            let Some(control) = self.pic.first(does) else {
                return Ok(false);
            };
            self.search(&control)?;
            if self.tap(&control)? == Touched::Down {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Starting

    /// A new space on `host`, and `app` started in it.
    pub(super) fn start(&mut self, host: &str, app: &str) -> Go {
        self.think("a new space")?;
        self.look()?;
        if self.pic.doing(Does::NewSpace).next().is_none() {
            self.press_control(Does::List)?;
            self.wait(0.4)?;
        }
        if !self.press_control(Does::NewSpace)? || !self.choose_item(host)? {
            return Ok(());
        }
        let before = self.pic.terminal_text();
        self.wait(0.2)?;
        if !self.choose_item("Create")? {
            return Ok(());
        }
        let patience = self.person.patience() + 2.0;
        let ready = |p: &Picture| {
            p.terminal.is_some() && !p.lines.is_empty() && p.terminal_text() != before
        };
        if !self.watch(patience, "the new shell", ready)? || !self.ready_to_type()? {
            return Ok(());
        }
        self.type_text(app)?;
        self.press('\n')?;
        let patience = self.person.patience();
        let shell = self.pic.terminal_text();
        self.watch(patience, "it starts", |p| p.terminal_text() != shell)?;
        self.out.belief.done = true;
        Ok(())
    }

    // A long prompt

    pub(super) fn prompt(&mut self, agent: &str, text: &str, picture: bool) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        if picture {
            self.press_control(Does::More)?;
            let patience = self.person.patience();
            let open = |p: &Picture| p.doing(Does::MenuItem).next().is_some();
            self.watch(patience, "menu", open)?;
            let words = ["Paste image", "Paste"]
                .into_iter()
                .find(|words| self.item(words).is_some());
            if let Some(words) = words {
                self.choose_item(words)?;
                let patience = self.person.patience() + 2.0;
                let there = |p: &Picture| p.lines.iter().any(|l| l.text.contains("[Image"));
                self.watch(patience, "the picture", there)?;
            }
        }
        self.think("what to write")?;
        if !self.ready_to_type()? {
            return Ok(());
        }
        self.type_text(text)?;
        self.press('\n')?;
        self.look()?;
        let written = self.pic.terminal_text();
        let patience = self.person.patience();
        self.watch(patience, "it goes to work", |p| {
            p.terminal_text() != written
        })?;
        self.out.belief.done = true;
        Ok(())
    }

    // Lines of the terminal

    /// Finds the terminal's line that holds `marker`, going back in the
    /// output when it is not in sight.
    fn line_with(&mut self, marker: &str) -> Go<Option<Words>> {
        for _ in 0..5 {
            self.look()?;
            let rank = self.pic.lines.iter().position(|l| l.text.contains(marker));
            if let Some(rank) = rank {
                let line = self.pic.lines[rank].clone();
                let below = self.pic.lines.len() - rank;
                let seconds = self.person.absence(below) / 2.26;
                self.gaze = line.at.centre();
                self.spend(seconds, "search", line.text.clone())?;
                return Ok(Some(line));
            }
            let Some(terminal) = self.pic.terminal else {
                return Ok(None);
            };
            let seconds = self.person.absence(self.pic.lines.len());
            self.spend(seconds, "look", "not in sight")?;
            self.flick(terminal, -0.6)?;
        }
        Ok(None)
    }

    /// Touches and holds at `from`, drags to `to`, and lifts.
    fn hold(&mut self, from: Rect, to: Option<Rect>, what: &str) -> Go {
        let start = self.now();
        self.out.taps += 1;
        let points_per_mm = self.screen.device.points_per_mm;
        self.to_glass()?;
        let (seconds, down) = self.person.tap(self.finger, from, points_per_mm);
        self.wait(seconds - self.person.contact())?;
        let held = self.person.long_press(0.5);
        let time = std::time::Duration::from_secs_f64(held);
        let up = to.map(|to| self.person.tap(down, to, points_per_mm).1);
        let at = |(x, y): (f32, f32)| gpui::point(gpui::px(x), gpui::px(y));
        self.screen.hands.hold(at(down), time, up.map(at));
        self.finger = up.unwrap_or(down);
        self.note_since(start, "hold", what.into());
        self.wait(0.05)
    }

    pub(super) fn copy(&mut self, agent: &str, marker: &str) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        for _ in 0..4 {
            let Some(line) = self.line_with(marker)? else {
                return Ok(());
            };
            let end = |x: f32| Rect::new(x, line.at.y, 10.0, line.size * 1.4);
            let (left, right) = (end(line.at.x), end(line.at.right() - 10.0));
            self.hold(left, Some(right), &line.text)?;
            let patience = self.person.patience();
            let bar = |p: &Picture| p.doing(Does::Edit).next().is_some();
            self.watch(patience, "selection", bar)?;
            // The marked text stands on another ground than the rest.
            let ground = |l: &Words| l.ground;
            let usual = self.pic.lines.iter().map(ground).fold(f32::MAX, f32::min);
            let marked: Vec<Words> = self
                .pic
                .lines
                .iter()
                .filter(|l| l.ground > usual + 0.02)
                .cloned()
                .collect();
            let right = marked.iter().any(|l| l.text.contains(marker)) && marked.len() <= 2;
            let seconds = self.person.glance();
            self.spend(seconds, "look", "what is marked")?;
            if right || marked.is_empty() {
                if self.choose_item("Copy")? {
                    self.wait(0.3)?;
                    self.out.belief.done = true;
                    return Ok(());
                }
                continue;
            }
            self.note("marked wrong", super::picture::join(marked.iter()));
            self.choose_item("Cancel")?;
        }
        Ok(())
    }

    pub(super) fn follow_link(&mut self, agent: &str, marker: &str) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        for _ in 0..4 {
            let Some(line) = self.line_with(marker)? else {
                return Ok(());
            };
            let count = line.text.chars().count().max(1) as f32;
            let before = line.text.find(marker).unwrap_or(0);
            let from = line.text[..before].chars().count() as f32 / count;
            let part = marker.chars().count() as f32 / count;
            let at = Rect::new(
                line.at.x + line.at.w * from,
                line.at.y,
                line.at.w * part,
                line.size * 1.4,
            );
            self.hold(at, None, marker)?;
            let patience = self.person.patience();
            let card = |p: &Picture| p.things.iter().any(|t| t.name.starts_with("url-card"));
            if !self.watch(patience, "link", card)? {
                continue;
            }
            let words: Vec<Words> = self
                .pic
                .loose
                .iter()
                .chain(self.pic.things.iter().flat_map(|t| t.words.iter()))
                .filter(|w| w.text.contains("://") || w.text.contains(marker))
                .take(1)
                .cloned()
                .collect();
            self.read(&words, "read")?;
            let right = words.is_empty() || words.iter().any(|w| w.text.contains(marker));
            if right && self.choose_item("Open")? {
                self.wait(0.5)?;
                self.out.belief.done = true;
                return Ok(());
            }
            self.choose_item("Cancel")?;
        }
        Ok(())
    }

    // Side by side

    /// Shows both agents of one tab, reads them, and leaves one alone.
    pub(super) fn compare(&mut self, first: &str, second: &str) -> Go {
        if !self.go_to(Wanted::Name(first))? {
            return Ok(());
        }
        // With the software keyboard up only one pane has room.
        if self.pic.doing(Does::Pane).next().is_some() && self.screen.hands.keyboard.is_up() {
            self.hide_keyboard()?;
        }
        self.look()?;
        let lines = self.pic.lines.clone();
        let middle = self.pic.terminal.map_or(0.0, |t| t.x + t.w / 2.0);
        for side in [true, false] {
            let page: Vec<Words> = lines
                .iter()
                .filter(|l| (l.at.x < middle) == side)
                .cloned()
                .collect();
            let last = page.len().saturating_sub(5);
            self.read(&page[last..], "read")?;
        }
        self.out.belief.shown = Some(format!("{first}, {second}"));
        self.think("one of them alone")?;
        self.press_control(Does::More)?;
        let patience = self.person.patience();
        let open = |p: &Picture| p.doing(Does::MenuItem).next().is_some();
        self.watch(patience, "menu", open)?;
        if self.choose_item("Zoom pane")? {
            self.wait(0.6)?;
            self.out.belief.done = true;
        }
        Ok(())
    }

    /// The key at the end of the keyboard's own row, or the app's button.
    fn hide_keyboard(&mut self) -> Go {
        if let Some(button) = self.pic.first(Does::Keyboard) {
            self.tap(&button)?;
            return self.wait(0.4);
        }
        let start = self.now();
        let (width, height) = (self.screen.device.width, self.screen.device.height);
        let top = height - self.screen.hands.keyboard.height;
        let key = Rect::new(width - 60.0, top + 2.0, 56.0, 44.0);
        let points_per_mm = self.screen.device.points_per_mm;
        let (seconds, landing) = self.person.tap(self.finger, key, points_per_mm);
        self.wait(seconds)?;
        self.finger = landing;
        self.out.keys += 1;
        if key.holds(landing) {
            self.screen.hands.bar_key("hide");
        }
        self.note_since(start, "key", "hide the keyboard".into());
        self.wait(0.5)
    }

    /// Empties a field of `count` characters.
    pub(super) fn erase(&mut self, count: usize) -> Go {
        let start = self.now();
        for _ in 0..count {
            self.backspace()?;
        }
        self.note_since(start, "type", "erase".into());
        Ok(())
    }
}
