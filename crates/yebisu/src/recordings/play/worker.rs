//! The thread of one player.
use super::{
    BUCKETS, Desk, Goal, Hole, HoleWhy, Mark, Picture, Stage, Timeline, Wishes, picture,
    tape::{Listed, Tape, hole_at, holes, list},
    within,
};
use crate::recordings::{
    shared::{Shared, lock},
    state::{Shelf, Sync},
};
use sheprd_client::protocol::FrameData;
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};
use yebisu_recall::{
    event_code::Decoded,
    model::{Event, HostId, Moment, Origin, PaintReason, Place, TerminalUid},
    replay::{Player as Replay, Source as _, Stretch},
};

/// Between two pictures while it plays.
const TICK: Duration = Duration::from_millis(33);
/// Between two looks at the store for more of the recording.
const LOOK: Duration = Duration::from_millis(250);
/// Between two time lines while it is being read.
const TELL: Duration = Duration::from_millis(400);
/// Recorded time that one tick may cover at most, in ticks: after a slow one
/// the player goes on from where it is and does not run after the clock.
const CATCH_UP: u32 = 4;
/// A pause that would last longer than this on the screen is skipped,
const SKIP_MS: f64 = 1000.;
/// but for this much of it, so that the eye can follow.
const LEAD_MS: f64 = 300.;
/// Idle stretches the time line shows.
const IDLE_MS: u64 = 10_000;
/// Changes closer together than this are one step.
const STEP_MS: u64 = 50;
/// A program that never pauses is stepped through in pieces of this length.
const LONGEST_STEP_MS: u64 = 1000;

pub(super) struct Worker {
    shared: Arc<Shared>,
    desk: Arc<Desk>,
    uid: TerminalUid,
    ticket: u64,
    id: Option<HostId>,
    listed: Vec<Listed>,
    replay: Option<Replay<Tape>>,
    holes: Vec<Hole>,
    /// Where the owner is, which may be a moment that is not here yet.
    at: Moment,
    /// Where the owner wants to be, until that is here.
    goal: Option<Goal>,
    /// The last goal reached, if the player has not moved since.
    stood: Option<Goal>,
    generation: u64,
    speed: Option<f32>,
    ticked: Instant,
    looked: Option<Instant>,
    quote: Option<Arc<str>>,
    frame: Option<Arc<FrameData>>,
    marks: Arc<[Mark]>,
    skipped: Option<Stretch>,
    /// There may be segments nobody has looked through.
    unread: bool,
    told: Option<Instant>,
    revision: u64,
    /// The bursts of changes of one segment, by the place of its head.
    bursts: Option<(usize, Vec<Stretch>)>,
}

impl Worker {
    pub(super) fn new(shared: Arc<Shared>, desk: Arc<Desk>, uid: TerminalUid, ticket: u64) -> Self {
        Self {
            shared,
            desk,
            uid,
            ticket,
            id: None,
            listed: Vec::new(),
            replay: None,
            holes: Vec::new(),
            at: Moment(0),
            goal: None,
            stood: None,
            generation: 0,
            speed: None,
            ticked: Instant::now(),
            looked: None,
            quote: None,
            frame: None,
            marks: Arc::default(),
            skipped: None,
            unread: false,
            told: None,
            revision: 0,
            bursts: None,
        }
    }

    pub(super) fn run(mut self) {
        while let Some(wishes) = self.wait() {
            let goes = self.set_goal(&wishes);
            let mut reached = false;
            if self.looked.is_none_or(|looked| looked.elapsed() >= LOOK) {
                self.looked = Some(Instant::now());
                reached = self.look();
            }
            if goes && !reached {
                self.reach();
            }
            let mut changed = self.obey(&wishes) || reached;
            if self.replay.is_none() {
                continue;
            }
            if self.speed.is_some() {
                changed |= self.play();
            }
            if changed {
                self.show();
            } else if self.speed.is_none() && self.unread && !self.is_coming() {
                self.unread = self.replay.as_mut().is_some_and(Replay::survey_next);
                if !self.unread {
                    self.tell();
                }
            }
            if self
                .told
                .is_some_and(|told| self.unread && told.elapsed() > TELL)
            {
                self.tell();
            }
        }
    }

