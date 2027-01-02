//! The picture of an entry. It is a file of the host that comes in parts; what
//! comes is untrusted, so its size is bounded before and after it is unpacked.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use yebisu_scene_wire::ClientControl;

pub(super) use crate::remote_scene::sheet::picture::{texture, unpack};

/// Of the file.
const MAX_BYTES: usize = 12 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Look {
    /// The host has none.
    #[default]
    None,
    Loading,
    /// All of it is here, or being unpacked.
    Whole,
    /// It cannot be shown.
    Broken,
}

/// The file on its way.
#[derive(Debug, Default)]
pub(super) struct Picture {
    /// The host's path, used to ask for it and for nothing else.
    path: String,
    bytes: Vec<u8>,
    asked: Option<u32>,
    look: Look,
}

/// A part as the host sent it.
#[derive(Debug)]
pub(super) struct Part {
    pub(super) offset: u64,
    pub(super) total: u64,
    pub(super) data: String,
    pub(super) error: String,
}

impl Picture {
    pub(super) fn look(&self) -> Look {
        self.look
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    /// The host named this file. The same one again changes nothing.
    pub(super) fn want(&mut self, path: String) {
        if self.path == path && self.look != Look::Broken {
            return;
        }
        *self = Self {
            look: if path.is_empty() {
                Look::None
            } else {
                Look::Loading
            },
            path,
            ..Self::default()
        };
    }

    /// The next question, if one part is wanted and none is on its way.
    pub(super) fn next(&mut self, id: u32) -> Option<ClientControl> {
        if self.look != Look::Loading || self.asked.is_some() {
            return None;
        }
        self.asked = Some(id);
        Some(ClientControl::Fetch {
            id,
            path: self.path.clone(),
            offset: self.bytes.len() as u64,
        })
    }

    pub(super) fn is_asked(&self, id: u32) -> bool {
        self.asked == Some(id)
    }

    /// The connection is gone; the parts that are here still count.
    pub(super) fn lost(&mut self) {
        self.asked = None;
    }

    /// Takes a part. Returns the file once it is whole.
    pub(super) fn put(&mut self, part: &Part) -> Option<Vec<u8>> {
        self.asked = None;
        let Some(bytes) = self.read(part) else {
            self.broken();
            return None;
        };
        self.bytes.extend(bytes);
        if self.bytes.len() as u64 != part.total {
            return None;
        }
        self.look = Look::Whole;
        Some(std::mem::take(&mut self.bytes))
    }

    /// The part's bytes, if it is the one that was asked for and fits.
    fn read(&self, part: &Part) -> Option<Vec<u8>> {
        let here = self.bytes.len();
        if !part.error.is_empty() || part.offset != here as u64 || part.total > MAX_BYTES as u64 {
            return None;
        }
        let bytes = STANDARD.decode(&part.data).ok()?;
        let after = (here + bytes.len()) as u64;
        (!bytes.is_empty() && after <= part.total).then_some(bytes)
    }

    pub(super) fn broken(&mut self) {
        self.look = Look::Broken;
        self.bytes = Vec::new();
    }
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
