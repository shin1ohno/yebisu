//! What Search Everything shows: the query as it is typed, the answers as
//! they come, and the hosts and the time they are narrowed to.
use super::{
    field::{QueryEvent, QueryField},
    search_view::ROW,
};
use crate::{
    app::Smoke,
    recordings::{
        Found,
        play::Command,
        search::{Hit, Scope},
    },
};
use gpui::{
    AppContext as _, Context, Entity, Pixels, Point, ScrollStrategy, Subscription,
    UniformListScrollHandle, Window, point, px,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

const DAY_MS: u64 = 86_400_000;
/// The list does not change under a finger for so long.
const PRESS: Duration = Duration::from_secs(1);

/// How far back a hit may be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Since {
    #[default]
    Ever,
    Day,
    Week,
    Month,
}

impl Since {
    pub(super) const ALL: [Self; 4] = [Self::Ever, Self::Day, Self::Week, Self::Month];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Ever => "Any time",
            Self::Day => "24 hours",
            Self::Week => "7 days",
            Self::Month => "30 days",
        }
    }

    fn from(self, now: Moment) -> Moment {
        let days = match self {
            Self::Ever => return Moment(0),
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        };
        Moment(now.0.saturating_sub(days * DAY_MS))
    }
}

#[derive(Default)]
pub(crate) struct SearchView {
    field: Option<Entity<QueryField>>,
    events: Option<Subscription>,
    /// Counts the queries; an answer to an older one is not taken.
    generation: u64,
    /// What was asked last.
    pub(super) query: String,
    /// The latest answer. While a newer query has none, the one before stays,
    /// so that the list does not blink with every letter.
    pub(super) found: Option<Arc<Found>>,
    /// The hits that are listed, as places in `found`.
    pub(super) rows: Arc<[u32]>,
    /// The saved host the list is narrowed to.
    pub(super) host: Option<Arc<str>>,
    pub(super) since: Since,
    /// The row that Return opens,
    pub(super) chosen: usize,
    /// and its hit, once the owner chose one: newer hits that come later stand
    /// above it.
    kept: Option<Hit>,
    /// The hit that a finger or the pointer went down on, and when.
    pressed: Option<(Hit, Instant)>,
    pub(super) list: UniformListScrollHandle,
}

impl SearchView {
    pub(super) fn field(&self) -> Option<&Entity<QueryField>> {
        self.field.as_ref()
    }

    #[cfg(test)]
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// The answer shown is not yet the one to what is typed.
    pub(super) fn waiting(&self) -> bool {
        !self.query.is_empty()
            && self
                .found
                .as_ref()
                .is_none_or(|found| found.generation != self.generation)
    }

    pub(super) fn hit(&self, row: usize) -> Option<&Hit> {
        let place = usize::try_from(*self.rows.get(row)?).ok()?;
        self.found.as_ref()?.hits.get(place)
    }

    /// What the search is narrowed to.
    fn scope(&self, now: Moment) -> Scope {
        Scope {
            target: self.host.clone(),
            from: (self.since != Since::Ever).then(|| self.since.from(now)),
        }
    }

    /// Where a hit is in the list now. Its words can have lost their frame.
    fn row_of(&self, hit: &Hit) -> Option<usize> {
        let place = |one: &Hit| one.place() == hit.place();
        let rows = || (0..self.rows.len()).filter_map(|row| Some((row, self.hit(row)?)));
        let same = rows().find(|(_, one)| place(one) && one.text == hit.text);
        let words = |one: &Hit| one.text.contains(&*hit.text) || hit.text.contains(&*one.text);
        let same = same.or_else(|| rows().find(|(_, one)| place(one) && words(one)));
        same.map(|(row, _)| row)
    }

