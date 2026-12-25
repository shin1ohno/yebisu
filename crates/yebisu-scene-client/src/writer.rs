//! The writing thread of one connection.

use std::{io::Write, time::Instant};

use yebisu_scene_wire::{ClientControl, ClientMessage, Result as WireResult};

use crate::{
    Fault,
    outbox::Item,
    reader::{EndsWith, Session},
};

/// Sends `hello`, then what is queued. After a failure it sends nothing more
/// but stays: a host that hangs up may have said why, and the reader is the one
/// to find that out.
pub(crate) fn run(session: &Session, mut stream: Box<dyn Write + Send>, hello: ClientControl) {
    let _ends = EndsWith(&session.outbox);
    let mut writer = Writer {
        session,
        epoch: session.decoder().epoch(),
    };
    let mut fails = false;
    let mut next = Some(Item::Control(hello));
    while let Some(item) = next {
        // What could not be sent was checked when it was queued.
        let Ok(bytes) = writer.bytes(item) else {
            session.outbox.end(Fault::Broken);
            return;
        };
        if !fails
            && stream
                .write_all(&bytes)
                .and_then(|()| stream.flush())
                .is_err()
        {
            fails = true;
            let until = Instant::now() + session.timing.verdict;
            session.outbox.unheard(until);
        }
        next = session.outbox.next();
    }
}

struct Writer<'a> {
    session: &'a Session,
    /// The highest epoch the host has heard of.
    epoch: u32,
}

impl Writer<'_> {
    /// Empty when the message no longer means anything.
    fn bytes(&mut self, item: Item) -> WireResult<Vec<u8>> {
        let message = match item {
            // A resize has started a later epoch since.
            Item::Resync { epoch, .. } if epoch <= self.epoch => return Ok(Vec::new()),
            Item::Resync { epoch, reason } => {
                self.epoch = epoch;
                ClientMessage::Resync(reason)
            }
            // The host has forgotten that frame.
            Item::Ack { epoch, .. } if epoch != self.epoch => return Ok(Vec::new()),
            Item::Ack { frame, .. } => ClientMessage::Ack(frame),
            Item::Ping(n) => ClientMessage::Control(ClientControl::Ping { n }),
            Item::Control(control) => {
                if let (ClientControl::Resize { .. }, Some(viewport)) =
                    (&control, control.viewport())
                {
                    // Here and not where it was queued: the reader takes
                    // messages of the old size until the host is told.
                    self.epoch = self.session.decoder().begin(viewport)?;
                }
                ClientMessage::Control(control)
            }
        };
        message.to_bytes(self.epoch)
    }
}
