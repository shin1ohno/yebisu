//! One terminal from the first sight of it to its end: what has been recorded,
//! which stream it comes from, and what an interruption has cost.

use super::{
    Known, Shared, Sink,
    ending::Rest,
    facts::Facts,
    overlap::{Tail, Text},
    screen::Screen,
    second::Second,
};
use crate::core::{
    link::{ALL_HISTORY, Channel, Core, Opening, Seat},
    paint::{Detector, Drawing, Piece},
    wire::{self, Attached, End, Refusal},
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason, Record, TerminalUid};

/// How much history to ask for. A first paint above 4 MiB (many colours) never
/// arrives, so less is asked for the next time.
const HISTORY: [u32; 4] = [ALL_HISTORY, 1200, 300, 0];
/// A paint comes in one burst. After this what looks like the start of one is
/// taken for output, or a program that shows another core's terminal would not
/// be recorded while it prints; a trailer that comes later still counts.
const BURST: Duration = Duration::from_millis(300);
/// A first paint may be large. It has failed when nothing more came for so long.
const STUCK: Duration = Duration::from_secs(5);
/// History is asked for at most this often: it costs the core some milliseconds
/// during which every program waits.
const AGAIN: Duration = Duration::from_secs(1);
/// How long a sink that refused is left alone, doubling up to a minute.
const REFUSED: Duration = Duration::from_secs(5);
const REFUSED_MOST: Duration = Duration::from_secs(60);
/// An attach that is not answered for so long is asked for again.
const UNANSWERED: Duration = Duration::from_secs(30);
/// An unchanged screen with next to no text proves something only for so long.
const BRIEF: u64 = 10_000;

/// What a terminal needs of its surroundings while one item is worked through.
pub(super) struct Desk<'a> {
    pub sink: &'a mut dyn Sink,
    pub core: Option<&'a Core>,
    pub shared: &'a Shared,
    pub at: Moment,
    /// Texts being read from the core.
    pub reading: &'a mut usize,
}

impl Desk<'_> {
    pub fn leave(&self, channel: Channel) {
        if let Some(core) = self.core {
            // An error means that the connection has ended, and the stream with it.
            let _ = core.link.leave(channel);
        }
    }

    pub fn count(&self, counter: impl FnOnce(&super::Counters) -> &std::sync::atomic::AtomicU64) {
        counter(&self.shared.counters).fetch_add(1, Ordering::Relaxed);
    }
}

/// A stream this terminal is read from.
pub(super) struct Stream {
    pub channel: Channel,
    pub detector: Detector,
    pub guest: bool,
    /// Its size changes come in order with its output.
    pub sizes: bool,
    pub painted: bool,
    /// Another stream was asked for because this one lost something.
    pub stale: bool,
    pub heard: Moment,
    pub arrived: Instant,
    /// Since when bytes are held back that may start a paint.
    holding: Option<Instant>,
    /// Since when the reader was held up, and what has come since: the core
    /// sends at most its window and the socket's buffer before it waits.
    held_up: Option<(Moment, usize)>,
}

/// What may still be under way when the reader comes back.
const UNDER_WAY: usize = 1 << 20;

impl Stream {
    pub fn new(channel: Channel, guest: bool, sizes: bool, at: Moment) -> Self {
        Self {
            channel,
            detector: Detector::opening(),
            guest,
            sizes,
            painted: false,
            stale: false,
            heard: at,
            arrived: Instant::now(),
            holding: None,
            held_up: None,
        }
    }

    fn arrive(&mut self, bytes: usize) {
        self.arrived = Instant::now();
        self.held_up = self
            .held_up
            .map(|(from, before)| (from, before + bytes))
            .filter(|(_, so_far)| *so_far <= UNDER_WAY);
    }

    /// The last moment at which nothing was missing yet for certain.
    fn whole_until(&self) -> Moment {
        self.held_up
            .map_or(self.heard, |(from, _)| from.min(self.heard))
    }
}

/// An interruption that has not been accounted for yet.
pub(super) struct Lost {
    pub cause: GapCause,
    pub from: Moment,
    /// What was recorded last; `None` when nothing was.
    pub tail: Option<Tail>,
}

/// Line feeds seen, to hold against the core's own count.
#[derive(Default)]
pub(super) struct Count {
    /// At most so many: in text that came back from history a wrapped row
    /// counts as one.
    pub most: u64,
    /// The count covers the program's whole life, and no loss was declared.
    pub whole: bool,
}

