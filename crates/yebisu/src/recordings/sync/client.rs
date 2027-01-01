//! Asking and being answered, one at a time.
use super::link::{Broken, Link};
use std::{
    io::ErrorKind,
    time::{Duration, Instant},
};
use yebisu_recall::sync::{self, Ask, Frames, Kind, Tell};

/// How long a host may say nothing after a request.
const PATIENCE: Duration = Duration::from_secs(45);
const BUFFER: usize = 64 << 10;

/// Why a session cannot go on.
#[derive(Debug)]
pub(crate) enum Fault {
    /// The app, or a better use of this worker, wants it to end.
    Stopped,
    Broken(Broken),
    /// The host said nothing for longer than the request may take.
    Silent,
    /// The host speaks no version known here.
    Version,
    /// What came is not what was promised.
    Damaged,
    /// This iPad's disk or key refused.
    Disk,
}

#[derive(Debug)]
pub(crate) enum Answer {
    Tell(Tell),
    Data(Vec<u8>),
}

pub(crate) struct Client {
    link: Option<Box<dyn Link>>,
    frames: Frames,
    buffer: Vec<u8>,
    /// The quickest answer so far: the way there and back.
    quickest: Option<Duration>,
    /// The last one.
    took: Duration,
}

impl Client {
    pub(crate) fn new(link: Box<dyn Link>) -> Self {
        Self {
            link: Some(link),
            frames: Frames::default(),
            buffer: vec![0; BUFFER],
            quickest: None,
            took: Duration::ZERO,
        }
    }

    /// How long the last answer kept the line busy, as far as its length did.
    pub(crate) fn load(&self) -> Duration {
        self.took.saturating_sub(self.quickest.unwrap_or_default())
    }

    /// One request and its answer. `stop` is asked at least every 50 ms.
    pub(crate) fn ask(&mut self, ask: &Ask, stop: &dyn Fn() -> bool) -> Result<Answer, Fault> {
        self.ask_for(ask, PATIENCE, stop)
    }

    /// The same for an answer that the host may take `patience` to make.
    pub(crate) fn ask_for(
        &mut self,
        ask: &Ask,
        patience: Duration,
        stop: &dyn Fn() -> bool,
    ) -> Result<Answer, Fault> {
        let began = Instant::now();
        let answer = self.answer(ask, patience, stop)?;
        self.took = began.elapsed();
        let quickest = self.quickest.map_or(self.took, |one| one.min(self.took));
        self.quickest = Some(quickest);
        Ok(answer)
    }

    fn answer(
        &mut self,
        ask: &Ask,
        patience: Duration,
        stop: &dyn Fn() -> bool,
    ) -> Result<Answer, Fault> {
        let request = sync::ask(ask).map_err(|_| Fault::Damaged)?;
        let Some(link) = self.link.as_mut() else {
            return Err(Fault::Broken(Broken::Unreachable));
        };
        if link.write_all(&request).is_err() {
            return Err(Fault::Broken(link.broken()));
        }
        let mut since = Instant::now();
        loop {
            // An answer that began well can only be read to its end: the next
            // one starts behind it.
            match self.frames.next_frame().map_err(|_| Fault::Damaged)? {
                Some((Kind::Tell, payload)) => {
                    return sync::read_tell(&payload)
                        .map(Answer::Tell)
                        .map_err(|_| Fault::Damaged);
                }
                Some((Kind::Data, payload)) => return Ok(Answer::Data(payload)),
                Some((Kind::Ask, _)) => return Err(Fault::Damaged),
                None => {}
            }
            if stop() {
                return Err(Fault::Stopped);
            }
            match link.read(&mut self.buffer) {
                Ok(0) => return Err(Fault::Broken(link.broken())),
                Ok(count) => {
                    since = Instant::now();
                    self.frames.push(&self.buffer[..count.min(BUFFER)]);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    if since.elapsed() > patience {
                        return Err(Fault::Silent);
                    }
                }
                Err(_) => return Err(Fault::Broken(link.broken())),
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(link) = self.link.as_mut() {
            link.stop();
        }
    }

    /// Blocks until the line's local work is over.
    pub(crate) fn end(mut self) {
        if let Some(link) = self.link.take() {
            link.end();
        }
    }
}
