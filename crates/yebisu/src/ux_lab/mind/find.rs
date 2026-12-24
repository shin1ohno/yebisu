//! Finding: which agents are in which state, one agent by its name or a part
//! of it, the way back, and a host that went away.
use super::{
    Go, Mind,
    act::describe,
    knows::Does,
    picture::{Picture, Thing, Words},
    question,
};
use crate::ux_lab::{
    goal::{Meant, State},
    person::{Colour, Hunt, Rect},
};
use std::collections::HashSet;

/// What the person knows of the agent looked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Wanted<'a> {
    Name(&'a str),
    /// Words of the name; which ones is half remembered.
    Part(&'a str),
}

impl Wanted<'_> {
    fn words(&self) -> &str {
        match self {
            Self::Name(text) | Self::Part(text) => text,
        }
    }

    fn fits(&self, label: &str) -> bool {
        match self {
            Self::Name(name) => super::picture::agree(label, name),
            Self::Part(part) => question::plain(label).contains(&question::plain(part)),
        }
    }

    /// What to type into a search: the longest word, of Japanese the first
    /// few characters.
    fn query(&self) -> String {
        let word = self
            .words()
            .split_whitespace()
            .max_by_key(|word| word.chars().count())
            .unwrap_or_default();
        if word.is_ascii() {
            word.to_lowercase()
        } else {
            word.chars().take(4).collect()
        }
    }
}

/// Where the person was before, as far as the screen says it.
#[derive(Clone, Debug, Default)]
pub(super) struct Home {
    space: Option<String>,
    tab: Option<String>,
    title: Option<String>,
}

fn row(thing: &Thing) -> bool {
    matches!(thing.does, Does::Agent | Does::Card) && thing.aim.h > 14.0
}