/// What a paint means after what was recorded before it.
struct Account {
    gap: Option<(GapCause, Moment, Option<u64>)>,
    reason: PaintReason,
    /// Rows of its history that are recorded already.
    known: usize,
    count: Count,
}

pub(super) struct Tracked {
    pub uid: TerminalUid,
    pub address: String,
    pub created: Moment,
    pub facts: Facts,
    pub size: (u16, u16),
    /// The recording knows of this size.
    sized: bool,
    /// The moment of the last event kept.
    pub last: Moment,
    /// The sink has accepted the first event.
    begun: bool,
    /// Seen from its first moment, so that nothing came before.
    prompt: Option<Moment>,
    /// The recorded screen; `None` until something was drawn.
    pub screen: Option<Screen>,
    /// The recording says what the program showed, or that nobody knows.
    pub shown: bool,
    pub main: Option<Stream>,
    pub second: Option<Second>,
    /// A stream was asked for and not answered yet.
    asked: Option<Instant>,
    history: usize,
    /// When to ask for a stream again.
    reopen: Option<Instant>,
    /// When history was last asked for because something was lost.
    again: Option<Instant>,
    pub lost: Option<Lost>,
    pub count: Count,
    /// How the program ended, and whether that is the terminal's end too.
    pub end: Option<(End, bool)>,
    pub rest: Rest,
    /// The end of the last program is recorded. A kept terminal goes on with
    /// another one.
    pub over: bool,
    pub done: bool,
    /// The sink refused an event; until then nothing is given to it.
    refused: Option<Instant>,
    patience: Duration,
    /// The screen changed since it was last compared with the core's.
    pub touched: bool,
    /// It was resized since the core last drew it: the two emulators move rows
    /// differently.
    pub resized: bool,
    /// When the screen was last known to be the core's.
    pub verified: Moment,
    pub checked: Instant,
    /// No second stream before this.
    pub paused: Option<Instant>,
    /// The size changed while this core ran, so whoever set it leads or has left
    /// it at the headless size: an observer moves nothing any more.
    pub led: bool,
}

impl Tracked {
    /// A terminal seen for the first time by this run of the recorder.
    /// `prompt`: at the moment it was made.
    pub fn new(uid: TerminalUid, record: Record, prompt: bool) -> Self {
        let created = record.created;
        Self {
            uid,
            address: record.address.clone(),
            created,
            size: (record.cols, record.rows),
            sized: false,
            facts: Facts::new(record),
            last: Moment(0),
            begun: false,
            prompt: prompt.then_some(created),
            screen: None,
            shown: false,
            main: None,
            second: None,
            asked: None,
            history: 0,
            reopen: None,
            again: None,
            lost: None,
            count: Count::default(),
            end: None,
            rest: Rest::Unread,
            over: false,
            done: false,
            refused: None,
            patience: REFUSED,
            touched: false,
            resized: false,
            verified: created,
            checked: Instant::now(),
            paused: None,
            led: false,
        }
    }

    /// Joins what is recorded already, or starts a recording. False when there
    /// is nothing left to record.
    pub fn begin(&mut self, desk: &mut Desk<'_>) -> bool {
        let known = match desk.sink.known(self.uid) {
            Ok(Some(known)) if known.ended => {
                self.done = true;
                return false;
            }
            Ok(known) => known,
            Err(_) => {
                self.refuse(desk);
                return true;
            }
        };
        if let Some(known) = known {
            self.resume(known, desk.shared.booted);
        } else if self.prompt.is_none() {
            self.lost = Some(Lost {
                cause: GapCause::BeforeRecording,
                from: self.created,
                tail: None,
            });
        }
        let record = self.facts.record.clone();
        self.begun = self.note(desk, record) && self.put_size(desk);
        true
    }

    fn resume(&mut self, known: Known, booted: Option<Moment>) {
        self.prompt = None;
        self.facts.forget();
        self.last = known.last.at;
        let from = known.at.max(known.last.at);
        let mut text = Text::default();
        for line in &known.tail {
            text.row(line);
        }
        let tail = Tail {
            screen: text.rows().saturating_sub(usize::from(known.rows)),
            below: 0,
            text,
            masked: true,
        };
        self.lost = Some(Lost {
            cause: if booted.is_some_and(|booted| booted > from) {
                GapCause::HostDown
            } else {
                GapCause::RecorderDown
            },
            from,
            tail: Some(tail),
        });
    }

