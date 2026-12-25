//! The iPad's side of docs/remote-scene.md, free of GPUI, SSH and iOS.
//!
//! [`Link`] keeps one connection to a host alive on its own threads. The app
//! gives it something that dials ([`Connect`]) and waits on its [`Doorbell`];
//! nothing it calls blocks. [`Link::take`] hands over [`News`]: the state, the
//! newest frame of each window and the events in order. [`Screen`] says which
//! [`Shown`] to paint, and input goes to the connection that picture came from.
//!
//! The rest has no threads: [`tap`] and [`pan`] say what a finger meant, [`Keys`]
//! what the key row sends, [`Surroundings`] and [`Placement`] where the picture
//! is, and [`Textures`] what may be kept for painting.
//!
//! ```text
//!   Connect ─ halves ─► reader ─ decoder ─► Mailbox ─ Doorbell ─► Link::take
//!                       writer ◄─ Outbox ◄─ Uplink ◄─ Shown (input, painted)
//!                       supervisor: pings, ends, waits, dials again
//! ```

mod connect;
mod doorbell;
mod error;
mod fault;
mod health;
mod keys;
mod link;
mod mailbox;
mod outbox;
mod place;
mod reader;
mod screen;
mod shown;
mod status;
mod textures;
mod timing;
mod touch;
mod writer;

pub use connect::{Close, Connect, Halves};
pub use doorbell::Doorbell;
pub use error::{Error, Result};
pub use fault::Fault;
pub use keys::{KeyWindow, Keys, Latch, Modifier, RowKey};
pub use link::{Client, Link};
pub use mailbox::{Event, Host, MAX_WAITING_EVENTS, News, OpenWindow};
pub use outbox::{MAX_WAITING_INPUT, Uplink};
pub use place::{Bounds, Fit, Insets, Placement, Settled, Surroundings};
pub use screen::Screen;
pub use shown::Shown;
pub use status::Status;
pub use textures::Textures;
pub use timing::Timing;
pub use touch::{FINGER, Pan, Point, Tap, pan, tap};
