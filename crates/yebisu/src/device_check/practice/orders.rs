//! What the session told a host to be from now on, and the record of what
//! the host did and received. Both Herdrs share it.
use super::{
    chord,
    host::{Gate, LinkId, Slow},
};
use crate::device_check::tap;
use serde_json::{Map, Value};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use yebisu_check::event::{At, By, Event, Received, Spot};

/// Commands that wait for their answer. The app sends the next one when it has
/// the last, or gives up after 10 s, so more of them are no user's.
const WAITING: usize = 256;

/// A refusal applies to commands, never to input or to what the app only
/// reads. A delay holds commands, and on Herdr 1 also what the app reads: its
/// client waits for one answer before it sends the next request.
pub(super) struct Orders<C> {
    pub(super) host: &'static str,
    /// New connections succeed.
    pub(super) up: bool,
    /// The host speaks a version the app does not.
    pub(super) incompatible: bool,
    refuse: bool,
    /// How long a dial lasts from now on, and what those that wait wait for.
    slow_dial: Duration,
    gate: Gate,
    delay: Duration,
    /// Commands whose answer waits, oldest first.
    waiting: VecDeque<(Instant, C)>,
    /// What becomes of the answer to the next image.
    upload: Upload,
    /// Images whose answer is held back; everything else is answered meanwhile.
    uploads: VecDeque<(Instant, C)>,
}

/// What the session wants done with the answer to an image.
#[derive(Clone, Copy, Default)]
enum Upload {
    #[default]
    Answer,
    Hold(Duration),
    Lose,
}

impl<C> Orders<C> {
    pub(super) fn new(host: &'static str) -> Self {
        Self {
            host,
            up: true,
            incompatible: false,
            refuse: false,
            slow_dial: Duration::ZERO,
            gate: Gate::default(),
            delay: Duration::ZERO,
            waiting: VecDeque::new(),
            upload: Upload::Answer,
            uploads: VecDeque::new(),
        }
    }

    pub(super) fn set_delay(&mut self, ms: u64) {
        self.delay = Duration::from_millis(ms);
    }
    pub(super) fn refuse_next(&mut self) {
        self.refuse = true;
    }
    pub(super) fn set_slow_dial(&mut self, ms: u64) {
        self.slow_dial = Duration::from_millis(ms);
    }
    /// A gesture's start: what the one before asked for is over.
    pub(super) fn reset(&mut self) {
        (self.up, self.incompatible, self.refuse) = (true, false, false);
        (self.slow_dial, self.delay) = (Duration::ZERO, Duration::ZERO);
        self.upload = Upload::Answer;
        // A dial that is still held back goes on now.
        self.gate = Gate::default();
    }
    /// The dials and the uploads that are held back go on, and so do those that
    /// come later.
    pub(super) fn let_go(&mut self) {
        self.did("let_go");
        (self.slow_dial, self.delay) = (Duration::ZERO, Duration::ZERO);
        self.gate = Gate::default();
        self.upload = Upload::Answer;
        let now = Instant::now();
        self.uploads.iter_mut().for_each(|(due, _)| *due = now);
    }
    pub(super) fn hold_upload(&mut self, ms: u64) {
        self.upload = Upload::Hold(Duration::from_millis(ms));
    }
    pub(super) fn lose_upload(&mut self) {
        self.upload = Upload::Lose;
    }
    /// Takes an image in its turn, or as the session wants the next one taken.
    pub(super) fn queue_upload(&mut self, command: C) {
        match std::mem::take(&mut self.upload) {
            Upload::Answer => self.queue(command),
            Upload::Hold(time) => {
                self.did("fault hold_upload");
                self.uploads.push_back((Instant::now() + time, command));
            }
            Upload::Lose => self.did("fault lose_upload"),
        }
    }
    /// The daemon starts again. What it was told about its commands is gone; how
    /// it is reached is not.
    pub(super) fn restarted(&mut self) {
        (self.refuse, self.delay) = (false, Duration::ZERO);
    }
    /// How long a dial lasts that comes now, or `None` while the host is away.
    pub(super) fn dialed(&self) -> Option<Slow> {
        if self.up && !self.slow_dial.is_zero() {
            self.did("fault slow_dial");
        }
        self.up.then(|| self.gate.hold(self.slow_dial))
    }
    pub(super) fn refusing(&self) -> bool {
        self.refuse
    }
    /// Whether this command is the one to refuse.
    pub(super) fn refuses(&mut self) -> bool {
        std::mem::take(&mut self.refuse)
    }

