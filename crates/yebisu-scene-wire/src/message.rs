//! Whole messages other than frames: what each side sends and may receive.
//! `ACK` is a `u32` frame id, `RESYNC` a `u8` reason, `DROP` a `u16` count and
//! `u32` ids of tiles, then the same of paths.

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    control::{ClientControl, HostControl, control_body, read_control},
    envelope::{MessageType, RawMessage, seal},
    error::at_most,
    limits::{MAX_PATHS, MAX_TILES},
};

/// Why the client wants to start over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ResyncReason {
    /// A message broke the contract.
    BadMessage = 1,
    /// The client lost its textures or its memory of the lists.
    LostState = 2,
}

/// What the host receives. The epoch is in the [`RawMessage`]: `hello`,
/// `resize` and `RESYNC` start it, `ACK` belongs to it.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientMessage {
    Control(ClientControl),
    /// The client has taken this frame, and with it all earlier ones.
    Ack(u32),
    Resync(ResyncReason),
}

impl ClientMessage {
    /// Reads and checks a message from the client.
    pub fn read(message: &RawMessage) -> Result<Self> {
        let mut reader = Reader::new(&message.body);
        match message.kind {
            MessageType::Control => read_control(&message.body).map(Self::Control),
            MessageType::Ack => {
                let frame = reader.u32()?;
                reader.finish()?;
                Ok(Self::Ack(frame))
            }
            MessageType::Resync => {
                let reason = match reader.u8()? {
                    1 => ResyncReason::BadMessage,
                    2 => ResyncReason::LostState,
                    value => {
                        return Err(Error::Unknown {
                            what: "resync reason",
                            value: value.into(),
                        });
                    }
                };
                reader.finish()?;
                Ok(Self::Resync(reason))
            }
            kind => Err(Error::Direction(kind as u8)),
        }
    }

    /// The bytes to send.
    pub fn to_bytes(&self, epoch: u32) -> Result<Vec<u8>> {
        match self {
            Self::Control(control) => seal(MessageType::Control, epoch, &control_body(control)?),
            Self::Ack(frame) => seal(MessageType::Ack, epoch, &frame.to_le_bytes()),
            Self::Resync(reason) => seal(MessageType::Resync, epoch, &[*reason as u8]),
        }
    }
}

impl HostControl {
    /// The bytes to send.
    pub fn to_bytes(&self, epoch: u32) -> Result<Vec<u8>> {
        seal(MessageType::Control, epoch, &control_body(self)?)
    }

    pub(crate) fn read(body: &[u8]) -> Result<Self> {
        read_control(body)
    }
}

/// `DROP`: ids that no later frame uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dropped {
    pub tiles: Vec<u32>,
    pub paths: Vec<u32>,
}

impl Dropped {
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty() && self.paths.is_empty()
    }

    pub fn put(&self, out: &mut Vec<u8>) {
        for ids in [&self.tiles, &self.paths] {
            out.put_u16(u16::try_from(ids.len()).unwrap_or(u16::MAX));
            for id in ids {
                out.put_u32(*id);
            }
        }
    }

    pub fn read(body: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        let mut ids = |what, max| -> Result<Vec<u32>> {
            let count = usize::from(reader.u16()?);
            at_most(what, count, max)?;
            (0..count).map(|_| reader.u32()).collect()
        };
        let dropped = Self {
            tiles: ids("dropped tiles", MAX_TILES)?,
            paths: ids("dropped paths", MAX_PATHS)?,
        };
        reader.finish()?;
        Ok(dropped)
    }
}
