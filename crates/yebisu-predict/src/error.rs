//! The crate root error. No variant carries typed text or screen content, so
//! printing an error cannot leak what the user typed.

/// Why the engine refused a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A screen without cells has nothing to predict on.
    #[error("the screen has no cells ({cols} x {rows})")]
    EmptyScreen { cols: u16, rows: u16 },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