    /// Gives an event to the sink. False when it was not kept.
    pub fn put(&mut self, desk: &mut Desk<'_>, event: Event) -> bool {
        if self.refused.is_some() {
            return false;
        }
        let at = desk.at.max(self.last);
        if desk.sink.append(self.uid, at, event).is_err() {
            desk.count(|c| &c.refused);
            self.refuse(desk);
            return false;
        }
        desk.count(|c| &c.events);
        self.last = at;
        true
    }

    pub fn gap(&mut self, desk: &mut Desk<'_>, gap: Gap) -> bool {
        let kept = self.put(desk, Event::Gap(gap));
        if kept {
            desk.count(|c| {
                if gap.lines == Some(0) {
                    &c.covered
                } else {
                    &c.gaps
                }
            });
        }
        kept
    }

    /// Leaves the terminal alone until the sink may take it again. What it
    /// keeps on doing until then is an interruption like any other.
    fn refuse(&mut self, desk: &mut Desk<'_>) {
        self.lose(GapCause::StorageFull, self.last.max(self.created));
        if let Some(main) = self.main.take() {
            desk.leave(main.channel);
        }
        self.drop_second(desk);
        // Of a program that has ended the rest is read once more, and of what
        // else is known nobody can say any more what the recording has.
        self.rest = Rest::Unread;
        self.facts.forget();
        self.sized = false;
        self.refused = Some(Instant::now() + self.patience);
        self.patience = (self.patience * 2).min(REFUSED_MOST);
    }

    /// Lets a test go on without waiting for [`REFUSED`].
    #[cfg(test)]
    pub fn recover(&mut self) {
        self.refused = self.refused.map(|_| Instant::now());
    }

    /// Something may be missing from `from` on. An earlier interruption that is
    /// still open covers it.
    pub fn lose(&mut self, cause: GapCause, from: Moment) {
        if self.lost.is_none() {
            let tail = self.screen.as_mut().map(Screen::tail);
            self.lost = Some(Lost { cause, from, tail });
        }
    }

    /// Whether its program is there to be watched, as far as is known.
    pub fn runs(&self) -> bool {
        self.end.is_none() && !self.over
    }

    pub fn is_asking(&self) -> bool {
        self.asked.is_some()
    }

    /// The reader has asked for its stream.
    pub fn expect(&mut self) {
        self.asked = Some(Instant::now());
    }

    /// Asks for a stream to record from.
    pub fn open(&mut self, desk: &mut Desk<'_>) {
        self.reopen = None;
        let Some(core) = desk.core.filter(|_| self.runs()) else {
            return;
        };
        let history = HISTORY[self.history.min(HISTORY.len() - 1)];
        let seat = self.seat(core);
        if core
            .attach(&self.address, seat, history, Opening::Again)
            .is_ok()
        {
            self.asked = Some(Instant::now());
        }
    }

    pub fn attached(
        &mut self,
        desk: &mut Desk<'_>,
        generation: u32,
        guest: bool,
        result: Result<Box<Attached>, Refusal>,
    ) {
        self.asked = None;
        match result {
            Ok(attached) => {
                let channel = Channel {
                    generation,
                    number: attached.channel,
                };
                if let Some(old) = self.main.take() {
                    desk.leave(old.channel);
                    if old.painted && !old.stale {
                        // Asked for twice. The history joins the two.
                        self.lose(GapCause::LinkLost, old.heard);
                    }
                }
                if self.refused.is_some() {
                    desk.leave(channel);
                    return;
                }
                let stream = Stream::new(channel, guest, attached.size_control, desk.at);
                self.main = Some(stream);
                self.resize(desk, attached.terminal.cols, attached.terminal.rows);
                self.know(desk, &attached.terminal);
            }
            // The events say how it ended, and `rest` reads what it left.
            Err(refusal) if refusal.is("finished") => self.main = None,
            Err(refusal) if refusal.is("not_found") => {
                self.main = None;
                self.rest = Rest::Gone;
            }
            // Kept, and its shell is not there yet: `restarted` will come.
            Err(refusal) if refusal.is("unavailable") => self.main = None,
            Err(_) => self.reopen = Some(Instant::now() + UNANSWERED),
        }
    }

    /// The reader was held up since `from`.
    pub fn away(&mut self, from: Moment) {
        if let Some(main) = &mut self.main {
            main.held_up = Some((from, 0));
        }
    }