    /// The newest wishes, at once if there are any, or when something is to be
    /// done without one. `None` when the player was closed.
    fn wait(&self) -> Option<Wishes> {
        let nap = if self.replay.is_some() && self.speed.is_some() {
            TICK.saturating_sub(self.ticked.elapsed())
        } else if self.replay.is_some() && self.unread && !self.is_coming() {
            Duration::ZERO
        } else {
            LOOK
        };
        let until = Instant::now() + nap;
        let mut wishes = lock(&self.desk.wishes);
        loop {
            // The app is closing with the player still open.
            if wishes.closed || self.shared.is_closed() {
                return None;
            }
            let asked = wishes.generation != self.generation;
            let left = until.saturating_duration_since(Instant::now());
            if asked || left.is_zero() {
                let generation = wishes.generation;
                let taken = std::mem::take(&mut *wishes);
                wishes.generation = generation;
                return Some(Wishes {
                    generation,
                    ..taken
                });
            }
            let turn = self.desk.turn.wait_timeout(wishes, left);
            wishes = turn.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Takes in what the store has now. Returns whether the picture changes.
    fn look(&mut self) -> bool {
        let Some(store) = self.shared.store() else {
            let shelf = self.shared.state().shelf;
            return self.clear(match shelf {
                Shelf::Locked => Stage::Locked,
                Shelf::Opening | Shelf::Open => Stage::Opening,
                Shelf::KeyLost | Shelf::Failed => Stage::Gone,
            });
        };
        let Some(id) = store.find(self.uid) else {
            self.id = None;
            let library = &self.shared.hunt.library;
            if let Some(origin) = library.origin(&self.shared, &store, self.uid) {
                // An imported record, or a terminal whose replay is over its time.
                return self.clear(Stage::Text(origin));
            }
            // Forgotten here or there, or not named by any host yet.
            let state = self.shared.state();
            let coming = state.hosts.iter().any(|one| {
                one.last_synced.is_none() && !matches!(one.sync, Sync::NotInstalled | Sync::Off)
            });
            let stage = if coming { Stage::Opening } else { Stage::Gone };
            return self.clear(stage);
        };
        let listed = list(&store, id, self.uid);
        // What did not read is not what the player has, even if it came again.
        let replay = self.replay.as_mut();
        let dropped = replay.map(|replay| replay.source_mut().take_dropped());
        for index in dropped.unwrap_or_default() {
            self.listed.retain(|one| one.index != index);
        }
        if self.id == Some(id) && self.listed == listed {
            let is_text = matches!(*lock(&self.desk.stage), Stage::Text(_));
            if self.replay.is_none() && !is_text {
                self.stage(self.fetching(id));
            }
            return false;
        }
        self.id = Some(id);
        let card = store.with(id, |shelf| {
            let terminal = shelf.catalog.terminals.get(&self.uid)?;
            terminal.card.clone()
        });
        let origin = card.flatten().map_or(Origin::Core, |card| card.origin);
        if matches!(origin, Origin::ClaudeRecord | Origin::CodexRecord) {
            self.listed = listed;
            return self.clear(Stage::Text(origin));
        }
        let first = self.replay.is_none();
        let before = self.replay.take();
        let before = before.map(|mut replay| replay.source_mut().take());
        let tape = Tape::new(&self.shared, &store, id, self.uid, &listed, before);
        self.listed = listed;
        self.bursts = None;
        match Replay::new(tape) {
            Ok(replay) => {
                self.holes = holes(&self.listed, replay.damages());
                let end = replay.span().to;
                self.replay = Some(replay);
                self.unread = true;
                if self.goal.is_none() {
                    // The end, as it was left, until somebody says where.
                    let at = Goal::At(if first { end } else { self.at });
                    self.goal = Some(self.stood.take().unwrap_or(at));
                }
                self.reach();
                self.stage(Stage::Ready);
                self.tell();
                true
            }
            Err(_) if self.listed.iter().all(|one| one.useless) => {
                // Its text may read all the same.
                let library = &self.shared.hunt.library;
                let origin = library.origin(&self.shared, &store, self.uid);
                self.clear(origin.map_or(Stage::Gone, Stage::Text))
            }
            Err(_) => {
                let stage = self.fetching(id);
                self.clear(stage)
            }
        }
    }

    /// Nothing is shown any more, and `stage` says why.
    fn clear(&mut self, stage: Stage) -> bool {
        self.replay = None;
        self.frame = None;
        self.holes.clear();
        let had = lock(&self.desk.picture).take().is_some();
        lock(&self.desk.timeline).take();
        if had {
            self.shared.news.tell();
        }
        // Last: who sees the stage must not see an old picture.
        self.stage(stage);
        false
    }

    fn stage(&self, stage: Stage) {
        let mut before = lock(&self.desk.stage);
        if *before != stage {
            *before = stage;
            drop(before);
            self.shared.news.tell();
        }
    }

    fn fetching(&self, id: HostId) -> Stage {
        if !self.is_online() {
            return Stage::Unreachable;
        }
        let state = self.shared.state();
        let shown = state.hosts.iter().filter(|one| one.id == Some(id));
        let shown = shown.flat_map(|one| one.terminals.iter());
        let one = shown.into_iter().find(|one| one.uid == self.uid);
        one.map_or(Stage::Opening, |one| Stage::Fetching {
            done: one.stored_bytes,
            total: one.offered_bytes,
        })
    }

    /// Whether what is missing may come.
    fn is_online(&self) -> bool {
        let state = self.shared.state();
        // It may be saved under several names, of which one is synced.
        let mut names = state.hosts.iter().filter(|one| one.id == self.id);
        names.any(|one| one.sync.is_live())
    }

    /// Whether more of it is on its way: then looking through all of it waits.
    fn is_coming(&self) -> bool {
        let mut listed = self.listed.iter();
        listed.any(|one| !one.held && !one.useless) && self.is_online()
    }

    fn set_goal(&mut self, wishes: &Wishes) -> bool {
        let Some(goal) = &wishes.goal else {
            return false;
        };
        let at = match goal {
            Goal::At(at) => *at,
            Goal::Place(place, _) => place.at,
        };
        self.quote = match goal {
            Goal::At(_) => None,
            Goal::Place(_, quote) => quote.clone(),
        };
        self.goal = Some(goal.clone());
        self.look_at(at);
        true
    }

    /// Tells the sync what to fetch first.
    fn look_at(&self, at: Moment) {
        self.shared.change(|plan| plan.look_at(self.ticket, at));
    }

    fn obey(&mut self, wishes: &Wishes) -> bool {
        if wishes.generation == self.generation {
            return false;
        }
        self.generation = wishes.generation;
        for _ in 0..wishes.steps.unsigned_abs() {
            if !self.step(wishes.steps > 0) {
                break;
            }
        }
        if let Some(speed) = wishes.speed {
            // At the end, playing starts from the beginning.
            let end = self
                .replay
                .as_ref()
                .is_some_and(|one| self.at >= one.span().to);
            if speed.is_some() && end && hole_at(&self.holes, self.at).is_none() {
                self.goal = self.span().map(|span| Goal::At(span.from));
                self.reach();
            }
            self.speed = speed;
            self.ticked = Instant::now();
        }
        true
    }

    /// The whole recording, with what is not here.
    fn span(&self) -> Option<Stretch> {
        let mut span = self.replay.as_ref()?.span();
        for one in &self.listed {
            span.from = span.from.min(one.from);
            span.to = span.to.max(one.to);
        }
        Some(span)
    }

    /// Goes where the owner wants to be, as far as that is here.
    fn reach(&mut self) {
        let (Some(goal), Some(span)) = (self.goal.clone(), self.span()) else {
            return;
        };
        let Some(replay) = self.replay.as_mut() else {
            return;
        };
        self.frame = None;
        self.skipped = None;
        match &goal {
            Goal::At(at) => {
                self.at = (*at).clamp(span.from, span.to);
                replay.seek(self.at);
            }
            Goal::Place(place, _) => {
                self.at = place.at.clamp(span.from, span.to);
                replay.seek_place(*place);
            }
        }
        // It is tried again when more is here.
        let missing =
            hole_at(&self.holes, self.at).is_some_and(|hole| hole.why == HoleWhy::Fetching);
        if !missing {
            self.goal = None;
        }
        self.stood = Some(goal);
    }

    /// Plays on from the last tick. Returns whether there is something to show.
    fn play(&mut self) -> bool {
        let Some(speed) = self.speed else {
            return false;
        };
        let real = self.ticked.elapsed().min(TICK * CATCH_UP);
        self.ticked = Instant::now();
        if hole_at(&self.holes, self.at).is_some_and(|hole| hole.why == HoleWhy::Fetching)
            && self.is_online()
        {
            // It comes in a moment, and then it goes on.
            return false;
        }
        let Some(end) = self.span().map(|span| span.to) else {
            return false;
        };
        let speed = f64::from(speed);
        let Some(replay) = self.replay.as_mut() else {
            return false;
        };
        let ms = real.as_secs_f64() * 1000. * speed;
        let mut to = self.at.plus(ms.round().max(1.) as u64);
        self.skipped = None;
        // Where something not shown begins or ends is worth a stop as well.
        let at = self.at;
        let edges = self.holes.iter().flat_map(|hole| [hole.from, hole.to]);
        let edge = edges.filter(|edge| *edge > at).min();
        let next = replay.next_change().filter(|next| *next > at);
        let next = [next, edge].into_iter().flatten().min().unwrap_or(end);
        if next.since(at) as f64 > SKIP_MS * speed {
            let lead = (LEAD_MS * speed) as u64;
            let near = Moment(next.0.saturating_sub(lead)).max(at);
            if near > to {
                self.skipped = Some(Stretch { from: at, to: near });
                to = near;
            }
        }
        if replay.advance(to).changed {
            self.frame = None;
        }
        let before = self.at;
        self.stood = None;
        self.goal = None;
        self.at = to.min(end);
        if self.at >= end {
            self.speed = None;
        }
        if before.0 / 1000 != self.at.0 / 1000 {
            self.look_at(self.at);
        }
        true
    }

    /// One change of the screen forwards or back. False at the end.
    fn step(&mut self, forwards: bool) -> bool {
        self.quote = None;
        self.goal = None;
        self.stood = None;
        self.skipped = None;
        self.frame = None;
        let at = self.at;
        if forwards {
            let Some(replay) = self.replay.as_mut() else {
                return false;
            };
            // From where the player is, not from a moment that is not here.
            let Some(mut to) = replay.next_change() else {
                return false;
            };
            let limit = to.plus(LONGEST_STEP_MS);
            replay.advance(to);
            while let Some(next) = replay.next_change()
                && next.since(to) < STEP_MS
                && next < limit
            {
                to = next;
                replay.advance(to);
            }
            self.at = to.max(at);
        } else {
            let to = self.burst_before(at);
            let span = self.span();
            let Some(replay) = self.replay.as_mut() else {
                return false;
            };
            let to = to.or(span.map(|span| span.from)).unwrap_or(at);
            replay.seek(to);
            self.at = to;
        }
        self.look_at(self.at);
        self.at != at
    }

    /// The end of the burst of changes before the one that is shown at `at`.
    fn burst_before(&mut self, at: Moment) -> Option<Moment> {
        let heads = self.replay.as_ref()?.source().heads();
        let last = heads.partition_point(|head| head.first.at <= at);
        // The first one found is what is shown now.
        let mut shown = false;
        for index in (0..last).rev() {
            if self.replay.as_ref()?.source().heads()[index].raw_bytes == 0 {
                continue;
            }
            let bursts = self.bursts_of(index)?;
            for burst in bursts.iter().rev().filter(|burst| burst.from <= at) {
                if shown {
                    return Some(burst.to);
                }
                shown = true;
            }
        }
        None
    }

    fn bursts_of(&mut self, index: usize) -> Option<&[Stretch]> {
        if self.bursts.as_ref().is_none_or(|(of, _)| *of != index) {
            let segment = self.replay.as_mut()?.source_mut().segment(index);
            let mut bursts: Vec<Stretch> = Vec::new();
            for entry in segment.iter().flat_map(|one| one.entries()) {
                let Ok(entry) = entry else { break };
                if !is_visible(&entry) {
                    continue;
                }
                match bursts.last_mut() {
                    Some(last)
                        if entry.at.since(last.to) < STEP_MS
                            && entry.at.since(last.from) < LONGEST_STEP_MS =>
                    {
                        last.to = entry.at;
                    }
                    _ => bursts.push(Stretch {
                        from: entry.at,
                        to: entry.at,
                    }),
                }
            }
            self.bursts = Some((index, bursts));
        }
        self.bursts.as_ref().map(|(_, bursts)| bursts.as_slice())
    }

    fn show(&mut self) {
        let Some(span) = self.span() else {
            return;
        };
        let Some(replay) = &self.replay else {
            return;
        };
        let frame = match &self.frame {
            Some(frame) => Arc::clone(frame),
            None => {
                let frame = Arc::new(picture::frame(&replay.screen().frame()));
                self.marks = match &self.quote {
                    Some(quote) => picture::marks(&frame, quote),
                    None => Arc::default(),
                };
                let inside = self.inside_of_entry();
                let frame = inside.map_or(frame, |(frame, marks)| {
                    self.marks = marks;
                    frame
                });
                self.frame = Some(Arc::clone(&frame));
                frame
            }
        };
        let Some(replay) = &self.replay else {
            return;
        };
        let facts = replay.facts();
        let hole = hole_at(&self.holes, self.at);
        let picture = Picture {
            generation: self.generation,
            frame,
            at: self.at,
            // A link to a moment that is not shown would show another one.
            place: replay
                .place()
                .filter(|_| hole.is_none())
                .map(|place| Place {
                    at: self.at,
                    ..place
                }),
            span,
            playing: self.speed,
            hole,
            gap: replay.gap().copied(),
            title: facts
                .title
                .clone()
                .or_else(|| replay.screen().title().map(Into::into)),
            status: facts.status.clone(),
            program: facts.foreground.as_ref().map(|one| one.name.clone()),
            ended: facts.ended.clone(),
            marks: Arc::clone(&self.marks),
            missed: self.quote.is_some() && self.marks.is_empty(),
            skipped: self.skipped,
        };
        *lock(&self.desk.picture) = Some(Arc::new(picture));
        self.shared.news.tell();
    }

    /// The words that were asked for are not on the screen of their place. The
    /// program may have printed on before anything was drawn.
    fn inside_of_entry(&mut self) -> Option<(Arc<FrameData>, Arc<[Mark]>)> {
        let quote = self.quote.as_ref().filter(|_| self.marks.is_empty())?;
        let Some(Goal::Place(place, _)) = &self.stood else {
            return None;
        };
        let source = self.replay.as_mut()?.source_mut();
        let holds = |head: &yebisu_recall::segment::Head| {
            head.first.seq <= place.seq && place.seq < head.last.seq
        };
        let index = source.heads().iter().position(holds)?;
        let segment = source.segment(index).ok()?;
        within::find(&segment, place.seq, quote)
    }

    fn tell(&mut self) {
        let (Some(span), Some(replay)) = (self.span(), &self.replay) else {
            return;
        };
        self.told = Some(Instant::now());
        self.holes = holes(&self.listed, replay.damages());
        let state = self.shared.state();
        let mut shown = state.hosts.iter().flat_map(|one| one.terminals.iter());
        let shown = shown.find(|one| one.uid == self.uid);
        let record = replay.facts().record.as_ref();
        self.revision += 1;
        let timeline = Timeline {
            revision: self.revision,
            name: match (shown, record) {
                (Some(shown), _) if !shown.name.is_empty() => shown.name.clone(),
                (_, Some(record)) => record.name.clone().unwrap_or_default(),
                _ => String::new(),
            },
            address: record.map(|one| one.address.clone()).unwrap_or_default(),
            span,
            buckets: spread(replay, span).into(),
            gaps: replay.gaps().copied().collect(),
            holes: self.holes.iter().copied().collect(),
            idle: replay.idle(IDLE_MS).into(),
            complete: !self.unread,
        };
        *lock(&self.desk.timeline) = Some(Arc::new(timeline));
        self.shared.news.tell();
    }
}

/// The activity in [`BUCKETS`] parts of `span`, which is longer than what the
/// player has when some of it is still on the host.
fn spread(replay: &Replay<Tape>, span: Stretch) -> Vec<yebisu_recall::replay::Activity> {
    let own = replay.span();
    if own == span {
        return replay.activity(BUCKETS);
    }
    let mut parts = vec![yebisu_recall::replay::Activity::default(); BUCKETS];
    let total = u128::from(span.ms()) + 1;
    let part = |at: Moment| {
        let part = u128::from(at.since(span.from)) * BUCKETS as u128 / total;
        usize::try_from(part).unwrap_or(BUCKETS).min(BUCKETS - 1)
    };
    let (first, last) = (part(own.from), part(own.to));
    let inside = replay.activity(last - first + 1);
    parts[first..=last].copy_from_slice(&inside);
    parts
}

fn is_visible(entry: &Decoded) -> bool {
    match &entry.event {
        Some(Event::Output(bytes)) => !bytes.is_empty(),
        Some(Event::Paint { reason, .. }) => *reason != PaintReason::Keyframe,
        _ => false,
    }
}
