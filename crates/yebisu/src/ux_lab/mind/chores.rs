//! The rarer things: starting an agent, sending a long prompt with a picture,
//! copying a line, opening a link, and two agents side by side.
use super::{
    Go, Mind,
    find::Wanted,
    knows::Does,
    picture::{Picture, Thing, Words},
    question,
};
use crate::ux_lab::person::Rect;

/// Where the items of an open menu or sheet stand.
fn menu(pic: &Picture) -> Option<Rect> {
    let mut items = pic.doing(Does::MenuItem).map(|t| t.at);
    let first = items.next()?;
    Some(items.fold(first, |all, at| {
        let (x, y) = (all.x.min(at.x), all.y.min(at.y));
        let (right, bottom) = (all.right().max(at.right()), all.bottom().max(at.bottom()));
        Rect::new(x, y, right - x, bottom - y)
    }))
}

/// The control of an open menu, sheet or bar that begins with these words.
fn item(pic: &Picture, words: &str) -> Option<Thing> {
    let says = |thing: &&Thing| {
        matches!(thing.does, Does::MenuItem | Does::Edit | Does::Reply)
            && thing.words.first().is_some_and(|w| w.text.trim() == words)
    };
    pic.things.iter().find(says).cloned()
}

/// Whether another one of the same list is marked as chosen, such as the host
/// above the one that was meant.
fn another_marked(pic: &Picture, words: &str) -> bool {
    let family = |thing: &Thing| thing.name.trim_end_matches(char::is_numeric).to_owned();
    let marked = |thing: &Thing| thing.words.iter().any(|w| w.tint.is_some());
    item(pic, words).is_some_and(|meant| {
        let kin = |t: &&Thing| t.name != meant.name && family(t) == family(&meant);
        !marked(&meant) && pic.things.iter().filter(kin).any(marked)
    })
}

/// The mark holds the words wanted and is not half of the screen.
fn marks(pic: &Picture, words: &str) -> bool {
    let marked = question::plain(&super::picture::join(pic.marked.iter()));
    let mut rows: Vec<i32> = pic.marked.iter().map(|w| w.at.y as i32 / 8).collect();
    rows.dedup();
    marked.contains(&question::plain(words)) && rows.len() <= 2
}

fn said(pic: &Picture, words: &str) -> bool {
    pic.loose.iter().any(|w| w.text.contains(words))
}

