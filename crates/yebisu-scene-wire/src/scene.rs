//! A whole picture: what the host hands to the encoder and what the client
//! gets back. It needs nothing else to be painted.

use std::{collections::HashMap, sync::Arc};

use crate::{
    Notes, Op, PathShape, Tile,
    geometry::Area,
    op::{Paint, Resources},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub window: u32,
    /// Device pixels.
    pub width: u16,
    pub height: u16,
    /// Device pixels per logical point.
    pub scale: f32,
    /// Painted in this order over opaque black.
    pub ops: Vec<Op>,
    /// At least every tile that `ops` names.
    pub tiles: HashMap<u32, Arc<Tile>>,
    /// At least every path that `ops` names.
    pub paths: HashMap<u32, Arc<PathShape>>,
}

impl Scene {
    pub(crate) fn area(&self) -> Area {
        Area::window(self.width, self.height)
    }
}

impl Resources for Scene {
    fn tile(&self, id: u32) -> Option<&Tile> {
        self.tiles.get(&id).map(Arc::as_ref)
    }

    fn path(&self, id: u32) -> Option<&PathShape> {
        self.paths.get(&id).map(Arc::as_ref)
    }
}

/// The tile or path an operation names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Used {
    Tile(u32),
    Path(u32),
}

impl Paint {
    pub(crate) fn uses(&self) -> Option<Used> {
        match *self {
            Self::Mask { tile, .. } | Self::Image { tile, .. } => Some(Used::Tile(tile)),
            Self::Path { path, .. } => Some(Used::Path(path)),
            _ => None,
        }
    }
}

/// A picture with what is under it. Cheap to clone and to hand to a painter.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Acknowledge this once the frame is painted or a newer one replaced it.
    pub id: u32,
    pub scene: Arc<Scene>,
    /// Of this very picture. The caret and the painting agree.
    pub notes: Arc<Notes>,
}
