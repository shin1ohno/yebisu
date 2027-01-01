//! The wire between a host that runs Herdr's windows and the iPad that shows
//! them, free of GPUI, IO threads and platforms. The contract is
//! docs/remote-scene.md.
//!
//! Host: a [`Scene`] and its [`Notes`] go into a [`FrameEncoder`]; its bytes go
//! to the client. [`ClientMessage::read`] understands what comes back.
//!
//! Client: [`read_message`] cuts the stream, [`FrameDecoder::apply`] checks each
//! message as a whole and yields [`Frame`]s that need nothing else to be
//! painted. After an error that is not [fatal](Error::is_fatal), ask
//! [`Strikes`] and send [`FrameDecoder::resync`].

mod bytes;
mod control;
mod debug;
mod decoder;
mod diff;
mod encoder;
mod envelope;
mod error;
mod frame_body;
mod gallery;
mod geometry;
pub mod limits;
mod load;
mod merge;
mod message;
mod notes;
mod notes_delta;
mod op;
mod op_codec;
mod path;
mod scene;
mod shelf;
mod strikes;
mod tidy;
mod tile;

pub use control::{Button, ClientControl, FolderEntry, FolderPage, HostControl, Mods, Phase, Pick};
pub use decoder::{FrameDecoder, Update};
pub use encoder::{Budget, Encoded, FrameEncoder};
pub use envelope::{MessageType, RawMessage, read_message};
pub use error::{Error, Result};
pub use gallery::{
    GalleryAnswer, GalleryAsk, GalleryFacts, GalleryItem, GalleryKind, GalleryStep,
    GalleryStepState, GalleryTool,
};
pub use geometry::{Area, Fix, Matrix, Rect, Rgba, Viewport};
pub use message::{ClientMessage, ResyncReason};
pub use notes::{Kinds, Notes, Region, TextLine};
pub use op::{Background, Inset, Op, Paint, Stop};
pub use path::{Contour, PathShape, Segment};
pub use scene::{Frame, Scene};
pub use strikes::{Strikes, Verdict};
pub use tile::{Tile, TileFormat};