    /// Takes a newer answer to the same query. What the owner looks at stays
    /// where it is, unless he looks at the newest hits.
    fn take(&mut self, found: Arc<Found>, now: Moment) {
        let handle = self.list.0.borrow().base_handle.clone();
        let offset = handle.offset();
        let scrolled = f32::from(-offset.y).max(0.);
        let top = (scrolled / ROW) as usize;
        let anchor = self.hit(top).cloned();
        let anchor = anchor.filter(|_| scrolled > 0. || self.kept.is_some());
        self.found = Some(found);
        self.list_hits(now);
        if let Some(row) = self.kept.as_ref().and_then(|hit| self.row_of(hit)) {
            self.chosen = row;
        }
        if let Some(row) = anchor.and_then(|hit| self.row_of(&hit)) {
            let down = scrolled - top as f32 * ROW + row as f32 * ROW;
            handle.set_offset(point(offset.x, px(-down)));
            let waits = self.list.0.borrow().deferred_scroll_to_item.is_some();
            if waits {
                // It was to be brought into view in the next frame.
                self.list
                    .scroll_to_item(self.chosen, ScrollStrategy::Nearest);
            }
        }
    }

    /// The list is another one: nothing in it is chosen.
    fn forget_choice(&mut self) {
        (self.chosen, self.kept, self.pressed) = (0, None, None);
        self.list.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Lists the hits again after an answer or another choice. The answer is
    /// narrowed already; one to an earlier choice is narrowed here, until the
    /// next one comes.
    fn list_hits(&mut self, now: Moment) {
        let from = self.since.from(now);
        self.rows = self.found.as_ref().map_or_else(Arc::default, |found| {
            found
                .hits
                .iter()
                .enumerate()
                .filter(|(_, hit)| {
                    hit.until >= from && self.host.as_ref().is_none_or(|host| **host == *hit.target)
                })
                .filter_map(|(place, _)| u32::try_from(place).ok())
                .collect()
        });
        self.chosen = self.chosen.min(self.rows.len().saturating_sub(1));
    }

    pub(super) fn narrowed(&self) -> bool {
        self.host.is_some() || self.since != Since::Ever
    }
}

impl Smoke {
    /// The field exists from the first opening on and keeps its text.
    pub(super) fn prepare_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell.night.search.field.is_none() {
            let field = cx.new(QueryField::new);
            let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| {
                this.query_event(*event, window, cx);
            });
            self.shell.night.search.field = Some(field);
            self.shell.night.search.events = Some(events);
        }
        self.search_again();
    }

    fn query_event(&mut self, event: QueryEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            QueryEvent::Changed => self.search_typed(cx),
            QueryEvent::Submit => {
                self.search_typed(cx);
                let row = self.shell.night.search.chosen;
                // Return on an answer to an older query would open a surprise.
                if !self.shell.night.search.waiting() {
                    self.open_hit(row, window, cx);
                }
            }
            QueryEvent::Close => self.night_back(window, cx),
            QueryEvent::Up => self.choose_hit(false, cx),
            QueryEvent::Down => self.choose_hit(true, cx),
        }
    }

    /// Searches for the text in the field, the part being converted included.
    fn search_typed(&mut self, cx: &mut Context<Self>) {
        let search = &mut self.shell.night.search;
        let Some(query) = search.field.as_ref().map(|field| field.read(cx).query()) else {
            return;
        };
        if query != search.query {
            search.query = query;
            if search.query.is_empty() {
                search.found = None;
                search.rows = Arc::default();
            }
            search.forget_choice();
            self.search_again();
        }
        cx.notify();
    }

    /// Asks once more, for text that came to this iPad since.
    fn search_again(&mut self) {
        let night = &mut self.shell.night;
        let now = night.now();
        night.search.generation = night.search.generation.wrapping_add(1).max(1);
        night.feed.search(
            &self.recordings,
            &night.search.query,
            night.search.scope(now),
            night.search.generation,
        );
    }

    /// The screen closed: nothing is searched for any more.
    pub(super) fn quiet_search(&mut self) {
        let night = &mut self.shell.night;
        if night.search.waiting() || night.search.found.as_ref().is_some_and(|f| !f.complete) {
            night.search.generation = night.search.generation.wrapping_add(1).max(1);
            night.feed.search(
                &self.recordings,
                "",
                Scope::default(),
                night.search.generation,
            );
        }
    }

    /// A search narrowed to a host that is no longer saved would find nothing,
    /// and nothing on the screen could undo that.
    pub(super) fn widen_search(&mut self) -> bool {
        let night = &mut self.shell.night;
        let Some(host) = &night.search.host else {
            return false;
        };
        if night.state.hosts.iter().any(|one| *one.target == **host) {
            return false;
        }
        night.search.host = None;
        let now = night.now();
        night.search.list_hits(now);
        self.search_again();
        true
    }

    pub(super) fn poll_search(&mut self) -> bool {
        let night = &mut self.shell.night;
        let Some(found) = night.feed.found(&self.recordings) else {
            return false;
        };
        let search = &mut night.search;
        if search.query.is_empty()
            || found.generation != search.generation
            || search
                .found
                .as_ref()
                .is_some_and(|shown| Arc::ptr_eq(shown, &found))
        {
            return false;
        }
        // What a finger is on stays under it until it opens.
        let held = search.pressed.as_ref();
        if held.is_some_and(|(_, since)| since.elapsed() < PRESS) {
            return false;
        }
        let now = night.now();
        night.search.take(found, now);
        true
    }

    /// A finger or the pointer came down somewhere in the window.
    pub(super) fn press_hit_at(&mut self, at: Point<Pixels>) {
        let search = &mut self.shell.night.search;
        let handle = search.list.0.borrow().base_handle.clone();
        let bounds = handle.bounds();
        let down = f32::from(at.y - bounds.top() - handle.offset().y);
        let hit = search.hit((down.max(0.) / ROW) as usize);
        let hit = hit.filter(|_| bounds.contains(&at));
        search.pressed = hit.map(|hit| (hit.clone(), Instant::now()));
    }

    /// The finger went up elsewhere, or moves the list.
    pub(super) fn release_hit(&mut self) {
        self.shell.night.search.pressed = None;
    }

    /// A press on a row opens what stood there when it began.
    pub(super) fn open_pressed(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let search = &mut self.shell.night.search;
        let pressed = search.pressed.take();
        // Nobody holds a finger down for longer and means a tap.
        let pressed = pressed.filter(|(_, since)| since.elapsed() < PRESS * 5);
        match pressed
            .map(|(hit, _)| hit)
            .or_else(|| search.hit(row).cloned())
        {
            Some(hit) => self.open_found(hit, window, cx),
            None => cx.notify(),
        }
    }

    fn choose_hit(&mut self, down: bool, cx: &mut Context<Self>) {
        let search = &mut self.shell.night.search;
        let last = search.rows.len().saturating_sub(1);
        search.chosen = if down {
            search.chosen.saturating_add(1).min(last)
        } else {
            search.chosen.saturating_sub(1)
        };
        search.kept = search.hit(search.chosen).cloned();
        search
            .list
            .scroll_to_item(search.chosen, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn narrow_to_host(&mut self, host: Option<Arc<str>>, cx: &mut Context<Self>) {
        self.shell.night.search.host = host;
        self.narrowed(cx);
    }

    pub(super) fn narrow_to_time(&mut self, since: Since, cx: &mut Context<Self>) {
        self.shell.night.search.since = since;
        self.narrowed(cx);
    }

    fn narrowed(&mut self, cx: &mut Context<Self>) {
        let now = self.shell.night.now();
        let search = &mut self.shell.night.search;
        search.forget_choice();
        search.list_hits(now);
        if !search.query.is_empty() {
            self.search_again();
        }
        cx.notify();
    }

    pub(super) fn search_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.shell.night.search.field.clone() {
            field.update(cx, |field, cx| field.set_text(query, window, cx));
        }
        self.focus_night(window, cx);
    }

    pub(super) fn open_hit(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hit) = self.shell.night.search.hit(row).cloned() {
            self.open_found(hit, window, cx);
        }
    }

    /// Opens the place of a hit: its screen, or its text when no terminal
    /// showed it.
    fn open_found(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_query(cx);
        let night = &mut self.shell.night;
        if let Some(row) = night.search.row_of(&hit) {
            night.search.chosen = row;
        }
        night.search.kept = Some(hit.clone());
        night.feed.remember(&self.recordings, &night.search.query);
        let quote = hit
            .text
            .get(hit.range.clone())
            .filter(|words| !words.is_empty())
            .map(Arc::from);
        if hit.replayable {
            self.open_player(
                hit.uid,
                Command::SeekPlace {
                    place: hit.place(),
                    quote,
                },
                None,
                window,
                cx,
            );
        } else {
            self.open_text(hit.place(), quote, window, cx);
        }
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
