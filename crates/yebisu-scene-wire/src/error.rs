//! The crate root error. No variant carries text from the other side.

/// Why a message was refused or could not be made.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The bytes end inside a value.
    #[error("message ends early")]
    Truncated,
    /// Bytes are left after the last value.
    #[error("{0} bytes after the end of the message")]
    Trailing(usize),
    /// The envelope declares a length no message has.
    #[error("envelope declares {0} bytes")]
    Length(u32),
    /// The other side speaks another version of this wire.
    #[error("wire version {0}, not {current}", current = crate::limits::VERSION)]
    Version(u8),
    /// A tag, flag or type this version does not know.
    #[error("unknown {what} {value}")]
    Unknown { what: &'static str, value: u32 },
    /// More of something than the contract allows.
    #[error("{what}: {value} is more than {max}")]
    Limit {
        what: &'static str,
        value: u64,
        max: u64,
    },
    /// A value outside its range, or not finite.
    #[error("{0} is out of range")]
    Range(&'static str),
    /// An id that names nothing.
    #[error("unknown {what} {id}")]
    Missing { what: &'static str, id: u32 },
    /// An id that does not follow the ones before it.
    #[error("{what} {id} does not follow {last}")]
    Order {
        what: &'static str,
        id: u32,
        last: u32,
    },
    /// `DROP` names something the last frame of a window still uses.
    #[error("dropped id {0} is still on screen")]
    InUse(u32),
    /// The compressed body is damaged or does not have its declared length.
    #[error("compressed body is damaged")]
    Deflate,
    /// Text that is not UTF-8.
    #[error("text is not UTF-8")]
    Utf8,
    /// A control message that is not the JSON it should be.
    #[error("control message is not valid: {0:?}")]
    Json(serde_json::error::Category),
    /// A message type that this side only sends.
    #[error("message type {0} goes the other way")]
    Direction(u8),
    /// An epoch nobody asked for.
    #[error("epoch {got} was not asked for, the current one is {current}")]
    Epoch { got: u32, current: u32 },
    /// A frame for another window size or scale than asked for.
    #[error("frame has another size or scale than asked for")]
    Viewport,
    /// Too many frames wait for an acknowledgement; keep the newest scene.
    #[error("too many frames wait for an acknowledgement")]
    Busy,
    /// The stream failed.
    #[error("stream error: {0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// Whether the place of the next message is lost, or no message can be
    /// understood: the link must close. After every other error the stream
    /// stands at the next message and `RESYNC` repairs the picture.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::Truncated | Self::Length(_) | Self::Version(_) | Self::Io(_)
        )
    }

    pub(crate) fn limit(what: &'static str, value: usize, max: usize) -> Self {
        Self::Limit {
            what,
            value: value as u64,
            max: max as u64,
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.classify())
    }
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Refuses `value` above `max`.
pub(crate) fn at_most(what: &'static str, value: usize, max: usize) -> Result<()> {
    if value > max {
        return Err(Error::limit(what, value, max));
    }
    Ok(())
}

/// Refuses a number that is not finite or outside `min..=max`.
pub(crate) fn within(what: &'static str, value: f32, min: f32, max: f32) -> Result<()> {
    // NaN fails both comparisons.
    if value >= min && value <= max {
        return Ok(());
    }
    Err(Error::Range(what))
}