    pub fn data(&mut self, desk: &mut Desk<'_>, channel: Channel, bytes: &[u8]) {
        if self.second.as_ref().is_some_and(|s| s.is_on(channel)) {
            self.second_data(desk, bytes);
            return;
        }
        let Some(main) = self.main.as_mut().filter(|main| main.channel == channel) else {
            return;
        };
        main.arrive(bytes.len());
        if main.stale {
            return;
        }
        let mut pieces = Vec::new();
        main.detector.feed(bytes, &mut pieces);
        main.holding = match main.holding {
            _ if !main.detector.holds() => None,
            None => Some(Instant::now()),
            since => since,
        };
        if let Some(second) = &mut self.second {
            second.beside(bytes);
        }
        self.pieces(desk, pieces);
        if let Some(main) = &mut self.main {
            main.heard = desk.at;
        }
    }

    fn pieces(&mut self, desk: &mut Desk<'_>, pieces: Vec<Piece>) {
        for piece in pieces {
            let Some(main) = self.main.as_ref().filter(|main| !main.stale) else {
                return;
            };
            match piece {
                Piece::Output(bytes) if main.painted => self.output(desk, bytes),
                // Without a first paint there is nothing to draw on.
                Piece::Output(_) => {}
                Piece::Paint(paint) if main.painted => self.behind(desk, &paint),
                Piece::Paint(paint) => self.settle(desk, &paint),
                Piece::Unpainted => self.unpainted(desk),
                Piece::LatePaint => {
                    let from = main.whole_until();
                    self.lose(GapCause::FellBehind, from);
                    self.replace(desk);
                }
            }
        }
    }

    fn output(&mut self, desk: &mut Desk<'_>, bytes: Vec<u8>) {
        // First the sink, then the screen: after a refusal the screen is what
        // was recorded.
        if !self.put(desk, Event::Output(bytes.clone())) {
            return;
        }
        self.count.most += bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
        if let Some(screen) = &mut self.screen {
            screen.feed(&bytes);
        }
        self.touched = true;
    }

    /// The first paint was larger than the core keeps for a viewer.
    fn unpainted(&mut self, desk: &mut Desk<'_>) {
        if self.history + 1 < HISTORY.len() {
            self.history += 1;
            self.replace(desk);
        } else {
            // Not even the screen alone arrives. Go on from an empty one.
            self.settle(desk, b"");
        }
    }

    /// The core dropped or withheld output and drew the screen instead. With
    /// history it may still turn out that nothing is missing.
    fn behind(&mut self, desk: &mut Desk<'_>, paint: &[u8]) {
        let from = self.main.as_ref().map_or(desk.at, Stream::whole_until);
        self.lose(GapCause::FellBehind, from);
        self.drop_second(desk);
        let mut drawn = Screen::new(self.size.0, self.size.1);
        drawn.feed(paint);
        // The core has no history for a full screen, and asking costs it time.
        let asks = !drawn.is_full_screen() && self.again.is_none_or(|at| at.elapsed() > AGAIN);
        if asks && desk.core.is_some() {
            self.again = Some(Instant::now());
            self.replace(desk);
        } else {
            self.settle(desk, paint);
        }
    }

    /// Gives up the main stream for a new one with history.
    fn replace(&mut self, desk: &mut Desk<'_>) {
        if let Some(main) = &mut self.main {
            main.stale = true;
        }
        self.drop_second(desk);
        self.open(desk);
    }

    /// The core's drawing takes the place of the screen. What was lost before
    /// it is accounted for here.
    fn settle(&mut self, desk: &mut Desk<'_>, paint: &[u8]) {
        let mut screen = Screen::new(self.size.0, self.size.1);
        screen.feed(paint);
        let drawing = Drawing::read(paint);
        let account = self.account(desk, &mut screen, &drawing, !paint.is_empty());
        let to = desk.at;
        let gap = account.gap.map(|(cause, from, lines)| Gap {
            cause,
            from: from.min(to),
            to,
            lines,
        });
        let paint = Event::Paint {
            reason: account.reason,
            bytes: drawing.without(account.known),
        };
        let lost = self.lost.take();
        if !(gap.is_none_or(|gap| self.gap(desk, gap))
            && self.put_size(desk)
            && self.put(desk, paint))
        {
            // The refusal has opened an interruption; an older one covers it.
            self.lost = lost.or(self.lost.take());
            return;
        }
        if let Some(main) = &mut self.main {
            main.painted = true;
        }
        self.count = account.count;
        self.patience = REFUSED;
        self.prompt = None;
        self.redrawn(screen, to);
    }