impl Mind<'_> {
    /// Waits for the control of an open menu, sheet or bar that begins with
    /// `words` (its shortcut may stand behind them) and taps it until `then`.
    fn choose_item(&mut self, words: &'static str, then: impl Fn(&Picture) -> bool) -> Go<bool> {
        self.choose_named(words, words, then)
    }

    fn choose_named(
        &mut self,
        on: &'static str,
        words: &str,
        then: impl Fn(&Picture) -> bool,
    ) -> Go<bool> {
        let patience = self.person.patience().max(1.0);
        let opened = |p: &Picture| menu(p).is_some() || p.doing(Does::Edit).next().is_some();
        self.watch(patience, on, opened)?;
        // A long menu goes on below its edge.
        for _ in 0..3 {
            let Some(menu) = menu(&self.pic).filter(|_| item(&self.pic, words).is_none()) else {
                break;
            };
            if !self.flick(menu, 0.8)? {
                break;
            }
        }
        self.tap_until(on, |p| item(p, words), then)
    }

    fn open_menu(&mut self) -> Go<bool> {
        let open = |p: &Picture| p.doing(Does::MenuItem).next().is_some();
        self.tap_until("menu", |p| p.first(Does::More), open)
    }

    // Starting

    /// Opens a new space on `host`. `false`: no shell came, as when the finger
    /// took "Cancel".
    fn new_space(&mut self, host: &str) -> Go<bool> {
        if self.pic.doing(Does::NewSpace).next().is_none() {
            self.unfold_list()?;
            self.wait(0.4)?;
        }
        let home = self.pic.clone();
        let new = |p: &Picture| p.first(Does::NewSpace);
        let create = |p: &Picture| item(p, "Create").is_some();
        if !self.tap_until("the sheet", new, |p| item(p, host).is_some())?
            || !self.choose_named("host", host, create)?
        {
            return Ok(false);
        }
        self.wait(0.2)?;
        self.look()?;
        // A finger beside the row shows itself before "Create" is pressed.
        if another_marked(&self.pic, host) {
            let seconds = self.person.react();
            self.spend(seconds, "look", "the wrong one is marked")?;
            let right = |p: &Picture| !another_marked(p, host);
            self.tap_until("host", |p| item(p, host), right)?;
        }
        if !self.choose_item("Create", |p| item(p, "Create").is_none())? {
            return Ok(false);
        }
        let patience = self.person.patience() + 2.0;
        self.watch(patience, "the new shell", |p| p.turned(&home))
    }

    /// A new space on `host`, and `app` started in it.
    pub(super) fn start(&mut self, host: &str, app: &str) -> Go {
        self.think("a new space")?;
        self.look()?;
        let mut opened = false;
        for _ in 0..3 {
            opened = self.new_space(host)?;
            if opened {
                break;
            }
            self.note("no effect", "new space".into());
        }
        if !opened {
            return Ok(());
        }
        for _ in 0..3 {
            if !self.ready_to_type()? {
                return Ok(());
            }
            self.type_text(app)?;
            self.send()?;
            // A slip shows itself: the shell knows no such command.
            let wrong = |l: &Words| l.text.contains("not found");
            if !self.pic.lines.iter().rev().take(4).any(wrong) {
                self.out.belief.done = true;
                return Ok(());
            }
            let seconds = self.person.react();
            self.spend(seconds, "look", "no such command")?;
        }
        Ok(())
    }

    // A long prompt

    pub(super) fn prompt(&mut self, agent: &str, text: &str, picture: bool) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        let there = |p: &Picture| p.lines.iter().any(|l| l.text.contains("[Image"));
        let mut page = self.pic.clone();
        for _ in 0..3 {
            if !picture || there(&self.pic) {
                break;
            }
            // A finger beside its target can have opened another terminal.
            if self.pic.turned(&page) {
                let seconds = self.person.react();
                self.spend(seconds, "look", "another terminal")?;
                if !self.go_to(Wanted::Name(agent))? {
                    return Ok(());
                }
                page = self.pic.clone();
            }
            if !self.open_menu()? {
                break;
            }
            let words = ["Paste image", "Paste"]
                .into_iter()
                .find(|words| item(&self.pic, words).is_some());
            let Some(words) = words else {
                break;
            };
            self.choose_item(words, |p| item(p, words).is_none())?;
            let patience = self.person.patience() + 2.0;
            self.watch(patience, "the picture", there)?;
        }
        self.think("what to write")?;
        if !self.ready_to_type()? {
            return Ok(());
        }
        self.type_text(text)?;
        self.out.belief.done = self.send()?;
        Ok(())
    }

    // Lines of the terminal

    /// Finds the terminal's line that holds `marker`: up through the output
    /// when it is not in sight, and down again when it was passed.
    fn line_with(&mut self, marker: &str) -> Go<Option<Words>> {
        let mut page = 0;
        while page < 9 {
            self.look()?;
            let rank = self.pic.lines.iter().position(|l| l.text.contains(marker));
            if let Some(rank) = rank {
                let line = self.pic.lines[rank].clone();
                let below = self.pic.lines.len() - rank;
                let seconds = self.person.absence(below) / 2.26;
                self.gaze = line.at.centre();
                self.spend(seconds, "search", line.text.clone())?;
                // A finger on a page that still rolls only stops it.
                if self.stand_still()? {
                    continue;
                }
                return Ok(Some(line));
            }
            let Some(terminal) = self.pic.terminal else {
                return Ok(None);
            };
            let seconds = self.person.absence(self.pic.lines.len());
            let first = self.pic.lines.first().map(|l| l.text.clone());
            let what = format!("not in sight below {}", first.unwrap_or_default());
            self.spend(seconds, "look", what)?;
            // The first picture of an agent can lack its last lines.
            self.look()?;
            if self.pic.lines.iter().any(|l| l.text.contains(marker)) {
                continue;
            }
            self.flick(terminal, if page < 4 { -0.6 } else { 0.5 })?;
            page += 1;
        }
        Ok(None)
    }

    /// Touches and holds at `from`, and lifts.
    fn hold(&mut self, from: Rect, what: &str) -> Go {
        let start = self.now();
        self.touched(1);
        let points_per_mm = self.screen.device.points_per_mm;
        self.to_glass()?;
        let (seconds, down) = self.person.tap(self.finger, from, points_per_mm);
        self.wait(seconds - self.person.contact())?;
        let held = self.person.long_press(0.5);
        let time = std::time::Duration::from_secs_f64(held);
        let at = |(x, y): (f32, f32)| gpui::point(gpui::px(x), gpui::px(y));
        self.screen.hands.hold(at(down), time, None);
        self.finger = down;
        self.note_since(start, "hold", what.into());
        self.wait(0.05)
    }

    /// Holds at `from` and drags to `to`. The mark grows under the finger, and
    /// its end is put right before the finger leaves the glass.
    fn mark(&mut self, from: Rect, to: Rect, what: &str, marker: &str) -> Go {
        let start = self.now();
        self.touched(1);
        let points_per_mm = self.screen.device.points_per_mm;
        self.to_glass()?;
        let (seconds, down) = self.person.tap(self.finger, from, points_per_mm);
        self.wait(seconds - self.person.contact())?;
        let held = self.person.long_press(0.5);
        let at = |(x, y): (f32, f32)| gpui::point(gpui::px(x), gpui::px(y));
        let finger = self.screen.hands.finger_down(at(down));
        self.wait(held)?;
        let mut here = down;
        for _ in 0..4 {
            let next = self.person.tap(here, to, points_per_mm).1;
            let drag = std::time::Duration::from_secs_f64(self.person.drag());
            let hands = &mut self.screen.hands;
            hands.finger_to(finger, at(here), at(next), drag);
            here = next;
            self.wait(0.05)?;
            self.look()?;
            if marks(&self.pic, marker) {
                break;
            }
            let seconds = self.person.react();
            self.wait(seconds)?;
        }
        self.screen.hands.finger_up(finger, at(here));
        self.finger = here;
        self.note_since(start, "hold", what.into());
        self.wait(0.05)
    }

    pub(super) fn copy(&mut self, agent: &str, marker: &str) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        let bar = |p: &Picture| p.doing(Does::Edit).next().is_some();
        // A page that goes on takes the line away from under the finger, and
        // the app asks to touch it again.
        let mut failed = false;
        for _ in 0..12 {
            let Some(line) = self.line_with(marker)? else {
                return Ok(());
            };
            // At an edge the page moves under the finger: the line is brought
            // further in before the next try.
            if std::mem::take(&mut failed) && self.away_from_edge(&line)? {
                continue;
            }
            // Past the end of the line is as good as at its end.
            let end = |x: f32| Rect::new(x, line.at.y, 14.0, line.size * 1.4);
            let (left, right) = (end(line.at.x - 4.0), end(line.at.right() + 8.0));
            self.mark(left, right, &line.text, marker)?;
            let patience = self.person.patience();
            if !self.watch(patience, "selection", bar)? {
                continue;
            }
            // The marked words stand on another ground than the rest.
            let seconds = self.person.glance();
            self.spend(seconds, "look", "what is marked")?;
            if marks(&self.pic, marker) {
                // The app shows nothing after it copied; the mark is gone only
                // when the tap fell beside the bar.
                let Some(copy) = item(&self.pic, "Copy") else {
                    continue;
                };
                self.search(&copy)?;
                self.tap(&copy)?;
                if self.watch(0.4, "it is copied", |p| !bar(p))? && !said(&self.pic, "Copied") {
                    continue;
                }
                self.out.belief.done = true;
                return Ok(());
            }
            let marked = super::picture::join(self.pic.marked.iter());
            self.note("marked wrong", marked);
            failed = true;
            let cancel = |p: &Picture| p.first(Does::Cancel);
            self.tap_until("the mark goes", cancel, |p| !bar(p))?;
        }
        Ok(())
    }

    /// Moves the page when this line stands in the first or last two rows of
    /// the terminal; where there are hardly more, the software keyboard goes.
    /// Whether anything was done.
    fn away_from_edge(&mut self, line: &Words) -> Go<bool> {
        let Some(terminal) = self.pic.terminal else {
            return Ok(false);
        };
        let rows = line.size * 3.0;
        let up = line.at.y < terminal.y + rows;
        let down = line.at.bottom() > terminal.bottom() - rows;
        if up && down && self.screen.hands.keyboard.is_up() {
            self.hide_keyboard()?;
            return Ok(true);
        }
        if up == down {
            return Ok(false);
        }
        let before = self.pic.clone();
        self.flick(terminal, if up { -0.4 } else { 0.4 })?;
        Ok(before.page_moved(&self.pic) > 4.0)
    }

    /// How often the browser came to the front. It covers the app on an iPad;
    /// in the lab only the app's own word tells of it.
    fn browsers(&self) -> usize {
        let said = self.screen.world.said();
        said.iter()
            .filter(|(_, text)| text.starts_with("Opening "))
            .count()
    }

    pub(super) fn follow_link(&mut self, agent: &str, marker: &str) -> Go {
        if !self.go_to(Wanted::Name(agent))? {
            return Ok(());
        }
        // A page that goes on takes the line away from under the finger, and
        // the app asks to touch it again.
        for _ in 0..12 {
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
            self.hold(at, marker)?;
            let patience = self.person.patience();
            let card = |p: &Picture| p.things.iter().any(|t| t.name.starts_with("url-card"));
            if !self.watch(patience, "link", card)? {
                continue;
            }
            // The address on the card, not the one in the line behind it.
            let mut cards = self.pic.things.iter();
            let card_words = cards
                .find(|t| t.name.starts_with("url-card") && t.text().contains("://"))
                .map(|t| t.words.clone());
            let words = card_words.unwrap_or_else(|| self.pic.loose.clone());
            let words: Vec<Words> = words
                .into_iter()
                .filter(|w| w.text.contains("://"))
                .take(1)
                .collect();
            self.read(&words, "read")?;
            let right = words.is_empty() || words.iter().any(|w| w.text.contains(marker));
            if right {
                let before = self.browsers();
                self.choose_item("Open in Browser", |p| !card(p))?;
                self.wait(0.3)?;
                if self.browsers() > before {
                    self.out.belief.done = true;
                    return Ok(());
                }
                self.note("no effect", "Open in Browser".into());
            }
            // A finger beside it leaves the card, and the line under it.
            let cancel = |p: &Picture| item(p, "Cancel").or_else(|| p.first(Does::Cancel));
            self.tap_until("the card goes", cancel, |p| !card(p))?;
            self.wait(0.3)?;
        }
        Ok(())
    }

    // Side by side

    /// Shows both agents of one tab, reads them, and leaves one alone.
    pub(super) fn compare(&mut self, first: &str, second: &str) -> Go {
        self.look()?;
        if !self.go_to(Wanted::Name(first))? {
            return Ok(());
        }
        // The page of the agent shown before can stand for a moment, and it
        // can have two panes as well: the eyes notice when it goes.
        for _ in 0..3 {
            self.wait(0.3)?;
            if !self.side_by_side()? {
                return Ok(());
            }
            let before = self.pic.clone();
            for page in before.pages.clone() {
                let last = page.len().saturating_sub(5);
                self.read(&page[last..], "read")?;
            }
            self.look()?;
            if self.pic.panes() > 1 && !self.pic.turned(&before) {
                break;
            }
        }
        self.out.belief.shown = Some(format!("{first}, {second}"));
        self.think("one of them alone")?;
        // The menu closes at the tap; a slip in it does something else.
        let alone = |p: &Picture| p.doing(Does::MenuItem).next().is_none() && p.panes() == 1;
        for _ in 0..3 {
            if self.open_menu()? && self.choose_item("Zoom pane", alone)? {
                self.out.belief.done = true;
                break;
            }
        }
        Ok(())
    }

    /// Whoever put two agents side by side expects to see both. One alone has
    /// two reasons known to a daily user: the app opened it alone, and its
    /// space shows the tab as it is; or the room is too small, and the
    /// keyboard, then the list, can go.
    fn side_by_side(&mut self) -> Go<bool> {
        let place = self.opened.place.clone();
        let mut opened = false;
        for _ in 0..8 {
            self.look()?;
            if self.pic.panes() > 1 {
                return Ok(true);
            }
            let keyboard = self.screen.hands.keyboard.is_up();
            if self.pic.hides_panes() {
                if keyboard {
                    self.hide_keyboard()?;
                } else if !self.lists() || !self.hide_list()? {
                    return Ok(false);
                }
                let patience = self.person.patience();
                self.watch(patience, "both panes", |p| p.panes() > 1)?;
            } else if !opened {
                self.think("its space shows both")?;
                opened = self.open_space(place.as_deref())?;
                let patience = self.person.patience();
                let both = |p: &Picture| p.panes() > 1 || p.hides_panes();
                self.watch(patience, "both panes", both)?;
            } else if keyboard {
                self.hide_keyboard()?;
            } else if self.lists() && !self.hide_list()? {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Puts the list of hosts and agents away: a narrow window has no room for
    /// it and two panes.
    fn hide_list(&mut self) -> Go<bool> {
        let toggle = |p: &Picture| p.first(Does::List);
        self.tap_until("the list goes", toggle, |p| !super::find::listed(p))
    }

    /// The key at the keyboard's lower right corner, or the app's button.
    pub(super) fn hide_keyboard(&mut self) -> Go {
        self.hid_keyboard_at = self.now();
        if let Some(button) = self.pic.first(Does::Keyboard) {
            self.tap(&button)?;
            return self.wait(0.4);
        }
        let start = self.now();
        let (width, height) = (self.screen.device.width, self.screen.device.height);
        let key = Rect::new(width - 90.0, height - 66.0, 84.0, 60.0);
        let points_per_mm = self.screen.device.points_per_mm;
        let (seconds, landing) = self.person.tap(self.finger, key, points_per_mm);
        self.wait(seconds)?;
        self.finger = landing;
        self.typed(1);
        if key.holds(landing) {
            self.screen.hands.hide_key();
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
