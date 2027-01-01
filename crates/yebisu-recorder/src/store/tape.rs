//! One terminal while it is being recorded: masked, followed on a screen, kept in
//! `live`, and closed into segments.
//!
//! Events wait in the masker for some seconds, then in memory for up to a second,
//! then they are on the disk. A disk that takes nothing is waited for: up to
//! [`MAX_WAITING`] is kept in memory, and beyond that events are refused and
//! the recording says so as soon as it can.

mod cut;
mod hold;
mod late;
pub(super) mod load;
mod looks;

use super::{
    Shared, aside, disk,
    heard::{Claim, Claims},
    live::{self, Content, Live, Mark, Saved, Start},
    meta::{self, Meta},
    shown::Shown,
};
use crate::{
    Error, Result,
    capture::Known,
    journal::Fact,
    mask::{Masker, RULES},
};
use cut::Cutter;
use hold::Hold;
use late::Late;
use looks::Looks;
use std::{
    collections::VecDeque,
    fs::{self, File},
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use yebisu_recall::{
    event_code::Cursor,
    model::{Event, Gap, GapCause, Moment, PaintReason, Record, TerminalUid},
    sealed::{Key, seal},
    segment::{LEVEL, digest},
    sync::{FileInfo, FileName},
};

/// A segment ends after this time.
const MAX_AGE: u64 = 10 * 60 * 1000;
/// Events are on the disk after this time, and safe from a crash of the host
/// after the other. Both leave room for the tick that does it.
const SAVE: Duration = Duration::from_millis(700);
const SYNC: Duration = Duration::from_millis(4_300);
/// More than this is saved at once.
const PLENTY: usize = 64 << 10;
/// Bytes that may wait for the disk: of one terminal, and of all.
const MAX_WAITING: usize = 8 << 20;
const MAX_WAITING_ALL: usize = 64 << 20;
/// A disk that refused is tried again after this time.
const RETRY: Duration = Duration::from_secs(1);
/// The same when everything is saved, and only the segment could not be made.
const RETRY_CLOSE: Duration = Duration::from_secs(30);
/// A screen on which nothing was drawn for this long rests.
pub(super) const QUIET: u64 = 10_000;

/// The recording owes a gap, or the drawing after one. Until that has come
/// nothing is saved: a crash in between would leave entries that look as if
/// nothing were missing before them.
struct Debt {
    /// What the gap will have to cover.
    from: Moment,
    /// The state before, to come back to if it never comes.
    live: Option<Mark>,
    size: (u16, u16),
    record: Record,
}

pub(super) struct Tape {
    pub uid: TerminalUid,
    folder: PathBuf,
    key: Key,
    /// Whether the folder with the key is on the disk.
    at_home: bool,
    pub meta: Meta,
    meta_stale: bool,
    shown: Shown,
    /// Made when the first event comes: it takes much of a terminal's memory.
    masker: Option<Masker>,
    /// The moments of the events that wait in the masker, which measures its
    /// times with a clock that is never set.
    held: VecDeque<Moment>,
    /// The last time given to the masker.
    pushed: Moment,
    masked: u64,
    cutter: Cutter,
    live: Option<Live>,
    /// When its segment was begun or taken up, by the steady clock.
    opened: Moment,
    hold: Option<Hold>,
    /// Where the program works, as far as exclusions go.
    program: String,
    named: Record,
    excluded: bool,
    /// Since when the disk refuses, with nothing lost yet.
    trouble: Option<Moment>,
    /// From when on events are lost.
    dropped: Option<Moment>,
    late: Option<Late>,
    looks: Looks,
    owes: Option<Debt>,
    /// The capture has to learn that something it gave was lost.
    owes_refusal: bool,
    retry: Option<Instant>,
    /// The unfinished segment may not be on the disk.
    doubtful: bool,
    heard: Claims,
    /// No event will follow.
    ending: bool,
    /// Nothing is left to do for it.
    pub over: bool,
    pub forgotten: bool,
    /// The capture asked for it since the recorder started.
    pub seen: bool,
    waiting: usize,
}

impl Tape {
    /// A terminal nobody has recorded before.
    pub fn new(cx: &Shared, uid: TerminalUid) -> Result<Self> {
        let folder = cx.root.terminal(uid);
        let (key, meta) = (Key::generate()?, Meta::default());
        let mut tape = Self::with(cx, uid, folder, key, meta, Shown::new(80, 24));
        // Whether it ran before anybody looked is said with its first drawing.
        tape.incur(Moment(0));
        Ok(tape)
    }

    fn with(
        cx: &Shared,
        uid: TerminalUid,
        folder: PathBuf,
        key: Key,
        meta: Meta,
        mut shown: Shown,
    ) -> Self {
        let hold = meta.paused.map(|since| Hold::new(since, &mut shown));
        Self {
            uid,
            folder,
            key,
            at_home: false,
            named: meta.record.clone(),
            doubtful: false,
            heard: Claims::default(),
            ending: false,
            over: meta.ended,
            meta,
            meta_stale: false,
            shown,
            masker: None,
            held: VecDeque::new(),
            pushed: Moment(0),
            masked: 0,
            cutter: Cutter::default(),
            live: None,
            opened: cx.steady(),
            hold,
            program: String::new(),
            excluded: false,
            trouble: None,
            dropped: None,
            late: None,
            looks: Looks::default(),
            owes: None,
            owes_refusal: false,
            retry: None,
            forgotten: false,
            seen: false,
            waiting: 0,
        }
    }

    pub fn cursor(&self) -> Cursor {
        self.live.as_ref().map_or(self.meta.cursor(), Live::cursor)
    }

    /// Until when a reader finds the recording now. The cursor can be seconds
    /// ahead of it: after a restart entries wait for the drawing they need.
    pub fn stored(&self) -> Moment {
        let live = self.live.as_ref().and_then(Live::saved);
        live.unwrap_or(self.meta.at)
    }

    pub fn known(&mut self, cx: &Shared) -> Known {
        if std::mem::replace(&mut self.seen, true) {
            // Asked a second time: what still waits belongs to what is known.
            let _ = self.flush(cx);
        }
        self.meta_stale |= std::mem::take(&mut self.meta.lost);
        let last = self.cursor();
        let at = self.heard_since(last.at);
        if self.hold.is_none() {
            self.incur(at);
        }
        let (cols, rows) = self.shown.size();
        Known {
            last,
            at,
            tail: self.shown.tail(),
            cols,
            rows,
            ended: self.meta.ended || self.forgotten,
        }
    }

    /// Whether anything was recorded after the last closed segment.
    pub fn has_live(&self) -> bool {
        self.live.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.meta.paused.is_some()
    }

    pub fn is_excluded(&self) -> bool {
        self.excluded
    }

    /// Everything up to `until` is in the events given so far, or declared.
    pub fn heard(&mut self, until: Moment) {
        let is_kept = self.hold.is_none() && self.dropped.is_none() && !self.owes_refusal;
        if is_kept && !self.is_over() {
            let last = self.held.back().copied();
            let until = self.paced(until);
            self.heard.add(until, last.unwrap_or(self.cursor().at));
            self.looks.hear(until);
        }
    }

    /// The same, as far as no crash can take any of it. Only between two syncs.
    pub fn claim(&mut self) -> Claim {
        let torn = self.live.as_ref().is_some_and(Live::is_torn);
        // While a gap or its drawing is owed nothing is saved.
        if self.owes.is_none() && !self.doubtful && !torn {
            let safe = self.live.as_ref().map_or(self.meta.seq, Live::synced);
            let open = self.unsafe_from().into_iter().chain(self.looks.since());
            self.heard.settle(open.min(), safe);
        }
        self.heard.sure()
    }

    /// Where a gap begins after the last event: not before the terminal existed.
    pub(super) fn heard_since(&self, last: Moment) -> Moment {
        let made = self.meta.record.created.min(last);
        let heard = self.heard.until(last).max(made);
        self.looked_until().unwrap_or(heard)
    }

    pub fn heard_until(&self) -> Moment {
        self.heard.sure().until
    }

    /// Nothing more will be recorded of it.
    pub fn is_over(&self) -> bool {
        self.over || self.forgotten
    }

    /// The oldest event that a crash now could take, if there is one.
    pub fn unsafe_from(&self) -> Option<Moment> {
        // What waits for a gap would be said again after a crash.
        let live = self.live.as_ref().filter(|_| self.owes.is_none());
        let live = live.and_then(Live::unsafe_from);
        self.held
            .front()
            .copied()
            .into_iter()
            .chain(live)
            .chain(self.dropped)
            .min()
    }

    // Taking events in.

    pub fn append(&mut self, cx: &Shared, at: Moment, mut event: Event) -> Result<()> {
        if self.forgotten {
            return Ok(());
        }
        if std::mem::take(&mut self.owes_refusal) {
            return Err(Error::NotKept);
        }
        // Since when it was read, not since it came here: on a busy host that is
        // seconds, and what waits is what a kill costs.
        let now = cx.steady_at(at).max(self.pushed);
        let at = self.go_on(at, &mut event);
        self.look_at(cx, at, &event);
        self.pushed = now;
        let clock = self.tells_clock(matches!(event, Event::Output(_) | Event::Paint { .. }));
        let (cols, rows) = self.shown.size();
        let masker = self
            .masker
            .get_or_insert_with(|| Masker::new(cx.rules.clone(), cols, rows));
        for event in [Some(event), clock].into_iter().flatten() {
            self.held.push_back(at);
            masker.push(now, event);
        }
        self.release(cx, now)
    }

    /// Whether an exclusion rule has begun or ceased to apply.
    fn look_at(&mut self, cx: &Shared, at: Moment, event: &Event) {
        match event {
            Event::Record(record) => self.named.clone_from(record),
            Event::Foreground(program) => {
                let cwd = program.as_ref().map(|program| program.cwd.as_str());
                self.program = cwd.unwrap_or_default().to_owned();
            }
            _ => return,
        }
        let excluded = cx.exclude.applies(&self.named, &self.program);
        if excluded != self.excluded {
            self.excluded = excluded;
            if excluded {
                self.hold(cx, at);
                if let Some(hold) = &mut self.hold {
                    hold.ruled = true;
                }
            } else {
                self.unhold(cx, at);
            }
        }
    }

    /// [`Masker::read_up`].
    pub fn read_up(&mut self, until: Moment) -> Option<Moment> {
        self.masker.as_mut()?.read_up(until)
    }

    /// Stores what the masker lets go of at `now`, by the steady clock.
    fn release(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        let now = cx.may_release(now);
        self.let_go(cx, |masker, out| {
            masker.poll(now, &mut |at, event| out(at, event));
        })
    }

    /// Stores everything, finished or not.
    fn flush(&mut self, cx: &Shared) -> Result<()> {
        self.let_go(cx, |masker, out| {
            masker.finish(&mut |at, event| out(at, event));
        })
    }

    fn let_go(
        &mut self,
        cx: &Shared,
        ask: impl FnOnce(&mut Masker, &mut dyn FnMut(Moment, Event)),
    ) -> Result<()> {
        let Some(masker) = &mut self.masker else {
            return Ok(());
        };
        let (held, mut out) = (&mut self.held, Vec::new());
        // They come out one for one, in their order.
        ask(masker, &mut |_, event| {
            out.push((held.pop_front().unwrap_or_default(), event));
        });
        let masked = masker.counts().total();
        self.take(cx, out, masked)
    }

    fn take(&mut self, cx: &Shared, events: Vec<(Moment, Event)>, masked: u64) -> Result<()> {
        let mut new = masked - self.masked;
        self.masked = masked;
        for (at, event) in events {
            let kept = if self.hold.is_some() {
                self.pass(cx, at, event)
            } else {
                self.record(cx, at, event)
            };
            if kept.is_err() {
                self.lose(cx);
                return Err(Error::NotKept);
            }
            if let Some(live) = &mut self.live {
                live.note_masked(std::mem::take(&mut new));
            }
        }
        Ok(())
    }

    /// A gap says what the drawing after it brings back, so the two are saved
    /// together or not at all.
    fn record(&mut self, cx: &Shared, at: Moment, event: Event) -> Result<()> {
        if self.looks_on(cx, &event) {
            return Ok(());
        }
        let pays = matches!(
            event,
            Event::Output(_) | Event::Paint { .. } | Event::Ended { .. }
        );
        if let Event::Gap(gap) = event
            && self.owes.is_none()
            // After a sleep nothing has to be drawn anew.
            && (gap.cause, gap.lines) != (GapCause::HostDown, Some(0))
        {
            // What came before it does not have to wait.
            let _ = self.try_to(cx, Self::save);
            self.incur(gap.from);
        }
        self.put(cx, at, event)?;
        if pays {
            self.owes = None;
        }
        Ok(())
    }

    fn incur(&mut self, from: Moment) {
        self.owes = Some(Debt {
            from,
            live: self.live.as_ref().map(Live::mark),
            size: self.shown.size(),
            record: self.meta.record.clone(),
        });
    }

    /// An event was not kept, so nothing after it can be: what waits would be
    /// drawn on a screen that never was.
    fn lose(&mut self, cx: &Shared) {
        if let Some(debt) = self.owes.take() {
            match (&mut self.live, debt.live) {
                (Some(live), Some(mark)) => live.back_to(mark),
                _ => self.live = None,
            }
            self.meta.record = debt.record;
            let (cols, rows) = debt.size;
            self.shown
                .feed(self.cursor().at, &Event::Size { cols, rows });
            self.weigh(cx);
        }
        self.dropped.get_or_insert(self.cursor().at);
        self.heard.void();
        self.unmask();
    }

    fn unmask(&mut self) {
        self.cutter = Cutter::default();
        self.masker = None;
        self.held.clear();
        self.masked = 0;
    }

    /// Adds one event to the recording. After an error it is not in it.
    fn put(&mut self, cx: &Shared, at: Moment, event: Event) -> Result<()> {
        if self.dropped.is_some() {
            self.mend(cx, at)?;
        }
        match event {
            Event::Record(record) => {
                let same = self.meta.record == *record;
                if !same {
                    self.meta.record = (*record).clone();
                    self.meta_stale = true;
                }
                match self.live {
                    // The segment starts with it.
                    None => self.open(cx, at),
                    Some(_) if same => Ok(()),
                    Some(_) => self.push(cx, at, &Event::Record(record)),
                }
            }
            Event::Size { cols, rows } if (cols, rows) == self.shown.size() => Ok(()),
            Event::Output(bytes) => self.push_parts(cx, at, bytes, Event::Output),
            Event::Paint { reason, bytes } => {
                // It begins with nothing, whatever came before.
                self.cutter = Cutter::default();
                if reason == PaintReason::Redrawn {
                    // A screen alone.
                    self.cutter.cut(&bytes, self.shown.size());
                    return self.push(cx, at, &Event::Paint { reason, bytes });
                }
                self.push_parts(cx, at, bytes, |bytes| Event::Paint { reason, bytes })
            }
            Event::Gap(gap) => {
                self.push(cx, at, &event)?;
                if gap.lines != Some(0) && gap.cause != GapCause::Paused {
                    cx.note(Fact::Loss { uid: self.uid, gap });
                }
                Ok(())
            }
            _ => self.push(cx, at, &event),
        }
    }

    /// Adds output in parts that hold less than a screen of lines, each an event of
    /// the same moment. The history before a drawing is such output, too: nobody
    /// could look at it otherwise.
    fn push_parts(
        &mut self,
        cx: &Shared,
        at: Moment,
        mut bytes: Vec<u8>,
        first: impl FnOnce(Vec<u8>) -> Event,
    ) -> Result<()> {
        let ends = self.cutter.cut(&bytes, self.shown.size());
        let rest = match ends.as_slice() {
            [first, _, ..] => bytes.split_off(*first),
            _ => Vec::new(),
        };
        self.push(cx, at, &first(bytes))?;
        let start = ends.first().copied().unwrap_or(0);
        for (from, to) in ends.iter().zip(ends.iter().skip(1)) {
            let part = rest[from - start..to - start].to_vec();
            self.push(cx, at, &Event::Output(part))?;
        }
        Ok(())
    }

    fn push(&mut self, cx: &Shared, at: Moment, event: &Event) -> Result<()> {
        if self.live.is_none() {
            self.open(cx, at)?;
        }
        let weight = match event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.len(),
            _ => 0,
        };
        self.has_room(cx, weight)?;
        let Some(live) = &mut self.live else {
            return Err(Error::NotKept);
        };
        live.push(at, event)?;
        if self.shown.feed(at, event) {
            self.shown.drawn = cx.steady();
        }
        self.meta.stands.note(event);
        if live.wants_keyframe() && !live.is_full() && self.shown.is_settled() {
            // Without it the segment is only slower to look into.
            let _ = live.push(at, &self.shown.keyframe());
        }
        let (much, full) = (live.waiting() > PLENTY, live.is_full());
        // What fails here stays in memory and is tried again, not at every event.
        let may = self.retry.is_none() && self.owes.is_none();
        if may && full {
            let _ = self.try_to(cx, Self::close);
        } else if may && much {
            let _ = self.try_to(cx, Self::save);
        }
        self.weigh(cx);
        Ok(())
    }

    fn has_room(&self, cx: &Shared, more: usize) -> Result<()> {
        let Some(live) = &self.live else {
            return Ok(());
        };
        let all = cx.waiting.load(Ordering::Relaxed);
        let waits = live.waiting() > 0 && live.waiting() + more > MAX_WAITING;
        if waits || all > MAX_WAITING_ALL || live.is_over(more) {
            Err(Error::NotKept)
        } else {
            Ok(())
        }
    }

    /// Begins a segment.
    fn open(&mut self, cx: &Shared, at: Moment) -> Result<()> {
        if self.meta.seq == 0 && self.meta.next == 0 {
            let at = at.max(self.meta.at);
            (self.meta.first, self.meta.at) = (at, at);
            self.shown = Shown::new(self.meta.record.cols, self.meta.record.rows);
        }
        let mut live = Live::new(Start {
            index: self.meta.next,
            at: self.meta.at,
            seq: self.meta.seq,
            previous: self.meta.digest,
            rules: RULES.to_owned(),
            placed: true,
        });
        let (cols, rows) = self.shown.size();
        live.push(at, &Event::Record(Box::new(self.meta.record.clone())))?;
        live.push(at, &Event::Size { cols, rows })?;
        live.push(at, &self.shown.keyframe())?;
        for event in self.meta.stands.events() {
            live.push(at, &event)?;
        }
        self.live = Some(live);
        self.opened = cx.steady();
        self.weigh(cx);
        Ok(())
    }

    /// Keeps the count of what waits for the disk in all terminals.
    fn weigh(&mut self, cx: &Shared) {
        let now = self.live.as_ref().map_or(0, Live::waiting);
        cx.waiting.fetch_add(now, Ordering::Relaxed);
        cx.waiting.fetch_sub(self.waiting, Ordering::Relaxed);
        self.waiting = now;
    }

    // Bringing them to the disk.

    /// Does something with the disk, and remembers when that fails.
    fn try_to(&mut self, cx: &Shared, act: fn(&mut Self, &Shared) -> Result<()>) -> Result<()> {
        let from = self.cursor().at;
        let done = act(self, cx);
        self.weigh(cx);
        match &done {
            Ok(()) => cx.storage_works(true),
            Err(Error::Recall(_)) => self.give_up_live(cx),
            Err(_) => {
                let waits = self.live.as_ref().is_some_and(|live| live.waiting() > 0);
                if waits {
                    self.trouble.get_or_insert(from);
                }
                self.retry = Some(Instant::now() + if waits { RETRY } else { RETRY_CLOSE });
                cx.storage_works(false);
            }
        }
        done
    }

    fn save(&mut self, cx: &Shared) -> Result<()> {
        if !self.at_home {
            self.settle_in(cx)?;
        }
        if self.meta_stale {
            self.meta
                .save(&*cx.disk, &self.folder, &self.key, self.uid)?;
            self.meta_stale = false;
        }
        let Some(live) = self.live.as_mut().filter(|_| self.owes.is_none()) else {
            return Ok(());
        };
        match live.save(&*cx.disk, &live::path(&self.folder), &self.key, self.uid)? {
            Saved::Whole => {}
            Saved::Lost => {
                self.lose(cx);
                self.owes_refusal = true;
            }
        }
        Ok(())
    }

    /// Makes the folder, whole or not at all: one without a key means that the
    /// terminal was forgotten.
    fn settle_in(&mut self, cx: &Shared) -> Result<()> {
        const WHAT: &str = "a terminal's folder";
        let new = disk::unfinished(&self.folder);
        if new.exists() {
            fs::remove_dir_all(&new).map_err(Error::io(WHAT))?;
        }
        disk::new_folder(&new).map_err(Error::io(WHAT))?;
        self.meta.save(&*cx.disk, &new, &self.key, self.uid)?;
        meta::save_key(&*cx.disk, &new, cx.root.key(), self.uid, &self.key)?;
        fs::rename(&new, &self.folder)
            .and_then(|()| disk::sync_folder_of(&self.folder))
            .map_err(Error::io(WHAT))?;
        self.at_home = true;
        self.meta_stale = false;
        Ok(())
    }

    /// Makes a segment of what is in `live`.
    fn close(&mut self, cx: &Shared) -> Result<()> {
        if self.dropped.is_none() {
            self.tell_looks(cx);
        }
        self.save(cx)?;
        let Some(live) = self.live.as_ref().filter(|_| self.owes.is_none()) else {
            return Ok(());
        };
        // One at a time: each takes some tens of megabytes for some tens of
        // milliseconds.
        let one = cx.closing();
        let path = live::path(&self.folder);
        let content = live.read_back(&path, &self.key, self.uid)?;
        let index = content.start.index;
        let cursor = content.cursor();
        let from = content.entries.first().map_or(cursor.at, |entry| entry.at);
        let plain = content.build(self.uid, cx.root.host())?.finish(LEVEL)?;
        let info = FileInfo {
            name: FileName::Segment {
                uid: self.uid,
                index,
            },
            len: plain.len() as u64,
            sha256: digest(&plain),
            from,
            to: cursor.at,
        };
        let sealed = seal(&self.key, &meta::segment_label(self.uid, index), &plain)?;
        drop(plain);
        disk::replace(
            &*cx.disk,
            &self.folder.join(meta::segment_name(index)),
            &sealed,
        )
        .map_err(Error::io("a segment"))?;
        drop(one);
        // From here on the segment counts, and `live` is left over.
        self.live = None;
        self.doubtful = false;
        self.meta.at = cursor.at;
        self.meta.seq = cursor.seq;
        self.meta.next = index + 1;
        self.meta.digest = Some(info.sha256);
        self.meta_stale = true;
        cx.catalog().added(info);
        let saved = self.meta.save(&*cx.disk, &self.folder, &self.key, self.uid);
        self.meta_stale = saved.is_err();
        // A new one takes its place, and a start removes it.
        let _ = disk::remove(&path);
        saved
    }

    /// Closes the segment before its time, for somebody who waits for its file.
    /// One that was begun a moment ago would not be worth a file.
    pub fn close_early(&mut self, cx: &Shared) -> Result<()> {
        const YOUNG: u64 = 20_000;
        let began = self.live.as_ref().and_then(|live| live.began);
        let is_old = began.is_some_and(|began| cx.now().since(began) >= YOUNG);
        if !is_old || self.over || self.forgotten {
            return Ok(());
        }
        self.try_to(cx, Self::close)
    }

    /// `live` does not read back, or no segment can be made of it. It is put aside
    /// for whoever wants to look, and the recording goes on after what can still
    /// be read of it.
    fn give_up_live(&mut self, cx: &Shared) {
        let Some(live) = &self.live else {
            return;
        };
        let written_to = live.written_to();
        let path = live::path(&self.folder);
        aside::copy_live(cx, self.uid, self.meta.next);
        let bytes = live::read(&path).unwrap_or_default();
        // One that is whole failed for another reason, and would again.
        let whole = Content::read(&self.key, self.uid, &bytes)
            .is_ok_and(|content| content.cursor() == written_to);
        let content = (!whole)
            .then(|| load::salvage(self.uid, &self.folder, &self.key, &self.meta, &bytes))
            .flatten();
        self.lose(cx);
        self.live = None;
        if let Some(content) = content {
            load::note_gaps(cx, self.uid, &content);
            self.shown = Shown::after(&content.entries);
            self.live = Live::resume(&path, content).ok();
        }
        if self.live.is_none() {
            // A start would find it again.
            let _ = disk::remove(&path);
        }
        self.weigh(cx);
        self.dropped = Some(self.cursor().at);
        self.owes_refusal = true;
    }

    /// After the disk refused: saves what waits, and says what that cost. A gap
    /// that was owed before goes into this one, and is owed from here on.
    fn mend(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        let owed = self.owes.take().map(|debt| debt.from);
        let mended = self.mend_all(cx, now);
        if let Some(from) = owed {
            self.incur(if mended.is_ok() { now } else { from });
        }
        mended
    }

    fn mend_all(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        if self.retry.is_some_and(|at| at > Instant::now()) {
            return Err(Error::NotKept);
        }
        self.retry = None;
        self.try_to(cx, Self::save)?;
        let (from, lines) = match (self.dropped, self.trouble) {
            (Some(from), _) => (from, None),
            (None, Some(from)) => (from, Some(0)),
            (None, None) => return Ok(()),
        };
        if self.live.is_none() {
            self.open(cx, now)?;
        }
        let Some(live) = &mut self.live else {
            return Err(Error::NotKept);
        };
        let gap = Gap {
            cause: GapCause::StorageFull,
            from,
            to: now.max(from),
            lines,
        };
        let mark = live.mark();
        live.push(now, &Event::Gap(gap))?;
        if let Err(error) = self.try_to(cx, Self::save) {
            if let Some(live) = &mut self.live {
                live.back_to(mark);
            }
            self.weigh(cx);
            return Err(error);
        }
        self.trouble = None;
        self.dropped = None;
        self.retry = None;
        if lines.is_none() {
            cx.note(Fact::Loss { uid: self.uid, gap });
        }
        Ok(())
    }

    /// What time brings about. Returns a file that has to be synced.
    pub fn tick(&mut self, cx: &Shared, now: Moment) -> Option<Arc<File>> {
        if self.over || self.forgotten {
            return None;
        }
        if self.release(cx, cx.steady()).is_err() {
            // The next event is refused, so that the capture draws anew.
            self.owes_refusal = true;
        }
        if self.owes.is_none() && self.retry.is_none_or(|at| at <= Instant::now()) {
            self.retry = None;
            self.end_looks(cx);
            self.work_off(cx, self.paced(now));
        }
        let live = self.live.as_mut()?;
        live.unsynced_since()
            .filter(|since| since.elapsed() >= SYNC)?;
        live.sync()
    }

    /// Whatever the disk has to do. An error is remembered by what fails, and
    /// tried again.
    fn work_off(&mut self, cx: &Shared, now: Moment) {
        if self.trouble.is_some() || self.dropped.is_some() {
            let _ = self.mend(cx, now);
        } else if self.ending {
            self.end_now(cx);
        } else if let Some(live) = &self.live {
            // By either clock: one can be set back, and the other knows nothing of
            // the time before a start.
            let old = live.began.is_some_and(|began| now.since(began) >= MAX_AGE)
                || cx.steady().since(self.opened) >= MAX_AGE;
            if old || self.doubtful {
                let _ = self.try_to(cx, Self::close);
            } else if live.is_torn() || live.waits_since().is_some_and(|at| at.elapsed() >= SAVE) {
                let _ = self.try_to(cx, Self::save);
            }
        }
    }

    /// Everything given so far goes to the disk, as far as it takes it. Returns
    /// a file that has to be synced.
    pub fn settle(&mut self, cx: &Shared, now: Moment, all: bool) -> Option<Arc<File>> {
        if self.over || self.forgotten {
            return None;
        }
        let released = if all {
            self.flush(cx)
        } else {
            self.release(cx, cx.steady())
        };
        if released.is_err() {
            self.owes_refusal = true;
        }
        if all {
            self.tell_looks(cx);
        }
        if self.owes.is_none() {
            let _ = if self.trouble.is_some() || self.dropped.is_some() {
                self.retry = None;
                self.mend(cx, self.paced(now))
            } else {
                self.try_to(cx, Self::save)
            };
        }
        self.live.as_mut()?.sync()
    }

    /// Since when nothing was drawn on a screen that takes much memory. Output
    /// can wait to be drawn, and the screen rests meanwhile.
    pub fn quiet_since(&self) -> Option<Moment> {
        let held = self.hold.as_ref().is_some_and(Hold::is_awake);
        (self.shown.is_awake() || held).then_some(self.shown.drawn)
    }

    /// Gives back the memory of its screens until something is drawn again.
    pub fn rest(&mut self) {
        self.shown.rest();
        if let Some(hold) = &mut self.hold {
            hold.rest();
        }
    }

    /// The system could not bring written bytes to the disk, and does not try
    /// again. They can still be read now, so they go into a segment, a new file.
    pub fn doubt(&mut self) {
        if let Some(live) = &mut self.live {
            live.doubt();
            self.doubtful = true;
        }
    }

    /// Segments below this number were removed on purpose.
    pub fn keep_from(&mut self, cx: &Shared, below: u32) -> Result<()> {
        self.meta.kept_from = below.max(self.meta.kept_from);
        self.meta_stale = true;
        self.try_to(cx, Self::save)
    }

    // Ending and forgetting.

    /// No event will follow.
    pub fn end(&mut self, cx: &Shared) {
        if self.over || self.forgotten {
            return;
        }
        // What this loses is declared like any other loss.
        let _ = self.flush(cx);
        self.owes = None;
        self.ending = true;
        if self.trouble.is_none() && self.dropped.is_none() {
            self.end_now(cx);
        }
    }

    fn end_now(&mut self, cx: &Shared) {
        if self.try_to(cx, Self::close).is_err() || self.dropped.is_some() {
            return;
        }
        self.meta.ended = true;
        self.meta_stale = true;
        self.over = self.try_to(cx, Self::save).is_ok();
    }

    /// Says that nobody has seen the terminal since the recorder started.
    pub fn lost_sight(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        let from = self.heard_since(self.cursor().at);
        let gap = Gap {
            cause: if cx.booted.is_some_and(|booted| booted > from) {
                GapCause::HostDown
            } else {
                GapCause::RecorderDown
            },
            from,
            to: now.max(from),
            lines: None,
        };
        self.put(cx, now, Event::Gap(gap))?;
        self.meta.lost = true;
        self.meta_stale = true;
        self.try_to(cx, Self::close)
    }

    /// The host slept: nothing ran, and nothing is missing.
    pub fn slept(&mut self, cx: &Shared, from: Moment, to: Moment) {
        let gap = Event::Gap(Gap {
            cause: GapCause::HostDown,
            from,
            to,
            lines: Some(0),
        });
        // In order with the output that still waits.
        if self.seen && !self.over && self.append(cx, to, gap).is_err() {
            self.owes_refusal = true;
        }
    }

    /// Nothing of it stays in memory, and nothing more is written.
    pub fn forget(&mut self, cx: &Shared) {
        self.forgotten = true;
        self.live = None;
        self.hold = None;
        self.looks = Looks::default();
        self.unmask();
        self.shown = Shown::new(80, 24);
        self.shown.rest();
        self.meta = Meta::default();
        self.named = Record::default();
        self.program.clear();
        self.weigh(cx);
    }
}

#[cfg(test)]
#[path = "tape_tests.rs"]
mod tests;
