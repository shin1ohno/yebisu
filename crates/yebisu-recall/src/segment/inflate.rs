//! Unpacking a zstd frame from anybody, in Rust, into bounded memory.

use super::blocks::Blocks;
use crate::{Error, Result};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};

const WHAT: &str = "segment body";

/// Unpacks `frame`, which must be one whole frame that declares its size, at
/// most `limit`. Memory stays below about three times the declared size: a block
/// that goes beyond it is refused before it is unpacked.
pub(crate) fn inflate(frame: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut rest = frame;
    let mut decoder = FrameDecoder::new();
    decoder.init(&mut rest).map_err(|_| Error::Invalid(WHAT))?;
    let declared = usize::try_from(decoder.content_size())
        .ok()
        .filter(|declared| *declared <= limit)
        .ok_or(Error::TooLarge {
            what: WHAT,
            got: decoder.content_size(),
            limit: limit as u64,
        })?;
    let mut out = Vec::with_capacity(declared);
    let mut blocks = Blocks::default();
    let mut unpacked = 0;
    while !decoder.is_finished() {
        unpacked += blocks.measure(rest)?.unpacked;
        if unpacked > declared {
            return Err(Error::TooLarge {
                what: WHAT,
                got: unpacked as u64,
                limit: declared as u64,
            });
        }
        decoder
            .decode_blocks(&mut rest, BlockDecodingStrategy::UptoBlocks(1))
            .map_err(|_| Error::Invalid(WHAT))?;
        decoder.collect_to_writer(&mut out)?;
    }
    if out.len() != declared || unpacked != declared || !rest.is_empty() {
        return Err(Error::Invalid(WHAT));
    }
    Ok(out)
}

#[cfg(all(test, feature = "write"))]
#[path = "inflate_tests.rs"]
pub(super) mod tests;
