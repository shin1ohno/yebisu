//! The reading thread of one connection: bytes in, checked state out.

use std::{
    collections::VecDeque,
    io::{self, BufReader, Read},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use yebisu_scene_wire::{
    Error as WireError, Frame, FrameDecoder, HostControl, ResyncReason, Strikes, Update, Verdict,
    limits::{MAX_UNACKNOWLEDGED, VERSION},
    read_message,
};

use crate::{
    Fault, Shown, Timing, Uplink,
    health::Health,
    mailbox::{Event, Host, Mailbox, OpenWindow},
    outbox::Outbox,
};

const BUFFER_BYTES: usize = 64 << 10;

/// What the threads of one connection share. It dies with the connection, so
/// nothing of it can reach the next one.
#[derive(Clone)]
pub(crate) struct Session {
    pub decoder: Arc<Mutex<FrameDecoder>>,
    pub health: Arc<Mutex<Health>>,
    pub outbox: Arc<Outbox>,
    pub mailbox: Arc<Mailbox>,
    pub connection: u64,
    pub timing: Timing,
}

impl Session {
    pub fn uplink(&self) -> Uplink {
        Uplink::new(self.outbox.clone(), self.connection)
    }

    /// Never taken by the UI thread: a large message holds it for a while.
    pub fn decoder(&self) -> MutexGuard<'_, FrameDecoder> {
        self.decoder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn health(&self) -> MutexGuard<'_, Health> {
        self.health.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends the connection when its thread ends in any way, a panic included.
pub(crate) struct EndsWith<'a>(pub &'a Outbox);

impl Drop for EndsWith<'_> {
    fn drop(&mut self) {
        self.0.end(Fault::Lost);
    }
}

pub(crate) fn run(session: &Session, stream: Box<dyn Read + Send>) {
    let _ends = EndsWith(&session.outbox);
    let heard = Heard {
        stream,
        session: session.clone(),
    };
    let mut stream = BufReader::with_capacity(BUFFER_BYTES, heard);
    let mut reader = Reader {
        session,
        strikes: Strikes::default(),
        waiting: VecDeque::new(),
        goodbye: false,
    };
    while session.outbox.over().is_none() {
        if let Err(fault) = reader.message(&mut stream) {
            session.outbox.end(fault);
        }
    }
}

struct Reader<'a> {
    session: &'a Session,
    strikes: Strikes,
    /// Frames that came and were not acknowledged when the last one came.
    waiting: VecDeque<(u32, u32)>,
    /// Whether the last message was an `error`.
    goodbye: bool,
}

impl Reader<'_> {
    fn message(&mut self, stream: &mut impl Read) -> Result<(), Fault> {
        let message = match read_message(stream) {
            Ok(Some(message)) => message,
            Ok(None) | Err(WireError::Io(_)) if self.goodbye => return Err(Fault::Dismissed),
            Ok(None) | Err(WireError::Truncated) => return Err(Fault::Closed),
            Err(WireError::Version(_)) => return Err(Fault::Version),
            Err(WireError::Io(_)) => return Err(Fault::Lost),
            // The place of the next message is lost.
            Err(error) if error.is_fatal() => return Err(Fault::Broken),
            Err(_) => return self.refused(),
        };
        let mut decoder = self.session.decoder();
        let update = decoder.apply(&message);
        let epoch = decoder.epoch();
        drop(decoder);
        // A body that ends early is an error of its own, not of the stream.
        match update.and_then(|update| self.update(update, epoch)) {
            Ok(()) => {
                self.session.mailbox.online(self.session.connection, None);
                Ok(())
            }
            Err(WireError::Version(_)) => Err(Fault::Version),
            Err(_) => self.refused(),
        }
    }

    /// Drops a message that broke the contract and asks for a new start, or
    /// gives up.
    fn refused(&mut self) -> Result<(), Fault> {
        if self.strikes.add(Instant::now()) == Verdict::Close {
            return Err(Fault::Broken);
        }
        // From here on the decoder ignores what is still on its way, so one
        // broken message counts once.
        let mut decoder = self.session.decoder();
        let viewport = decoder.viewport();
        let epoch = decoder.begin(viewport).map_err(|_| Fault::Broken)?;
        drop(decoder);
        self.session.outbox.resync(epoch, ResyncReason::BadMessage);
        Ok(())
    }

    fn update(&mut self, update: Update, epoch: u32) -> Result<(), WireError> {
        self.goodbye = matches!(update, Update::Control(HostControl::Error { .. }));
        match update {
            // A frame carries the tiles and paths it needs.
            Update::None | Update::Tiles(_) | Update::Paths(_) | Update::Dropped { .. } => {}
            Update::Frame(frame) => {
                self.count(&frame, epoch)?;
                let shown = Shown::new(frame, epoch, self.session.uplink());
                self.session.mailbox.frame(shown);
            }
            Update::Control(control) => self.control(control)?,
        }
        Ok(())
    }

    /// A host may have a few frames on their way. The client knows of its
    /// acknowledgements before the host does, so an honest host never fails
    /// here; one that does not wait would cost the iPad its battery.
    fn count(&mut self, frame: &Frame, epoch: u32) -> Result<(), WireError> {
        let new = (epoch, frame.id);
        if self.waiting.back() == Some(&new) {
            return Ok(()); // Only its notes changed.
        }
        let acknowledged = self.session.outbox.acknowledged();
        self.waiting
            .retain(|(of, id)| *of == epoch && (*of, *id) > acknowledged);
        if self.waiting.len() >= MAX_UNACKNOWLEDGED {
            self.waiting.clear();
            return Err(WireError::Busy);
        }
        self.waiting.push_back(new);
        Ok(())
    }

    fn control(&self, control: HostControl) -> Result<(), WireError> {
        let Session {
            mailbox,
            connection,
            ..
        } = self.session;
        let connection = *connection;
        match control {
            HostControl::Hello {
                version,
                herdr,
                wire,
            } => {
                if wire != VERSION {
                    return Err(WireError::Version(wire));
                }
                mailbox.host(connection, Host { version, herdr });
            }
            HostControl::Window { win, title, main } => {
                mailbox.window(connection, OpenWindow { win, title, main });
            }
            HostControl::Closed { win } => mailbox.closed(connection, win),
            HostControl::Cursor { style } => mailbox.cursor(connection, &style),
            HostControl::Pong { n } => {
                let took = self.session.health().pong(n, Instant::now());
                if took.is_some() {
                    mailbox.online(connection, took);
                }
            }
            HostControl::Unknown => {}
            control => mailbox.event(Event {
                control,
                from: self.session.uplink(),
            }),
        }
        Ok(())
    }
}

/// Tells the ping clock about every byte.
struct Heard {
    stream: Box<dyn Read + Send>,
    session: Session,
}

impl Read for Heard {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.stream.read(buffer)?;
        if count > 0 {
            self.session.health().heard(Instant::now());
        }
        Ok(count)
    }
}
