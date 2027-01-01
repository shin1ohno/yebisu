//! Finding: which agents are in which state, one agent by its name or a part
//! of it, the way back, and a host that went away.
use super::{
    Go, Mind,
    act::describe,
    knows::Does,
    picture::{Picture, THIN, Thing, Who, Words},
    question,
};
use crate::ux_lab::{
    goal::{Meant, Report, State},
    person::{Colour, Hunt, Rect},
};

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

/// Where the person was before, as far as the screen says it or the owner
/// knows it anyway.
#[derive(Clone, Debug, Default)]
pub(super) struct Home {
    /// "space · host".
    space: Option<String>,
    tab: Option<String>,
    title: Option<String>,
}

fn row(thing: &Thing) -> bool {
    matches!(thing.does, Does::Agent | Does::Card) && thing.aim.h > THIN
}

impl Mind<'_> {
    // One agent

    /// Opens the agent `wanted`, by the way that promises to be quickest.
    pub(super) fn go_to(&mut self, wanted: Wanted) -> Go<bool> {
        let (mut searched, mut ends, mut same) = (0, 0, 0);
        self.think("where it is")?;
        loop {
            self.look()?;
            if let Some(found) = self.visible(wanted) {
                match self.enter(&found, wanted)? {
                    Some(true) => return Ok(true),
                    Some(false) => {}
                    // Nothing changed: the tap was lost, or it was there.
                    None if same == 2 => return Ok(true),
                    None => same += 1,
                }
                continue;
            }
            let search = self.pic.first(Does::Search);
            if search.is_some() && searched < 3 {
                searched += 1;
                if self.search_for(wanted)? {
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
            let Some(list) = self.whole_list() else {
                return Ok(false);
            };
            let down = ends % 2 == 0;
            let page = self.page_of(list);
            if !self.flick(list, if down { page } else { -page })? {
                ends += 1;
                if ends > 3 {
                    return Ok(false);
                }
            }
        }
    }

    /// Taps the row of the one wanted. `None` when nothing changed; `false`
    /// when the person sees that another one opened.
    fn enter(&mut self, found: &Thing, wanted: Wanted) -> Go<Option<bool>> {
        self.pick(found)?;
        if !self.open(found)? {
            self.missed_tap = None;
            return Ok(None);
        }
        Ok(Some(self.is_shown(wanted)))
    }

    fn visible(&self, wanted: Wanted) -> Option<Thing> {
        let fits = |t: &&Thing| row(t) && wanted.fits(t.label());
        self.pic.things.iter().find(fits).cloned()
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
    pub(super) fn unfold_list(&mut self) -> Go<bool> {
        if self.lists() {
            return Ok(false);
        }
        self.tap_until("list", |p| p.first(Does::List), listed)
    }

    /// The list of hosts and agents is open.
    pub(super) fn lists(&self) -> bool {
        listed(&self.pic)
    }

    /// Types a part of the name into the search and takes the result.
    fn search_for(&mut self, wanted: Wanted) -> Go<bool> {
        let field = |p: &Picture| p.doing(Does::SearchField).next().is_some();
        if !self.tap_until("search field", |p| p.first(Does::Search), field)? {
            return Ok(false);
        }
        let query = wanted.query();
        self.empty_field()?;
        for attempt in 0..2 {
            if !self.ready_to_type()? {
                return Ok(false);
            }
            self.type_text(&query)?;
            self.searched = Some(query.clone());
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
            return Ok(self.enter(&found, wanted)? == Some(true));
        }
        // First the panel, then the filter it leaves on the list.
        for _ in 0..2 {
            let Some(clear) = self.pic.first(Does::ClearSearch) else {
                break;
            };
            let gone = |p: &Picture| p.find(&clear.name).is_none();
            self.tap_until("the search closes", |p| p.find(&clear.name).cloned(), gone)?;
        }
        Ok(false)
    }

    /// The words of a search before can still stand in the field: they go
    /// before others are typed behind them.
    fn empty_field(&mut self) -> Go {
        self.look()?;
        let Some(field) = self.pic.first(Does::SearchField) else {
            return Ok(());
        };
        let says = question::plain(&field.text());
        let old = self.searched.take();
        let Some(old) = old.filter(|old| says.contains(&question::plain(old))) else {
            return Ok(());
        };
        match self.pic.on(&field, Does::ClearSearch) {
            Some(clear) => {
                self.search(&clear)?;
                self.tap(&clear)?;
                self.wait(0.2)
            }
            None => {
                self.ready_to_type()?;
                self.erase(old.chars().count())
            }
        }
    }

    // There and back

    pub(super) fn find(&mut self, hint: &str, back: bool, from: Option<&str>) -> Go {
        self.look()?;
        let mut home = self.home();
        home.title = home.title.or(from.map(str::to_owned));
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
        let space = space.map(|t| self.pic.place_of(t));
        let tab = self.pic.current(Does::Tab);
        let title = self.pic.doing(Does::Title).next();
        Home {
            space: space.or_else(|| self.habits.here.clone()),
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

    /// By the app's own way back; else the space shows the tab it showed
    /// last, and in it the tab is chosen by its place; else by the name.
    fn go_back(&mut self, home: &Home) -> Go {
        self.think("back")?;
        // The space the person knows to be in when the list does not show it.
        let (mut inside, mut tries) = (false, 0);
        for _ in 0..6 {
            self.look()?;
            // A button that does nothing twice is left for another way.
            if let Some(back) = self.pic.first(Does::Back).filter(|_| tries < 2) {
                tries += 1;
                self.search(&back)?;
                if self.open(&back)? {
                    return Ok(());
                }
                continue;
            }
            let here = self.pic.current(Does::Space).map(|t| self.pic.place_of(t));
            inside = home.space.is_some() && here.map_or(inside, |here| Some(here) == home.space);
            if inside {
                let tab = self.pic.current(Does::Tab).map(|t| t.label().to_owned());
                if tab == home.tab {
                    return Ok(());
                }
                let there = |t: &&Thing| Some(t.label()) == home.tab.as_deref();
                let Some(tab) = self.pic.doing(Does::Tab).find(there).cloned() else {
                    break;
                };
                if home.title.is_some() && self.dangerous(&tab) {
                    break;
                }
                self.search(&tab)?;
                self.open(&tab)?;
            } else if home.space.is_none() || !self.open_space(home.space.as_deref())? {
                break;
            } else {
                inside = true;
            }
        }
        if let Some(title) = home.title.clone() {
            self.go_to(Wanted::Name(&title))?;
        }
        Ok(())
    }

    /// A narrow control with one beside it that closes or ends something: who
    /// has closed an agent by mistake once takes another way when there is one.
    fn dangerous(&self, thing: &Thing) -> bool {
        /// Two fingertips' scatter on each side of the middle, millimetres.
        const NARROW: f32 = 6.0;
        let touches = |other: &Thing| {
            let gap = (other.at.x - thing.at.right()).max(thing.at.x - other.at.right());
            gap < 4.0 && (other.at.centre().1 - thing.at.centre().1).abs() < thing.at.h / 2.0
        };
        thing.at.w / self.screen.device.points_per_mm < NARROW
            && self.pic.doing(Does::Harm).any(touches)
    }

    /// Finds the row of a space, "space · host" (or of the one shown now),
    /// and taps it. The list is swept with strong strokes: the hosts stand
    /// together at one end of it.
    pub(super) fn open_space(&mut self, place: Option<&str>) -> Go<bool> {
        let (mut ends, mut up) = (0, self.habits.hosts_first != Some(false));
        let mut folds = 0;
        // The host whose name went over the upper edge on the way down.
        let mut passed: Option<String> = None;
        for _ in 0..24 {
            self.look()?;
            let found = self.space_row(place, passed.as_deref());
            if let Some(space) = found {
                self.pick(&space)?;
                let known = self.opened.clone();
                let turned = self.open(&space)?;
                self.opened = known;
                // The space shown already changes little, but it is marked; a
                // finger on the row beside it marks another one.
                let marked = |p: &Picture| p.current(Does::Space).map(|t| t.name.clone());
                let there = |p: &Picture| marked(p).as_ref() == Some(&space.name);
                if self.watch(0.6, "the space", there)? || (turned && marked(&self.pic).is_none()) {
                    return Ok(true);
                }
                ends += 1;
            } else if let Some(clear) = self.pic.first(Does::ClearSearch) {
                // The filter of a search stays and hides the rest of the list.
                self.search(&clear)?;
                self.tap(&clear)?;
                self.wait(0.3)?;
            } else if self.unfold_list()? {
                continue;
            } else if let Some(fold) = self.folded(place).filter(|_| folds < 2) {
                // A line that opens nothing twice hides its rows for another
                // reason, such as a filter told of further up.
                folds += 1;
                self.search(&fold)?;
                self.tap(&fold)?;
                self.wait(0.4)?;
            } else {
                let Some(list) = self.whole_list() else {
                    return Ok(false);
                };
                // The hosts stand together; past them there are only agents.
                let away = up != self.habits.hosts_first.unwrap_or(true);
                let agents = self.pic.doing(Does::Agent).next().is_some();
                let hosts = self.pic.doing(Does::Space).next().is_some();
                if ends > 0 && away && agents && !hosts {
                    (ends, up) = (ends + 1, !up);
                }
                // Back from the end the rows are read as they pass.
                let page = self.page_of(list);
                let share = if ends == 0 { 2.5 } else { page };
                let hosts = self.pic.doing(Does::Host);
                let last = hosts.max_by(|a, b| a.at.y.total_cmp(&b.at.y));
                let last = last.map(|host| host.label().to_owned());
                passed = last.or(passed).filter(|_| !up);
                if !self.flick(list, if up { -share } else { share })? {
                    ends += 1;
                    up = !up;
                }
            }
            if ends > 2 {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// The row of a space in sight; `passed` is the host of the rows above the
    /// first host's name.
    fn space_row(&self, place: Option<&str>, passed: Option<&str>) -> Option<Thing> {
        let current = self.pic.current(Does::Space).map(|t| &t.name);
        let of = |t: &Thing| {
            let mut whole = self.pic.place_of(t);
            if whole.ends_with(" · ") {
                whole.push_str(passed.unwrap_or_default());
            }
            whole
        };
        let fits = |t: &&Thing| match place {
            Some(place) => super::picture::agree(&of(t), place),
            None => Some(&t.name) == current,
        };
        let mut spaces = self.pic.doing(Does::Space).filter(|t| t.aim.h > THIN);
        spaces.find(fits).cloned()
    }

    /// The line that hides the spaces of the host of `place`, when it is in
    /// sight: what stands below it shows that it is closed.
    fn folded(&self, place: Option<&str>) -> Option<Thing> {
        const ROWS: [Does; 5] = [Does::Agent, Does::Card, Does::Fold, Does::Host, Does::Space];
        let host = place?.split_once(" · ")?.1;
        // The arrow stands at the end of the line with the host's name.
        let arrow = format!("sidebar-chevron-{host}");
        let closed = |t: &&Thing| {
            let all = t.name.starts_with("sidebar-hosts-line");
            let rows = self.pic.things.iter().filter(|o| ROWS.contains(&o.does));
            let below = rows.filter(|o| o.at.y > t.at.centre().1);
            let next = below
                .min_by(|a, b| a.at.y.total_cmp(&b.at.y))
                .map(|o| o.does);
            match next {
                Some(Does::Space) | None => false,
                Some(Does::Fold | Does::Host) => !all && (t.label() == host || t.name == arrow),
                Some(_) => all || t.label() == host || t.name == arrow,
            }
        };
        self.pic.doing(Does::Fold).find(closed).cloned()
    }

    // Everybody

    /// Goes through the agents once and reports those in one of `states`.
    pub(super) fn catch_up(&mut self, states: &[State]) -> Go {
        self.look()?;
        self.think("what happened")?;
        self.unfold_list()?;
        let open = |p: &Picture| p.things.iter().any(|t| t.name.starts_with("digest-open"));
        self.tap_until("summary", |p| p.first(Does::Digest), open)?;
        // The keyboard lies over half of what is to be read.
        self.make_room()?;
        let mut known: Vec<Who> = Vec::new();
        loop {
            self.look()?;
            self.take_stock(states, &mut known)?;
            if self.past_the_last(states) {
                break;
            }
            let Some(list) = self.whole_list() else {
                break;
            };
            // The end of the list shows itself by not moving on.
            let page = self.page_of(list).min(0.75);
            if !self.flick(list, page)? {
                break;
            }
        }
        self.out.belief.done = true;
        Ok(())
    }

    /// The heading of a group in which nothing wanted can stand is in sight,
    /// such as "IDLE · 12": the groups that matter come first.
    fn past_the_last(&self, states: &[State]) -> bool {
        self.pic.loose.iter().any(|words| {
            let Some((group, _)) = words.text.trim().split_once(" · ") else {
                return false;
            };
            group == "IDLE" || (group == "WORKING" && !states.contains(&State::Working))
        })
    }

    /// Reads the states of the rows in sight, and the names of those that
    /// matter.
    fn take_stock(&mut self, states: &[State], known: &mut Vec<Who>) -> Go {
        // A row cut by the edge is left for the next look, and one agent can
        // have a row and a card.
        let fresh = |t: &&Thing| {
            let who = t.who();
            let new = row(t) && !who.name.is_empty() && !known.iter().any(|k| k.is(&who));
            if new {
                known.push(who);
            }
            new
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
            // What is left of a cut name can be too little to know it by:
            // then the owner reads where that agent is.
            let doubtful = tells_little(row.label()) || has_double(&row, known);
            let place = row.who().place.filter(|_| doubtful);
            if let Some(place) = &place {
                let words = row.words.iter().filter(|w| w.text.contains(place.as_str()));
                let words: Vec<Words> = words.take(1).cloned().collect();
                self.read(&words, "read")?;
            }
            self.out.belief.states.push(Report {
                name: row.label().into(),
                place,
                state,
            });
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

/// A cut name of which less is left than two words of the usual length, or
/// half a dozen Japanese signs (judgement).
fn tells_little(name: &str) -> bool {
    let Some(left) = name.trim_end().strip_suffix('…') else {
        return false;
    };
    let signs = left.chars().filter(|c| c.is_alphanumeric());
    let size: usize = signs.map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    size < 12
}

/// Another agent met so far has a name that is cut to the same words.
fn has_double(row: &Thing, known: &[Who]) -> bool {
    let who = row.who();
    let alike = |other: &&Who| super::picture::agree(&other.name, &who.name);
    who.name.ends_with('…') && known.iter().filter(alike).count() > 1
}

/// Rows of the list of hosts and agents are in sight. The narrow strip of
/// signs that is left when the list was put away is no list.
pub(super) fn listed(pic: &Picture) -> bool {
    let row = |t: &Thing| match t.does {
        Does::Agent | Does::Space | Does::Host | Does::Fold => t.at.w > 100.0,
        // Cards stand at the top of the list, or by the terminal.
        Does::Card => t.at.x < 60.0 && t.at.w < 320.0,
        _ => false,
    };
    pic.things.iter().any(row)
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