    /// The recorded screen is the one the core drew at `at`.
    pub fn redrawn(&mut self, screen: Screen, at: Moment) {
        self.screen = Some(screen);
        self.shown = true;
        self.touched = false;
        self.resized = false;
        self.verified = at;
        self.checked = Instant::now();
    }

    /// Weighs a paint against what was recorded before it.
    fn account(
        &self,
        desk: &Desk<'_>,
        screen: &mut Screen,
        drawing: &Drawing<'_>,
        drawn: bool,
    ) -> Account {
        // Rows above the cursor have ended, each in a line feed or in a wrap.
        let ended = drawing.history() + screen.cursor();
        // A full screen hides what is behind it.
        let shows_all = drawn && !screen.is_full_screen();
        match &self.lost {
            None => {
                // Seen from the start: only rows that left the history are gone.
                let sure = desk.core.map_or(0, |c| c.settings().sure_rows(self.size.0));
                let whole = shows_all && drawing.history() < sure.max(1);
                let from = self.prompt.unwrap_or(self.created);
                Account {
                    gap: (!whole).then_some((GapCause::BeforeRecording, from, None)),
                    reason: PaintReason::Attached,
                    known: 0,
                    count: Count {
                        most: ended as u64,
                        whole,
                    },
                }
            }
            Some(Lost {
                cause,
                from,
                tail: None,
            }) => Account {
                gap: Some((*cause, *from, None)),
                reason: PaintReason::Attached,
                known: 0,
                count: Count::default(),
            },
            Some(Lost {
                cause,
                from,
                tail: Some(tail),
            }) => {
                let mut theirs = Text::default();
                (0..drawing.history()).for_each(|row| theirs.row(&drawing.row(row)));
                screen.draw(&mut theirs);
                let found = tail.find(&theirs, desk.at.since(*from) < BRIEF);
                let proven = found.proven && shows_all;
                let new = ended.saturating_sub(found.last + tail.below);
                Account {
                    gap: Some((*cause, *from, proven.then_some(0))),
                    reason: match (*cause == GapCause::FellBehind, proven) {
                        (true, true) => PaintReason::Redrawn,
                        (true, false) => PaintReason::FellBehind,
                        (false, _) => PaintReason::AttachedAgain,
                    },
                    known: found.known.min(drawing.history()),
                    count: Count {
                        most: self.count.most + new as u64,
                        whole: self.count.whole && proven,
                    },
                }
            }
        }
    }

    pub fn resize(&mut self, desk: &mut Desk<'_>, cols: u16, rows: u16) {
        if (cols, rows) == self.size || cols == 0 || rows == 0 {
            return;
        }
        self.size = (cols, rows);
        self.sized = false;
        self.drop_second(desk);
        if self.put_size(desk)
            && let Some(screen) = &mut self.screen
        {
            screen.resize(cols, rows);
            self.resized = true;
            self.touched = true;
        }
    }

    /// Records the size unless the recording has it. False when it was not kept.
    pub fn put_size(&mut self, desk: &mut Desk<'_>) -> bool {
        let (cols, rows) = self.size;
        self.sized = self.sized || self.put(desk, Event::Size { cols, rows });
        self.sized
    }

    /// A kept terminal has a new program on a new screen.
    pub fn restarted(&mut self, desk: &mut Desk<'_>, listed: &wire::Terminal) {
        self.conclude(desk);
        if self.lost.is_some() {
            self.declare(desk);
        }
        self.end = None;
        self.rest = Rest::Unread;
        self.over = false;
        self.main = None;
        self.screen = None;
        self.shown = false;
        self.prompt = Some(desk.at);
        self.know(desk, listed);
        self.expect();
    }

    pub fn closed(&mut self, desk: &mut Desk<'_>, channel: Channel, end: Option<End>) {
        if self.second.as_ref().is_some_and(|s| s.is_on(channel)) {
            self.second = None;
            return;
        }
        if self
            .main
            .as_ref()
            .is_none_or(|main| main.channel != channel)
        {
            return;
        }
        self.flush(desk);
        let painted = self.main.take().is_some_and(|main| main.painted);
        self.drop_second(desk);
        match end {
            Some(end) => {
                let last = end.finished_ms.is_some();
                self.end.get_or_insert((end, last));
            }
            // The core has no reason to end a stream without one.
            None => {
                self.lose(GapCause::LinkLost, desk.at);
                self.reopen = Some(Instant::now() + AGAIN);
            }
        }
        if !painted && self.lost.is_none() && !self.shown {
            self.unseen();
        }
    }

