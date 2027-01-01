//! One terminal from the first sight of it to its end: what has been recorded,
//! which stream it comes from, and what an interruption has cost.

use super::{
    Known, Shared, Sink,
    aside::{Aside, Reads},
    ending::Rest,
    facts::Facts,
    heard::Heard,
    order::Held,
    overlap::{Tail, Text},
    screen::Screen,
    second::Second,
    settle::{Count, Lost},
};
use crate::core::{
    hearing::allow,
    link::{ALL_HISTORY, Channel, Core, Opening},
    paint::{Detector, Piece},
    wire::{self, Attached, End, Refusal},
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, Record, TerminalUid};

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
/// Events that may wait behind an open interruption.
const LATER: usize = 32;

/// What a terminal needs of its surroundings while one item is worked through.
pub(super) struct Desk<'a> {
    pub sink: &'a mut dyn Sink,
    pub core: Option<&'a Core>,
    pub shared: &'a Shared,
    pub at: Moment,
    pub reads: &'a mut Reads,
}

impl Desk<'_> {
    pub fn count(&self, counter: impl FnOnce(&super::Counters) -> &std::sync::atomic::AtomicU64) {
        counter(&self.shared.counters).fetch_add(1, Ordering::Relaxed);
    }
}

/// A stream this terminal is read from.
pub(super) struct Stream {
    pub channel: Channel,
    pub detector: Detector,
    /// Its size changes come in order with its output.
    pub sizes: bool,
    pub painted: bool,
    /// Another stream was asked for because this one lost something.
    pub stale: bool,
    /// The core drew its first paint after this.
    pub asked: Moment,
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
    pub fn new(channel: Channel, sizes: bool, asked: Moment, at: Moment) -> Self {
        Self {
            channel,
            detector: Detector::opening(),
            sizes,
            painted: false,
            stale: false,
            asked,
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
    pub fn whole_until(&self) -> Moment {
        self.held_up
            .map_or(self.heard, |(from, _)| from.min(self.heard))
    }
}

pub(super) struct Tracked {
    pub uid: TerminalUid,
    pub address: String,
    pub created: Moment,
    /// Its program, by the core's word.
    pub pid: Option<u32>,
    pub facts: Facts,
    pub size: (u16, u16),
    /// The recording knows of this size.
    sized: bool,
    /// The moment of the last event kept.
    pub last: Moment,
    pub heard: Heard,
    /// The same, as the sink knows it.
    pub vouched: Moment,
    /// The sink has said what it knows of it.
    begun: bool,
    /// Nothing is recorded yet, not even that it exists.
    pub fresh: bool,
    /// Its program was started in front of the recorder, not before this, and
    /// nothing has gone wrong since.
    pub prompt: Option<Moment>,
    /// The recorded screen; `None` until something was drawn.
    pub screen: Option<Screen>,
    pub main: Option<Stream>,
    /// The end of what the main stream brought: a new size may belong before it.
    pub held: Option<Held>,
    pub second: Option<Second>,
    /// No viewer may join it now, so there is no stream.
    pub aside: Option<Aside>,
    /// A stream was asked for and not answered yet.
    pub asked: Option<Instant>,
    history: usize,
    /// When to ask for a stream again.
    reopen: Option<Instant>,
    /// When history was last asked for because something was lost.
    again: Option<Instant>,
    /// What may be missing up to now. Open from the start until the first
    /// drawing, and while it is open only its gap may be recorded: a recorder
    /// that dies then leaves a recording that ends before the interruption.
    pub lost: Option<Lost>,
    /// Events that came meanwhile.
    pub later: Vec<Event>,
    pub count: Count,
    /// How the program ended, and whether that is the terminal's end too.
    pub end: Option<(End, bool)>,
    pub rest: Rest,
    /// The end of the last program is recorded. A kept terminal goes on with
    /// another one.
    pub over: bool,
    pub done: bool,
    /// The sink refused an event; until then nothing is given to it.
    pub refused: Option<Instant>,
    patience: Duration,
    /// The screen changed since it was last compared with the core's.
    pub touched: bool,
    /// It was resized since the core last drew it: the two emulators move rows
    /// differently.
    pub resized: bool,
    /// When it was, until the next comparison.
    pub turned: Option<Instant>,
    /// When the screen was last known to be the core's.
    pub verified: Moment,
    pub checked: Instant,
    /// No second stream before this.
    pub paused: Option<Instant>,
    /// When it was last said that no comparison comes about.
    pub told: Instant,
    /// When this core last changed its size: whoever set it leads, or has left
    /// it at the headless size.
    pub led: Option<Moment>,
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
            pid: None,
            size: (record.cols, record.rows),
            sized: false,
            facts: Facts::new(record),
            last: Moment(0),
            heard: Heard::default(),
            vouched: Moment(0),
            begun: false,
            fresh: false,
            prompt: prompt.then_some(created),
            screen: None,
            main: None,
            held: None,
            second: None,
            aside: None,
            asked: None,
            history: 0,
            reopen: None,
            again: None,
            lost: None,
            later: Vec::new(),
            count: Count::default(),
            end: None,
            rest: Rest::Unread,
            over: false,
            done: false,
            refused: None,
            patience: REFUSED,
            touched: false,
            resized: false,
            turned: None,
            verified: created,
            checked: Instant::now(),
            paused: None,
            told: Instant::now(),
            led: None,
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
        self.begun = true;
        match known {
            Some(known) => {
                desk.shared.go_on_from(known.last.at);
                self.resume(known, desk.shared.booted);
                // Still later only when a clock was plainly wrong. What follows gets the
                // time that all others have, and the sink dates it after the rest.
                self.last = self.last.min(desk.shared.now());
            }
            None => {
                self.fresh = true;
                self.unseen();
            }
        }
        true
    }

    /// Nothing that it showed since it was heard last is recorded, unless more is
    /// known of that already.
    fn unseen(&mut self) {
        let from = self.sure();
        self.lost.get_or_insert(Lost::unseen(from));
    }

    fn resume(&mut self, known: Known, booted: Option<Moment>) {
        self.prompt = None;
        self.facts.forget();
        self.last = known.last.at;
        let is_blank = |line: &String| line.trim().is_empty();
        if known.last.seq <= 2 && known.tail.iter().all(is_blank) {
            // Its recorder died before it had recorded more than that there is
            // a terminal of this size: its whole past is still open.
            self.lost = Some(Lost::unseen(self.created));
            return;
        }
        let from = known.at;
        self.heard.set(from);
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
            drawn: None,
        });
    }

    /// Records an event, now or behind the interruption that is open. False
    /// when it was not kept.
    pub fn put(&mut self, desk: &mut Desk<'_>, event: Event) -> bool {
        if self.lost.is_none() || self.refused.is_some() {
            return self.write(desk, event);
        }
        if self.later.len() >= LATER && !self.so_far(desk, None) {
            return false;
        }
        self.later.push(event);
        true
    }

    /// Gives an event to the sink. False when it was not kept.
    pub fn write(&mut self, desk: &mut Desk<'_>, event: Event) -> bool {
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
        let kept = self.write(desk, Event::Gap(gap));
        // One that goes on from look to look is counted once, by the store.
        if kept && gap.cause != GapCause::ScreensOnly {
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
        self.lose(GapCause::StorageFull);
        self.prompt = None;
        self.later.clear();
        if let Some(main) = self.main.take() {
            self.leave(desk, main.channel);
        }
        self.drop_second(desk);
        self.stand_up(GapCause::StorageFull);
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

    /// Something may be missing since it was heard last. An earlier interruption
    /// that is still open covers it.
    pub fn lose(&mut self, cause: GapCause) {
        if self.lost.is_none() {
            let from = self.sure();
            let tail = self.screen.as_mut().map(Screen::tail);
            self.lost = Some(Lost {
                cause,
                from,
                tail,
                drawn: None,
            });
        }
    }

    /// Whether a viewer may join and leave it without moving anything.
    pub fn may_watch(&self, core: &Core) -> bool {
        core.may_watch(self.size, self.led.or_else(|| core.made(self.created)))
    }

    /// Gives up a stream. Where that would resize the terminal, because the
    /// owner has changed the headless size meanwhile, it stays open unheard.
    pub fn leave(&self, desk: &Desk<'_>, channel: Channel) {
        if let Some(core) = desk.core.filter(|core| self.may_watch(core)) {
            // An error means that the connection has ended, and the stream with it.
            let _ = core.link.leave(channel);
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

    /// Asks for a stream to record from, or for no more than its text.
    pub fn open(&mut self, desk: &mut Desk<'_>) {
        self.reopen = None;
        let Some(core) = desk.core.filter(|_| self.runs()) else {
            return;
        };
        self.unseen();
        if !self.may_watch(core) {
            self.stay_aside();
            return;
        }
        self.aside = None;
        let history = HISTORY[self.history.min(HISTORY.len() - 1)];
        let opening = Opening::Again;
        if core
            .attach(&self.address, history, opening, desk.at)
            .is_ok()
        {
            self.asked = Some(Instant::now());
        }
    }

    pub fn attached(
        &mut self,
        desk: &mut Desk<'_>,
        generation: u32,
        asked: Moment,
        result: Result<Box<Attached>, Refusal>,
    ) {
        self.asked = None;
        self.release(desk);
        match result {
            Ok(attached) => {
                let channel = Channel {
                    generation,
                    number: attached.channel,
                };
                if let Some(old) = self.main.take() {
                    self.leave(desk, old.channel);
                    if old.painted && !old.stale {
                        // Asked for twice. The history joins the two.
                        self.lose(GapCause::LinkLost);
                    }
                }
                if self.refused.is_some() {
                    self.leave(desk, channel);
                    return;
                }
                self.aside = None;
                let stream = Stream::new(channel, attached.size_control, asked, desk.at);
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

    /// `sure`: so many of the bytes stand where they belong; see [`super::order`].
    pub fn data(&mut self, desk: &mut Desk<'_>, channel: Channel, bytes: &[u8], sure: usize) {
        if self.second.as_ref().is_some_and(|s| s.is_on(channel)) {
            self.second_data(desk, bytes);
        } else if self.main.as_ref().is_some_and(|m| m.channel == channel) {
            self.arrives(desk, bytes, sure);
        }
    }

    /// Output of the main stream, in its place.
    pub(super) fn stream(&mut self, desk: &mut Desk<'_>, bytes: &[u8]) {
        let Some(main) = &mut self.main else { return };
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
        self.beside(desk, bytes);
        let is_output = |piece: &Piece| matches!(piece, Piece::Output(_));
        let plain = !pieces.is_empty() && pieces.iter().all(is_output);
        self.pieces(desk, pieces);
        let Some(main) = &mut self.main else { return };
        main.heard = desk.at;
        if plain && main.painted && !main.detector.holds() {
            self.heard_output(desk);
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
                Piece::Paint(paint) if main.painted => self.behind(desk, paint),
                Piece::Paint(paint) => self.settle(desk, &paint),
                Piece::Unpainted => self.unpainted(desk),
                Piece::LatePaint => {
                    self.lose(GapCause::FellBehind);
                    self.replace(desk);
                }
            }
        }
    }

    fn output(&mut self, desk: &mut Desk<'_>, bytes: Vec<u8>) {
        if self.lost.is_some() {
            // Output is never held back.
            self.declare(desk);
        }
        // First the sink, then the screen: after a refusal the screen is what
        // was recorded.
        if !self.write(desk, Event::Output(bytes.clone())) {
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
        // Whatever comes instead of it has less than there was.
        self.prompt = None;
        if self.history + 1 < HISTORY.len() {
            self.history += 1;
            self.replace(desk);
        } else {
            // Not even the screen alone arrives. Go on from an empty one.
            self.settle(desk, b"");
        }
    }

    /// The core dropped or withheld output and drew the screen instead. History
    /// may bring back some of it. What was drawn is kept until then: it may be
    /// the program's own doing, and history has nothing of it.
    fn behind(&mut self, desk: &mut Desk<'_>, paint: Vec<u8>) {
        self.lose(GapCause::FellBehind);
        self.drop_second(desk);
        let mut drawn = Screen::new(self.size.0, self.size.1);
        drawn.feed(&paint);
        // The core has no history for a full screen, and asking costs it time. Of a
        // flood that keeps this worker busy for seconds history has next to nothing,
        // and what came behind the drawing would be lost until the answer.
        let is_late = desk.shared.now().since(desk.at) > desk.shared.late;
        let asks =
            !drawn.is_full_screen() && !is_late && self.again.is_none_or(|at| at.elapsed() > AGAIN);
        if asks && desk.core.is_some_and(|core| self.may_watch(core)) {
            self.again = Some(Instant::now());
            if let Some(lost) = &mut self.lost {
                lost.drawn = Some(paint);
            }
            self.replace(desk);
        } else {
            self.settle(desk, &paint);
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

    /// A paint is on record: the stream goes on from it.
    pub fn is_painted(&mut self, count: Count) {
        if let Some(main) = &mut self.main
            && !std::mem::replace(&mut main.painted, true)
        {
            // What came before the paint is in it, or in the gap before it. When
            // one was drawn that comes in the middle of a stream nobody says.
            self.heard.set(allow(main.asked));
        }
        self.count = count;
        self.patience = REFUSED;
        self.prompt = None;
    }

    /// The recorded screen is the one the core drew after `at`.
    pub fn redrawn(&mut self, screen: Screen, at: Moment) {
        self.screen = Some(screen);
        self.touched = false;
        self.resized = false;
        self.turned = None;
        self.verified = at;
        self.checked = Instant::now();
    }

    pub fn resize(&mut self, desk: &mut Desk<'_>, cols: u16, rows: u16) {
        if (cols, rows) == self.size || cols == 0 || rows == 0 {
            return;
        }
        self.size = (cols, rows);
        self.sized = false;
        self.drop_second(desk);
        // Behind an interruption the size comes with the next drawing.
        if self.lost.is_none()
            && self.put_size(desk)
            && let Some(screen) = &mut self.screen
        {
            screen.resize(cols, rows);
            self.resized = true;
            self.turned = Some(Instant::now());
            self.touched = true;
        }
    }

    /// Records the size unless the recording has it. False when it was not kept.
    pub fn put_size(&mut self, desk: &mut Desk<'_>) -> bool {
        let (cols, rows) = self.size;
        self.sized = self.sized || self.write(desk, Event::Size { cols, rows });
        self.sized
    }

    /// A kept terminal has a new program on a new screen. When that started the
    /// core does not say; its device may.
    pub fn restarted(&mut self, desk: &mut Desk<'_>, listed: &wire::Terminal, cause: GapCause) {
        self.release(desk);
        self.conclude(desk);
        if self.lost.is_some() {
            self.declare(desk);
        }
        self.end = None;
        self.rest = Rest::Unread;
        self.over = false;
        self.main = None;
        self.screen = None;
        // Of one that started unseen nobody knows whether it is the next one.
        self.prompt = (cause == GapCause::BeforeRecording).then_some(Moment(0));
        self.lost = Some(Lost {
            cause,
            ..Lost::unseen(self.last.max(self.created))
        });
        self.know(desk, listed);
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
        self.main = None;
        self.drop_second(desk);
        match end {
            Some(end) => {
                let last = end.finished_ms.is_some();
                self.end.get_or_insert((end, last));
            }
            // The core has no reason to end a stream without one.
            None => {
                self.lose(GapCause::LinkLost);
                self.reopen = Some(Instant::now() + AGAIN);
            }
        }
    }

    /// A core lists it after a connection was made, or after it dropped events.
    /// `asked`: the reader has asked for its stream.
    pub fn listed(&mut self, desk: &mut Desk<'_>, listed: &wire::Terminal, asked: bool) {
        if listed.has_program() {
            if self.over || self.end.is_some() {
                // It got a new program while nobody listened.
                self.restarted(desk, listed, GapCause::LinkLost);
            }
            self.know(desk, listed);
            self.sit_down(desk, listed, asked);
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

    /// Joins it, unless the reader has done so. `asked`: it was told of
    /// terminals like this one and asks for the streams it may have.
    pub fn sit_down(&mut self, desk: &mut Desk<'_>, listed: &wire::Terminal, asked: bool) {
        if asked && desk.core.is_some_and(|core| core.welcomes(listed)) {
            self.expect();
        } else if self.main.is_none() && !self.is_asking() {
            self.open(desk);
        }
    }

    /// Bytes held back as the possible start of a paint are the program's.
    pub fn flush(&mut self, desk: &mut Desk<'_>) {
        self.release(desk);
        let mut pieces = Vec::new();
        if let Some(main) = self.main.as_mut().filter(|main| !main.stale)
            && !main.detector.is_opening()
        {
            main.detector.settle(&mut pieces);
            main.holding = None;
        }
        self.pieces(desk, pieces);
    }

    /// The reader's queue was full, and the rest of the stream is not kept.
    pub fn dropped(&mut self, desk: &mut Desk<'_>, channel: Channel) {
        self.release(desk);
        if self.second.as_ref().is_some_and(|s| s.is_on(channel)) {
            self.drop_second(desk);
        } else if let Some(main) = self.main.take_if(|main| main.channel == channel) {
            self.leave(desk, main.channel);
            self.lose(GapCause::FellBehind);
            self.drop_second(desk);
            self.again = Some(Instant::now());
            // Unless the next stream was asked for already.
            self.reopen = (self.asked.is_none()).then(|| Instant::now() + AGAIN);
        }
    }

    /// Nothing more of a stream will come but what is in the queue. Another one joins
    /// it now; its answer comes behind all of that.
    pub fn join_again(&mut self, desk: &mut Desk<'_>, channel: Channel) {
        let is_main = self
            .main
            .as_ref()
            .is_some_and(|main| main.channel == channel);
        let Some(core) = desk.core.filter(|core| self.runs() && self.may_watch(core)) else {
            return;
        };
        if is_main && self.asked.is_none() && self.refused.is_none() {
            let history = HISTORY[self.history.min(HISTORY.len() - 1)];
            let joins = core.attach(&self.address, history, Opening::Again, desk.at);
            self.asked = joins.ok().map(|()| Instant::now());
        }
    }

    /// The connection ended.
    pub fn down(&mut self, desk: &mut Desk<'_>) {
        self.flush(desk);
        self.second = None;
        self.reopen = None;
        self.rest.interrupt();
        self.stand_up(GapCause::LinkLost);
        self.asked = None;
        if self.main.take().is_some() {
            self.lose(GapCause::LinkLost);
        }
    }

    /// The core that is there now is not the one the connection was to.
    pub fn core_restarted(&mut self) {
        self.led = None;
        if let Some(lost) = &mut self.lost
            && lost.cause == GapCause::LinkLost
        {
            lost.cause = GapCause::CoreRestarted;
        }
    }

    /// What time alone brings about. `waits`: output of a stream is still in the
    /// queue. `late`: so much is in it that an answer may be, too.
    pub fn tick(&mut self, desk: &mut Desk<'_>, waits: &dyn Fn(Channel) -> bool, late: bool) {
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
            || (!late && self.asked.is_some_and(|at| at.elapsed() > UNANSWERED))
        {
            self.open(desk);
        }
        self.release_old(desk);
        match &self.main {
            Some(main) if main.painted => {
                if main.holding.is_some_and(|since| since.elapsed() > BURST) {
                    self.flush(desk);
                }
            }
            Some(main) if !main.stale && main.arrived.elapsed() > STUCK => self.unpainted(desk),
            _ => {}
        }
        self.aside_tick(desk);
        self.second_tick(desk, waits);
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
}
