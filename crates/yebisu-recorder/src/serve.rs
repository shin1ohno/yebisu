//! The host's side of a sync: one process per connection, started by the iPad
//! over SSH, which answers requests on its input until that ends. The messages
//! are in `yebisu_recall::sync`, the rules in docs/night-replay.md, "Sync".
//!
//! It reads the files itself, so recordings can be fetched while the recorder is
//! stopped. Only commands go to the recorder.

mod names;
mod pipe;

pub use pipe::{IDLE, Pipe};

use crate::{
    Error, Result, control,
    night::{self, Night},
    store::{reader::Reader, root::Root},
};
use std::{
    os::fd::AsFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use yebisu_recall::{
    model::Moment,
    sync::{self, Ask, Health, Kind, MAX_GET, Refusal, Tell, VERSION},
};

/// Answers one connection.
pub struct Server {
    reader: Reader,
    greeted: bool,
    /// The other side has gone, and a report that is being made is for nobody.
    gone: Arc<AtomicBool>,
}

/// What to do after an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    GoOn(Vec<u8>),
    /// The other side does not speak this protocol. This is the last word.
    End(Vec<u8>),
}

impl Server {
    pub fn new(reader: Reader) -> Self {
        Self {
            reader,
            greeted: false,
            gone: Arc::default(),
        }
    }

    /// The answer to one frame, as a frame.
    pub fn answer(&mut self, kind: Kind, payload: &[u8]) -> Result<Next> {
        let ask = match kind {
            Kind::Ask => sync::read_ask(payload),
            // Only the host sends these.
            Kind::Tell | Kind::Data => Err(yebisu_recall::Error::Invalid("sync request")),
        };
        let Ok(ask) = ask else {
            // A request from a newer iPad; the frames are still in step.
            return refuse(Refusal::Malformed).map(Next::GoOn);
        };
        if !self.greeted {
            return match ask {
                Ask::Hello { version } if version >= VERSION => {
                    self.greeted = true;
                    self.hello().map(Next::GoOn)
                }
                Ask::Hello { .. } => refuse(Refusal::Version).map(Next::End),
                _ => refuse(Refusal::Malformed).map(Next::End),
            };
        }
        let answer = match ask {
            Ask::Get { name, offset, len } => {
                if len > MAX_GET {
                    return refuse(Refusal::Limits).map(Next::GoOn);
                }
                match self.reader.read(&name, offset, len as usize) {
                    Ok(Some(bytes)) => return Ok(Next::GoOn(sync::frame(Kind::Data, &bytes)?)),
                    Ok(None) => Tell::Refused {
                        why: Refusal::NotFound,
                    },
                    Err(_) => Tell::Refused {
                        why: Refusal::Unavailable,
                    },
                }
            }
            other => self.tell(other),
        };
        sync::tell(&answer).map(Next::GoOn).map_err(Error::from)
    }

    fn tell(&mut self, ask: Ask) -> Tell {
        let told = match ask {
            Ask::Hello { .. } => return self.hello_tell(),
            Ask::List { after } => self.list(after),
            Ask::Control { action, uid } => Root::open(self.reader.root().path())
                .and_then(|root| control::command(root, action, uid))
                .map(|_| Tell::Controlled { uid, action }),
            Ask::Report { from, to } if to < from => {
                return Tell::Refused {
                    why: Refusal::Limits,
                };
            }
            Ask::Report { from, to } => self.report(from, to),
            // Answered with bytes, not here.
            Ask::Get { .. } => Err(Error::NotKept),
        };
        told.unwrap_or_else(|error| Tell::Refused {
            why: match error {
                Error::NoSuchTerminal => Refusal::NotFound,
                // It is there, and what was asked was not done.
                _ => Refusal::Unavailable,
            },
        })
    }

    fn list(&mut self, after: Option<u64>) -> Result<Tell> {
        let mut told = self.reader.listing()?.after(after);
        if let Tell::Changes { changes, named, .. } = &mut told {
            *named = names::called(&self.reader, changes)?;
        }
        Ok(told)
    }

    /// The same report as the command line prints. The iPad opens the places in it
    /// from files, so segments that are not finished yet are closed when it
    /// points into them: the list it asks for next has them.
    fn report(&mut self, from: Moment, to: Moment) -> Result<Tell> {
        let path = self.reader.root().path().to_owned();
        let reader = Reader::new(Root::open(&path)?);
        let mut night = Night::open_until(reader, control::now(), self.gone.clone())?;
        let (report, unfinished) = night.report(from, to)?;
        if !unfinished.is_empty() {
            // Without a recorder they stay as they are, and the report is right.
            let _ = control::ask_to_close(&path, unfinished);
        }
        let report = serde_json::to_value(report);
        let report = report.map_err(|_| yebisu_recall::Error::Invalid("report"))?;
        Ok(Tell::Report(report))
    }

    fn hello(&mut self) -> Result<Vec<u8>> {
        let hello = self.hello_tell();
        Ok(sync::tell(&hello)?)
    }

    fn hello_tell(&mut self) -> Tell {
        let health = control::ask_status_soon(&mut self.reader).map(|status| status.health);
        Tell::Hello {
            version: VERSION,
            host: self.reader.root().host(),
            name: night::host_name(),
            recorder: env!("CARGO_PKG_VERSION").to_owned(),
            now: Moment(control::now().0),
            health: health.unwrap_or_else(|_| Health::default()),
        }
    }
}

fn refuse(why: Refusal) -> Result<Vec<u8>> {
    Ok(sync::tell(&Tell::Refused { why })?)
}

/// Serves until the input ends, or for [`IDLE`] no request came or no answer was
/// taken.
pub fn run(root: Root) -> Result<()> {
    let mut server = Server::new(Reader::new(root));
    let mut pipe = Pipe::new(std::io::stdin(), std::io::stdout(), IDLE);
    serve(&mut server, &mut pipe)
}

fn is_report(payload: &[u8]) -> bool {
    matches!(sync::read_ask(payload), Ok(Ask::Report { .. }))
}

/// Answers what comes out of `pipe` until it ends.
pub fn serve(server: &mut Server, pipe: &mut Pipe<impl AsFd + Sync, impl AsFd>) -> Result<()> {
    let mut frames = sync::Frames::default();
    while let Some(bytes) = pipe.read()? {
        frames.push(&bytes);
        loop {
            let next = match frames.next_frame() {
                Ok(None) => break,
                // Only a report takes longer than the other side waits.
                Ok(Some((kind, payload))) if is_report(&payload) => {
                    let gone = server.gone.clone();
                    let answer = pipe.watch(&gone, || server.answer(kind, &payload))?;
                    if gone.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    answer?
                }
                Ok(Some((kind, payload))) => server.answer(kind, &payload)?,
                // There is no next frame to find.
                Err(_) => Next::End(refuse(Refusal::Malformed)?),
            };
            let (answer, last) = match next {
                Next::GoOn(answer) => (answer, false),
                Next::End(answer) => (answer, true),
            };
            if !pipe.write(&answer)? || last {
                return Ok(());
            }
            pipe.served();
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "serve/serve_tests.rs"]
mod tests;