impl Mind<'_> {
    // One agent

    /// Opens the agent `wanted`, by the way that promises to be quickest.
    pub(super) fn go_to(&mut self, wanted: Wanted) -> Go<bool> {
        let mut searched = false;
        let mut ends = 0;
        self.think("where it is")?;
        loop {
            self.look()?;
            if let Some(found) = self.visible(wanted) {
                self.pick(&found)?;
                self.open(&found)?;
                if self.is_shown(wanted) {
                    return Ok(true);
                }
                continue;
            }
            let search = self.pic.first(Does::Search);
            if let Some(search) = search.filter(|_| !searched) {
                searched = true;
                if self.search_for(&search, wanted)? {
                    return Ok(true);
                }
                continue;
            }
            if self.unfold_list()? {
                continue;
            }
            // Row by row through the list, down and then up again.
            let rows = self.pic.things.iter().filter(|t| row(t)).count();
            let seconds = self.person.absence(rows);
            self.spend(seconds, "look", "not here")?;
            let Some(list) = self.list() else {
                return Ok(false);
            };
            let down = ends % 2 == 0;
            if !self.flick(list, if down { 0.8 } else { -0.8 })? {
                ends += 1;
                if ends > 3 {
                    return Ok(false);
                }
            }
        }
    }

    fn visible(&self, wanted: Wanted) -> Option<Thing> {
        let rows = self.pic.things.iter().filter(|t| row(t));
        rows.filter(|t| wanted.fits(t.label())).next().cloned()
    }

    /// Finds a row by its words among the others.
    fn pick(&mut self, thing: &Thing) -> Go {
        let rows: Vec<Rect> = self
            .pic
            .things
            .iter()
            .filter(|t| t.does == thing.does)
            .map(|t| t.at)
            .collect();
        let hunt = Hunt {
            rank: rows.iter().position(|at| *at == thing.at).unwrap_or(0) + 1,
            of: rows.len(),
            colour: Colour::None,
            visits: 0,
        };
        let seconds = self.person.search(&hunt);
        self.gaze = thing.aim.centre();
        self.spend(seconds, "search", describe(thing))
    }

    /// Whether the terminal shows the one wanted. Only a title says so; without
    /// one the person trusts the tap, or sees the wrong name now and then.
    fn is_shown(&mut self, wanted: Wanted) -> bool {
        let title = self.pic.doing(Does::Title).next().map(|t| t.text());
        let named = title.is_none_or(|title| {
            question::plain(&title).contains(&question::plain(wanted.words()))
                || title.contains('…')
        });
        let slipped = self.missed_tap.take();
        let wrong = !named || slipped.is_some_and(|hit| !wanted.fits(&hit));
        if wrong && self.person.sees_wrong_name() {
            self.note("wrong agent", wanted.words().into());
            return false;
        }
        true
    }

    /// Opens the list of hosts and agents when it is closed.
    fn unfold_list(&mut self) -> Go<bool> {
        let open = |p: &Picture| {
            p.things
                .iter()
                .any(|t| matches!(t.does, Does::Agent | Does::Space | Does::Host))
        };
        if open(&self.pic) {
            return Ok(false);
        }
        let Some(menu) = self.pic.first(Does::List) else {
            return Ok(false);
        };
        self.search(&menu)?;
        self.tap(&menu)?;
        let patience = self.person.patience();
        self.watch(patience, "list", open)
    }

    /// Types a part of the name into the search and takes the result.
    fn search_for(&mut self, search: &Thing, wanted: Wanted) -> Go<bool> {
        self.search(search)?;
        self.tap(search)?;
        let patience = self.person.patience();
        let field = |p: &Picture| p.doing(Does::SearchField).next().is_some();
        if !self.watch(patience, "search field", field)? {
            return Ok(false);
        }
        let query = wanted.query();
        for attempt in 0..2 {
            if !self.ready_to_type()? {
                return Ok(false);
            }
            self.type_text(&query)?;
            let start = self.now();
            while self.visible(wanted).is_none() && self.now() - start < 0.6 {
                self.wait(0.05)?;
                self.look()?;
            }
            let Some(found) = self.visible(wanted) else {
                let rows = self.pic.things.iter().filter(|t| row(t)).count();
                let seconds = self.person.absence(rows);
                self.spend(seconds, "look", "no result")?;
                if attempt == 0 {
                    // Most likely a typing slip: the field is emptied.
                    self.erase(query.chars().count())?;
                }
                continue;
            };
            self.pick(&found)?;
            self.open(&found)?;
            return Ok(self.is_shown(wanted));
        }
        self.look()?;
        if let Some(close) = self.pic.first(Does::ClearSearch) {
            self.search(&close)?;
            self.tap(&close)?;
            self.wait(0.4)?;
        }
        Ok(false)
    }

    // There and back

    pub(super) fn find(&mut self, hint: &str, back: bool) -> Go {
        self.look()?;
        let home = self.home();
        if !self.go_to(Wanted::Part(hint))? {
            return Ok(());
        }
        self.settle_on_page()?;
        self.out.belief.shown = Some(hint.into());
        if back {
            self.go_back(&home)?;
        }
        self.out.belief.done = true;
        Ok(())
    }

    /// What tells the person later where they came from.
    fn home(&self) -> Home {
        let space = self.pic.current(Does::Space);
        let tab = self.pic.current(Does::Tab);
        let title = self.pic.doing(Does::Title).next();
        Home {
            space: space.map(|t| space_key(t)),
            tab: tab.map(|t| t.label().to_owned()),
            title: title.map(|t| t.label().to_owned()),
        }
    }

    /// Recognises the page that was opened.
    fn settle_on_page(&mut self) -> Go {
        let lines = self.pic.lines.clone();
        let last = lines.len().saturating_sub(4);
        self.read(&lines[last..], "read")
    }

    fn go_back(&mut self, home: &Home) -> Go {
        self.think("back")?;
        self.look()?;
        if let Some(back) = self.pic.first(Does::Back) {
            self.search(&back)?;
            return self.open(&back);
        }
        // Without a way back: the space shows the tab it showed last, and in
        // the same space the tab is chosen by its place.
        let here = self.pic.current(Does::Space).map(space_key);
        if here.is_some() && here == home.space {
            let tab = self
                .pic
                .doing(Does::Tab)
                .find(|t| Some(t.label()) == home.tab.as_deref())
                .cloned();
            if let Some(tab) = tab {
                self.search(&tab)?;
                return self.open(&tab);
            }
        }
        for step in 0..8 {
            self.look()?;
            let space = |t: &&Thing| Some(space_key(t)) == home.space && t.aim.h > 14.0;
            let space = self.pic.doing(Does::Space).find(space).cloned();
            if let Some(space) = space {
                self.pick(&space)?;
                return self.open(&space);
            }
            // The filter of a search stays and hides the rest of the list.
            if let Some(clear) = self.pic.first(Does::ClearSearch) {
                self.search(&clear)?;
                self.tap(&clear)?;
                self.wait(0.3)?;
                continue;
            }
            if self.unfold_list()? {
                continue;
            }
            let Some(list) = self.list() else {
                break;
            };
            self.flick(list, if step < 5 { -0.8 } else { 0.8 })?;
        }
        if let Some(title) = home.title.clone() {
            self.go_to(Wanted::Name(&title))?;
        }
        Ok(())
    }

    // Everybody

    /// Goes through the agents once and reports those in one of `states`.
    pub(super) fn catch_up(&mut self, states: &[State]) -> Go {
        self.look()?;
        self.think("what happened")?;
        self.unfold_list()?;
        if let Some(digest) = self.pic.first(Does::Digest) {
            self.search(&digest)?;
            self.tap(&digest)?;
            let patience = self.person.patience();
            let open = |p: &Picture| p.things.iter().any(|t| t.name.starts_with("digest-open"));
            self.watch(patience, "summary", open)?;
        }
        let mut known: HashSet<String> = HashSet::new();
        let mut still = 0;
        loop {
            self.look()?;
            self.take_stock(states, &mut known)?;
            let Some(list) = self.list() else {
                break;
            };
            // The end of the list shows itself by not moving on.
            if self.flick(list, 0.75)? {
                still = 0;
            } else {
                still += 1;
            }
            if still == 1 {
                break;
            }
        }
        self.out.belief.done = true;
        Ok(())
    }

    /// Reads the states of the rows in sight, and the names of those that
    /// matter.
    fn take_stock(&mut self, states: &[State], known: &mut HashSet<String>) -> Go {
        // A row cut by the edge is left for the next look.
        let heights = self.pic.things.iter().filter(|t| row(t)).map(|t| t.at.h);
        let whole = heights.fold(0.0, f32::max) - 4.0;
        let fresh = |t: &&Thing| {
            row(t) && (t.does == Does::Card || t.at.h >= whole) && known.insert(t.name.clone())
        };
        let rows: Vec<Thing> = self.pic.things.iter().filter(fresh).cloned().collect();
        if rows.is_empty() {
            let seconds = self.person.glance();
            return self.spend(seconds, "look", "no agents here");
        }
        // One pass of the eyes over the states, by their words and colours.
        let seconds = self.person.absence(rows.len());
        self.spend(seconds, "look", format!("{} rows", rows.len()))?;
        for row in rows {
            let Some(state) = row.state.filter(|state| states.contains(state)) else {
                continue;
            };
            let name: Vec<Words> = row
                .words
                .iter()
                .filter(|w| w.text.trim() == row.label())
                .take(1)
                .cloned()
                .collect();
            self.read(&name, "read")?;
            self.out.belief.states.push((row.label().into(), state));
        }
        Ok(())
    }

    // A lost host

    /// Sees that `host` is not live, brings it back if waiting does not, and
    /// answers the one who asks there.
    pub(super) fn recover(&mut self, host: &str, meant: &[Meant]) -> Go {
        let lost = |p: &Picture| is_lost(p, host);
        let mut noticed = false;
        let mut check = self.now() + 1.0;
        let mut pressed = f64::NEG_INFINITY;
        loop {
            self.wait(0.25)?;
            self.look()?;
            let now = self.now();
            if !noticed && lost(&self.pic) {
                // The owner reads this host's terminal, which stops.
                let seconds = self.person.glance() + self.person.until_check() / 6.0;
                self.spend(seconds, "read", "the terminal stands still")?;
                self.note("notice", format!("{host} is lost"));
                noticed = true;
                self.think("wait or reconnect")?;
                continue;
            }
            if noticed && lost(&self.pic) {
                // It comes back by itself; after some seconds people press.
                let button = self.pic.first(Does::Reconnect);
                if let Some(button) = button
                    && now - pressed > 6.0
                {
                    self.search(&button)?;
                    self.tap(&button)?;
                    pressed = self.now();
                }
                continue;
            }
            let waits =
                !self.cues(&self.pic).is_empty() || question::asked(&self.pic.lines).is_some();
            if (noticed || now > check) && waits {
                return self.answer_all(1, None, meant);
            }
            check = check.max(now);
        }
    }
}

fn space_key(thing: &Thing) -> String {
    // Two hosts may have spaces of one name: the place tells them apart.
    format!("{} {}", thing.label(), thing.name)
}

/// The screen says that the host is not live now.
fn is_lost(pic: &Picture, host: &str) -> bool {
    let says = |text: &str| {
        let text = text.to_lowercase();
        [
            "not connected",
            "reconnecting",
            "connecting",
            "not live",
            "offline",
            "lost",
        ]
        .iter()
        .any(|word| text.contains(word))
    };
    let on_row = pic
        .doing(Does::Host)
        .any(|t| t.label() == host && says(&t.text()));
    on_row
        || pic
            .loose
            .iter()
            .any(|w| w.text.contains(host) && says(&w.text))
}
