//! The photos of a message: names, sizes and states, never the bytes.
use super::clean;
use crate::{Error, Result};
use unicode_segmentation::UnicodeSegmentation;

/// The most photos in one message.
pub const MAX_ATTACHMENTS: usize = 8;
/// The most bytes of one photo after it is encoded.
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// The most bytes of all photos in all drafts.
pub const MAX_ALL_IMAGE_BYTES: usize = 128 * 1024 * 1024;
/// The most pixels of one photo.
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
/// The longest name a photo shows, in visible characters.
const MAX_NAME: usize = 64;
/// The longest name a photo shows, in bytes.
const MAX_NAME_BYTES: usize = 256;

/// Names one photo; `Desk::new_photo` gives each number once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttachmentId(pub u64);

/// Why a photo cannot go with the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AttachFailure {
    /// The photo could not be read.
    #[error("This photo could not be read.")]
    Unreadable,
    /// The photo is not an image that yebisu knows.
    #[error("This kind of file cannot be sent.")]
    Unsupported,
    /// The photo is too large, also after it was made smaller.
    #[error("This photo is too large.")]
    TooLarge,
    /// The drafts hold too many bytes of photos.
    #[error("Too many photos wait in drafts. Send or discard one.")]
    NoRoom,
}

/// How far a photo is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentState {
    /// The photo is read and encoded.
    Loading,
    /// The photo can go.
    Ready {
        /// The size after it is encoded.
        bytes: usize,
        /// The width in pixels.
        width: u32,
        /// The height in pixels.
        height: u32,
    },
    /// The photo cannot go; the person removes it.
    Failed(AttachFailure),
}

/// One photo of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// The number of the photo.
    pub id: AttachmentId,
    /// A short name that is safe to show.
    pub name: String,
    /// How far the photo is.
    pub state: AttachmentState,
}

impl Attachment {
    /// The bytes this photo holds in memory.
    pub fn bytes(&self) -> usize {
        match self.state {
            AttachmentState::Ready { bytes, .. } => bytes,
            AttachmentState::Loading | AttachmentState::Failed(_) => 0,
        }
    }
}

/// Checks a photo that was encoded, with `room` bytes left.
pub(super) fn checked(bytes: usize, width: u32, height: u32, room: usize) -> AttachmentState {
    let failure = if bytes == 0 || width == 0 || height == 0 {
        AttachFailure::Unreadable
    } else if bytes > MAX_IMAGE_BYTES || u64::from(width) * u64::from(height) > MAX_PIXELS {
        AttachFailure::TooLarge
    } else if bytes > room {
        AttachFailure::NoRoom
    } else {
        return AttachmentState::Ready {
            bytes,
            width,
            height,
        };
    };
    AttachmentState::Failed(failure)
}

/// The bytes that `list` holds.
pub(super) fn held(list: &[Attachment]) -> usize {
    list.iter()
        .fold(0, |sum, photo| sum.saturating_add(photo.bytes()))
}

/// True when `list` needs the bytes of this photo; one that failed cannot go.
pub(super) fn uses(list: &[Attachment], id: AttachmentId) -> bool {
    list.iter()
        .any(|photo| photo.id == id && !matches!(photo.state, AttachmentState::Failed(_)))
}

/// Adds a photo that loads.
pub(super) fn add(list: &mut Vec<Attachment>, id: AttachmentId, name: &str) -> Result<()> {
    if list.len() >= MAX_ATTACHMENTS {
        return Err(Error::Full("the photo list"));
    }
    if list.iter().any(|photo| photo.id == id) {
        return Err(Error::Invalid("the photo"));
    }
    list.push(Attachment {
        id,
        name: shown_name(name),
        state: AttachmentState::Loading,
    });
    Ok(())
}

/// Ends the load of a photo; false when `list` has no such load.
pub(super) fn settle(list: &mut [Attachment], id: AttachmentId, state: AttachmentState) -> bool {
    let photo = list
        .iter_mut()
        .find(|photo| photo.id == id && photo.state == AttachmentState::Loading);
    if let Some(photo) = photo {
        photo.state = state;
        return true;
    }
    false
}

/// A name on one line, without characters that hide or turn text.
fn shown_name(name: &str) -> String {
    let mut output = String::new();
    // A name from a file can be huge: read only what can be shown.
    let start: String = name.chars().take(MAX_NAME_BYTES).collect();
    let line = clean(&start).replace(['\n', '\t'], " ");
    let line = line.replace(
        |c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'),
        "",
    );
    for piece in line.trim().graphemes(true).take(MAX_NAME) {
        if output.len() + piece.len() > MAX_NAME_BYTES {
            break;
        }
        output.push_str(piece);
    }
    if output.is_empty() {
        output.push_str("Photo");
    }
    output
}
