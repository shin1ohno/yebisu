//! What the session told a host to be from now on, and the record of what
//! the host did and received. Both Herdrs share it.
use crate::device_check::tap;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use yebisu_check::event::{At, Event, Received};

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
    delay: Duration,
    /// Commands whose answer waits, oldest first.
    waiting: VecDeque<(Instant, C)>,
}

impl<C> Orders<C> {
    pub(super) fn new(host: &'static str) -> Self {
        Self {
            host,
            up: true,
            incompatible: false,
            refuse: false,
            delay: Duration::ZERO,
            waiting: VecDeque::new(),
        }
    }

    pub(super) fn set_delay(&mut self, ms: u64) {
        self.delay = Duration::from_millis(ms);
    }
    pub(super) fn refuse_next(&mut self) {
        self.refuse = true;
    }
    /// Whether this command is the one to refuse.
    pub(super) fn refuses(&mut self) -> bool {
        std::mem::take(&mut self.refuse)
    }

    /// Takes a command in its order. A host answers one after the other, so
    /// a command behind a waiting one waits too.
    pub(super) fn queue(&mut self, command: C) {
        let due = Instant::now() + self.delay;
        let due = self.waiting.back().map_or(due, |(last, _)| due.max(*last));
        self.waiting.push_back((due, command));
    }
    pub(super) fn due(&self) -> Option<Instant> {
        self.waiting.front().map(|(due, _)| *due)
    }
    pub(super) fn next(&mut self, now: Instant) -> Option<C> {
        let ready = self.due().is_some_and(|due| due <= now);
        ready.then(|| self.waiting.pop_front())?.map(|(_, c)| c)
    }
    /// The commands of a link that ended are never answered.
    pub(super) fn forget(&mut self, keep: impl Fn(&C) -> bool) {
        self.waiting.retain(|(_, command)| keep(command));
    }

    pub(super) fn received(&self, pane: &str, what: Received) {
        tap::record(|| Event::Received {
            at: At {
                host: self.host.to_owned(),
                pane: pane.to_owned(),
            },
            what,
            bytes: None,
            link: None,
        });
    }
    pub(super) fn requested(&self, method: &str, target: Option<String>) {
        tap::record(|| Event::Request {
            host: self.host.to_owned(),
            method: method.to_owned(),
            target,
            args: serde_json::Map::new(),
        });
    }
    /// Called right before the change goes out, so everything the app does
    /// about it comes later in the record.
    pub(super) fn did(&self, what: &str) {
        tap::record(|| Event::Host {
            host: self.host.to_owned(),
            did: what.to_owned(),
            spot: None,
        });
    }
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
        None => super::chord::raw(data),
    }
}
