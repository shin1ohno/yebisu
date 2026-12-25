//! The crate root error.

/// Why something was not done. Why a connection ended is a [`Fault`](crate::Fault).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The connection this belongs to is over. Input is never kept for the
    /// next one: the person saw another picture when they made it.
    #[error("the host is not connected")]
    Offline,
    /// The host took no input while the queue filled. The connection ends,
    /// because dropping one key or press would change what the others mean.
    #[error("{0} messages wait for the host")]
    Full(usize),
    /// One text above about 4 MiB; nothing of it was sent.
    #[error("a text of {0} bytes is too long to send")]
    TooLong(usize),
    /// Only the link sends this message.
    #[error("the link sends this message itself")]
    Reserved,
    /// A message or a size that the wire does not allow.
    #[error(transparent)]
    Wire(#[from] yebisu_scene_wire::Error),
    /// The system gave no thread.
    #[error("no thread: {0}")]
    Thread(#[source] std::io::Error),
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
