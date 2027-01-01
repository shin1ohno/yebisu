//! One night in one file: the report, and the recordings that prove it.
//!
//! ```text
//! "YRNB" version=2
//! u32    length of the head
//! head   JSON: Head
//! ...    segments as the recorder exports them, then index files, by offset
//! ```

use serde::{Deserialize, Serialize};
use std::ops::Range;
use yebisu_recall::{Error, Result, model::TerminalUid, report::FullReport};

pub const MAGIC: &[u8; 4] = b"YRNB";
pub const VERSION: u8 = 2;
const BEFORE_HEAD: usize = 9;

/// A stretch of the file, from the end of the head.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Part(pub u64, pub u64);

#[derive(Debug, Serialize, Deserialize)]
pub struct Shown {
    pub uid: TerminalUid,
    pub name: String,
    pub program: String,
    pub segments: Vec<Part>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Head {
    /// With what Git and the agents' own records told, where it is known.
    pub report: FullReport,
    pub terminals: Vec<Shown>,
    /// Index files, the oldest first.
    pub text: Vec<Part>,
}

/// Reads the head, and says where the parts begin.
pub fn open(bytes: &[u8]) -> Result<(Head, usize)> {
    let head = bytes.get(..BEFORE_HEAD).ok_or(Error::Truncated("night file"))?;
    if head[..4] != *MAGIC || head[4] != VERSION {
        return Err(Error::Invalid("night file"));
    }
    let len = u32::from_le_bytes([head[5], head[6], head[7], head[8]]) as usize;
    let end = BEFORE_HEAD.checked_add(len).ok_or(Error::Truncated("night file"))?;
    let json = bytes.get(BEFORE_HEAD..end).ok_or(Error::Truncated("night file"))?;
    let head = serde_json::from_slice(json).map_err(|_| Error::Invalid("night file"))?;
    Ok((head, end))
}

/// Where a part is in a file of `len` bytes whose parts begin at `start`.
pub fn place(part: Part, start: usize, len: usize) -> Result<Range<usize>> {
    let from = usize::try_from(part.0).ok().and_then(|at| at.checked_add(start));
    let to = from.and_then(|from| from.checked_add(usize::try_from(part.1).ok()?));
    match (from, to) {
        (Some(from), Some(to)) if to <= len => Ok(from..to),
        _ => Err(Error::Truncated("night file")),
    }
}

/// Puts a file together from its head and the bytes its parts point to.
pub fn write(head: &Head, parts: &[u8]) -> Result<Vec<u8>> {
    let json = serde_json::to_vec(head).map_err(|_| Error::Invalid("night file"))?;
    let len = u32::try_from(json.len()).map_err(|_| Error::Invalid("night file"))?;
    let mut out = Vec::with_capacity(BEFORE_HEAD + json.len() + parts.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(parts);
    Ok(out)
}
