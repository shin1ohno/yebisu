//! Hand-made sessions for tests; never a score.

use crate::{
    keys,
    recording::{Entry, Header, Note, Recording, Tty, VERSION},
    session::Session,
};
use sheprd_backend::ClientPaneInputEvent;

/// Builds a recording of a 20 x 6 terminal.
pub struct Tape(pub Recording);

impl Tape {
    pub fn new() -> Self {
        Self(Recording {
            header: Header {
                v: VERSION,
                name: "tape".to_owned(),
                program: "tape".to_owned(),
                cols: 20,
                rows: 6,
                ..Header::default()
            },
            entries: Vec::new(),
        })
    }

    /// The program printed `text` at `ms`.
    pub fn out(mut self, ms: u64, text: &str) -> Self {
        self.0.entries.push(Entry::Output {
            t: ms * 1000,
            bytes: text.as_bytes().to_vec(),
        });
        self
    }

    pub fn event(mut self, ms: u64, event: ClientPaneInputEvent, secret: bool) -> Self {
        let t = ms * 1000;
        self.0.entries.push(Entry::Input {
            t,
            event,
            note: Note {
                press: t,
                input: true,
                secret,
                step: 0,
            },
        });
        self
    }

    /// One character is typed at `ms`.
    pub fn key(self, ms: u64, text: &str) -> Self {
        self.event(ms, keys::text(text), false)
    }

    pub fn named(self, ms: u64, name: &str) -> Self {
        let event = keys::parse(name).unwrap_or_else(|error| panic!("{name}: {error}"));
        self.event(ms, event, false)
    }

    pub fn tty(mut self, ms: u64, echo: bool, canon: bool) -> Self {
        self.0.entries.push(Entry::Tty {
            t: ms * 1000,
            tty: Tty { echo, canon },
        });
        self
    }

    pub fn session(&self) -> Session {
        Session::new(&self.0).unwrap_or_else(|error| panic!("session: {error}"))
    }
}

/// `$ ` and then `text` typed 200 ms apart, echoed after 2 ms.
pub fn typed(text: &str) -> Tape {
    let mut tape = Tape::new().out(0, "$ ");
    let mut at = 1000;
    for c in text.chars() {
        let c = c.to_string();
        tape = tape.key(at, &c).out(at + 2, &c);
        at += 200;
    }
    tape
}
