//! Why a connection could not be made or ended, in words for the person.

/// One reason. The connector gives some of them, the link finds the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    /// The connector could not reach the host.
    #[error("The host cannot be reached.")]
    Unreachable,
    /// The host's key is unknown or has changed.
    #[error("The host's key is not trusted.")]
    Untrusted,
    /// The host did not accept this device's key.
    #[error("The host refused this device's key.")]
    Refused,
    /// The host has no program that serves windows.
    #[error("yebisu-modhost is not installed on this host.")]
    NotInstalled,
    /// Another reason of the connector, in its own words.
    #[error("{text}")]
    Other { text: &'static str, retry: bool },
    /// The host ended the stream, between two messages or inside one.
    #[error("The host closed the connection.")]
    Closed,
    /// The host said an `error` and closed the stream right after it, as when
    /// another device took the session over. Its words are among the events.
    #[error("The host ended this connection.")]
    Dismissed,
    /// Reading or writing failed.
    #[error("The connection was lost.")]
    Lost,
    /// Nothing came from the host for too long.
    #[error("The host does not answer.")]
    Silent,
    /// The host took no input for so long that the queue was full.
    #[error("The host takes no input.")]
    Stuck,
    /// Three messages within a minute, or an envelope, broke the contract.
    #[error("The host sent data that yebisu does not understand.")]
    Broken,
    /// The host speaks another version of the wire.
    #[error("yebisu and yebisu-modhost do not fit together. Update both.")]
    Version,
}

impl Fault {
    /// Whether dialling again by itself can help. Where it cannot, the link
    /// waits for the person.
    pub fn retries(self) -> bool {
        match self {
            Self::Unreachable
            | Self::Closed
            | Self::Lost
            | Self::Silent
            | Self::Stuck
            | Self::Broken => true,
            Self::Untrusted
            | Self::Refused
            | Self::NotInstalled
            | Self::Version
            // Two devices would take the session from each other for ever.
            | Self::Dismissed => false,
            Self::Other { retry, .. } => retry,
        }
    }
}