    /// Takes a command in its order. A host answers one after the other, so
    /// a command behind a waiting one waits too.
    pub(super) fn queue(&mut self, command: C) {
        if self.waiting.len() >= WAITING {
            return self.did("failed to keep a command");
        }
        let due = Instant::now() + self.delay;
        let due = self.waiting.back().map_or(due, |(last, _)| due.max(*last));
        self.waiting.push_back((due, command));
    }
    /// No command waits for its answer.
    pub(super) fn idle(&self) -> bool {
        self.waiting.is_empty()
    }
    pub(super) fn due(&self) -> Option<Instant> {
        let uploads = self.uploads.iter().map(|(due, _)| *due);
        self.waiting
            .front()
            .map(|(due, _)| *due)
            .into_iter()
            .chain(uploads)
            .min()
    }
    pub(super) fn next(&mut self, now: Instant) -> Option<C> {
        let ready =
            |queue: &VecDeque<(Instant, C)>| queue.front().is_some_and(|(at, _)| *at <= now);
        let queue = [&mut self.uploads, &mut self.waiting]
            .into_iter()
            .find(|queue| ready(queue))?;
        queue.pop_front().map(|(_, command)| command)
    }
    /// The oldest command that waits, though its time has not come.
    pub(super) fn next_early(&mut self) -> Option<C> {
        let next = self
            .waiting
            .pop_front()
            .or_else(|| self.uploads.pop_front());
        next.map(|(_, command)| command)
    }
    /// The commands of a link that ended are never answered.
    pub(super) fn forget(&mut self, keep: impl Fn(&C) -> bool) {
        self.waiting.retain(|(_, command)| keep(command));
        self.uploads.retain(|(_, command)| keep(command));
    }

    /// Input that came over `link`, with the bytes it came as where there were
    /// any: Herdr 1 gets keys and texts as such.
    pub(super) fn received(&self, link: LinkId, pane: &str, what: Received, bytes: Option<&[u8]>) {
        tap::record(|| Event::Received {
            at: self.at(pane),
            what,
            bytes: bytes.map(chord::hex),
            link: Some(link),
        });
    }
    pub(super) fn requested(&self, method: &str, target: Option<String>) {
        self.asked(method, target, Map::new());
    }
    /// A command with its arguments (docs/device-session.md).
    pub(super) fn asked(&self, method: &str, target: Option<String>, args: Map<String, Value>) {
        tap::record(|| Event::Request {
            host: self.host.to_owned(),
            method: method.to_owned(),
            target,
            args,
        });
    }
    /// The host was told to scroll its view; more than 0 is towards older rows.
    pub(super) fn scrolled(&self, pane: &str, lines: i64) {
        tap::record(|| Event::Scrolled {
            at: self.at(pane),
            by: By::Host,
            lines: Some(lines as f64),
            top: None,
        });
    }
    /// Called right before the change goes out, so everything the app does
    /// about it comes later in the record.
    pub(super) fn did(&self, what: &str) {
        self.did_at(what, None);
    }
    /// A text to be selected lies at `spot` now.
    pub(super) fn block(&self, spot: Spot) {
        self.did_at("block", Some(spot));
    }
    fn did_at(&self, what: &str, spot: Option<Spot>) {
        tap::record(|| Event::Host {
            host: self.host.to_owned(),
            did: what.to_owned(),
            spot,
        });
    }
    fn at(&self, pane: &str) -> At {
        At {
            host: self.host.to_owned(),
            pane: pane.to_owned(),
        }
    }
}

/// The size of a viewer or a terminal, as the record writes it.
pub(super) fn size(columns: u16, rows: u16) -> Map<String, Value> {
    Map::from_iter([
        ("columns".to_owned(), columns.into()),
        ("rows".to_owned(), rows.into()),
    ])
}

/// A pasted image, by what it decodes to; what does not decode is no image.
pub(super) fn image(data: &[u8]) -> Received {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data));
    let mut limits = image::Limits::default();
    // What the app itself decodes before it sends an image (`handoff`): a
    // photo it accepts must not count as none here.
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let decoded = reader
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.decode().ok());
    match decoded {
        Some(image) => Received::Image {
            bytes: data.len() as u64,
            width: image.width(),
            height: image.height(),
        },
        None => chord::raw(data),
    }
}
