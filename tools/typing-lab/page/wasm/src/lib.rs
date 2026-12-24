//! The app's own terminal core (`sheprd-terminal`, on alacritty's grid) and
//! its predicted echo (`yebisu-predict`), compiled for the typing page.
//!
//! The page makes three of these: the server's own screen, the old view (no
//! prediction) and the new one. All three read the same program output; only
//! the time at which the page feeds them differs.
//!
//! Times are milliseconds of the page's clock. Key events are the JSON form of
//! `ClientPaneInputEvent`, which is also what the lab's recordings hold.

mod answer;
mod error;
mod pack;
mod terminal;

pub use error::{Error, Result};
pub use terminal::Terminal;