    /// Nothing of it was seen while it ran.
    pub fn unseen(&mut self) {
        self.lost = Some(Lost {
            cause: GapCause::BeforeRecording,
            from: self.created,
            tail: None,
        });
    }

    /// A core lists it after a connection was made, or after it dropped events.
    /// `asked`: the reader has asked for its stream.
    pub fn listed(&mut self, desk: &mut Desk<'_>, listed: &wire::Terminal, asked: bool) {
        if listed.has_program() {
            if self.over || self.end.is_some() {
                // It got a new program while nobody listened.
                self.restarted(desk, listed);
                let from = self.last;
                self.lost.get_or_insert(Lost {
                    cause: GapCause::LinkLost,
                    from,
                    tail: None,
                });
            }
            self.know(desk, listed);
            if asked {
                self.expect();
            } else if self.main.is_none() && !self.is_asking() {
                self.open(desk);
            }
        } else if !self.over && self.end.is_none() {
            let end = End {
                exit_code: listed.exit_code,
                signal: listed.signal,
                reason: listed.reason.clone().unwrap_or_default(),
                finished_ms: listed.finished_ms,
            };
            self.end = Some((end, !listed.is_live()));
            self.advance(desk);
        }
    }

    /// Bytes held back as the possible start of a paint are the program's.
    pub fn flush(&mut self, desk: &mut Desk<'_>) {
        let mut pieces = Vec::new();
        if let Some(main) = self.main.as_mut().filter(|main| !main.stale)
            && !main.detector.is_opening()
        {
            main.detector.settle(&mut pieces);
            main.holding = None;
        }
        self.pieces(desk, pieces);
    }

    /// The reader's queue was full and the stream is closed.
    pub fn dropped(&mut self, desk: &mut Desk<'_>, channel: Channel) {
        if self.second.as_ref().is_some_and(|s| s.is_on(channel)) {
            self.second = None;
        } else if let Some(main) = self.main.take_if(|main| main.channel == channel) {
            self.lose(GapCause::FellBehind, main.heard);
            self.drop_second(desk);
            self.again = Some(Instant::now());
            self.reopen = Some(Instant::now() + AGAIN);
        }
    }

    /// The connection ended; the core was last heard at `heard`.
    pub fn down(&mut self, desk: &mut Desk<'_>, heard: Moment) {
        self.flush(desk);
        self.second = None;
        self.reopen = None;
        self.rest.interrupt();
        let asked = self.asked.take().is_some();
        let main = self.main.take();
        if main.is_none() && !asked {
            return;
        }
        if self.screen.is_some() {
            self.lose(GapCause::LinkLost, heard.max(self.last));
        } else if self.lost.is_none() {
            self.unseen();
        }
    }

    /// The core that is there now is not the one the connection was to.
    pub fn core_restarted(&mut self) {
        if let Some(lost) = &mut self.lost
            && lost.cause == GapCause::LinkLost
        {
            lost.cause = GapCause::CoreRestarted;
        }
    }

    /// What time alone brings about. `idle`: nothing waits in the queue.
    pub fn tick(&mut self, desk: &mut Desk<'_>, idle: bool) {
        if self.refused.is_some_and(|until| until <= Instant::now()) {
            self.refused = None;
            if self.begun || self.begin(desk) {
                self.open(desk);
            }
        }
        if self.refused.is_some() || self.done {
            return;
        }
        if self.reopen.is_some_and(|at| at <= Instant::now())
            || (idle && self.asked.is_some_and(|at| at.elapsed() > UNANSWERED))
        {
            self.open(desk);
        }
        match &self.main {
            Some(main) if main.painted => {
                if main.holding.is_some_and(|since| since.elapsed() > BURST) {
                    self.flush(desk);
                }
            }
            Some(main) if !main.stale && main.arrived.elapsed() > STUCK => self.unpainted(desk),
            _ => {}
        }
        if idle {
            self.second_tick(desk);
        }
        self.advance(desk);
    }

    /// Whether [`Self::tick`] has something to do soon.
    pub fn is_restless(&self) -> bool {
        self.second.is_some()
            || self.end.is_some()
            || self
                .main
                .as_ref()
                .is_some_and(|main| main.holding.is_some())
    }

    pub fn seat(&self, core: &Core) -> Seat {
        if self.led {
            Seat::Observer
        } else {
            core.seat(self.size.0, self.size.1, self.created)
        }
    }
}
