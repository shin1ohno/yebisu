//! What unpacking takes, reckoned before it is done. Every number here is from the
//! sources of the readers, for the worst file of its form. The tests make one of each
//! form (`forms.rs`) and measure it (`room_tests.rs`).
use image::ImageFormat;

/// For each dot of the width: the few rows that a reader works on. A JPEG of four
/// colours with a quarter of the samples each way takes most, 680 bytes.
const ROW: u64 = 768;
/// What is kept of a part of the file, beside what is in it.
const PART: u64 = 512;
/// The tables of a WebP for each byte that describes them: 153 bytes can make 79 KiB.
const TABLES: u64 = 520;
/// Bytes of a sample that waits for the rest of its picture.
const SAMPLE: u64 = 2;

/// A picture with all that its reader keeps until it is finished.
pub(super) fn of_picture(
    kind: ImageFormat,
    (width, height): (u32, u32),
    finished: u64,
    bytes: &[u8],
) -> u64 {
    let (width, height) = (u64::from(width), u64::from(height));
    let dots = width.saturating_mul(height);
    let waiting = match kind {
        // The numbers of the colours, before they are colours.
        ImageFormat::Gif => dots,
        ImageFormat::Jpeg => {
            // Of four whole colours, where the head is none of the usual ones.
            let most = || 4 * (width + 31) * (height + 31);
            SAMPLE * waiting_samples(bytes).unwrap_or_else(most)
        }
        // The canvas and the frame of one that moves. One with loss that can be seen
        // through takes almost as much.
        ImageFormat::WebP => dots.saturating_mul(8),
        // A PNG is finished row by row, in seven passes too.
        _ => 0,
    };
    let all = finished.saturating_add(waiting);
    all.saturating_add(ROW * width)
}

/// What is kept because of what stands in the file, whatever the size of the picture.
pub(super) fn of_parts(kind: ImageFormat, bytes: &[u8]) -> u64 {
    // No more can be in a part than in the file.
    let size = |size: u32| u64::from(size).min(bytes.len() as u64);
    match kind {
        // Texts, which can grow to twice their size, and what a camera wrote.
        ImageFormat::Png => {
            let parts = bytes.windows(8).filter_map(|head| {
                let (long, name) = head.split_first_chunk::<4>()?;
                let is_kept = matches!(name, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf");
                is_kept.then(|| PART + 2 * size(u32::from_be_bytes(*long)))
            });
            parts.sum()
        }
        // Pieces of a profile and of what a camera wrote. An FF in the data of a
        // picture has a zero behind it.
        ImageFormat::Jpeg => {
            let parts = bytes.windows(2);
            let parts = parts.filter(|two| matches!(two, [0xff, 0xe1 | 0xe2]));
            PART * parts.count() as u64
        }
        // Only one part that is packed without loss is read, with up to 65,536 sets of
        // tables whatever it says.
        ImageFormat::WebP => {
            let parts = bytes.windows(8).filter_map(|head| {
                let (name, long) = head.split_first_chunk::<4>()?;
                let long = u32::from_le_bytes(long.try_into().ok()?);
                matches!(name, b"VP8L" | b"ALPH").then(|| size(long))
            });
            TABLES * parts.max().unwrap_or(0)
        }
        _ => 0,
    }
}

/// The samples of a JPEG that wait for the rest of their picture: none where its first
/// scan has all colours and no more passes follow, and all in every other form.
/// Nothing where the head is not read by its plain grammar, one part behind the other:
/// the reader forgives more, so it could see another head than this one.
fn waiting_samples(bytes: &[u8]) -> Option<u64> {
    let mut rest = bytes.strip_prefix(&[0xff, 0xd8])?;
    let mut frame = None;
    loop {
        let [0xff, name, high, low, ..] = *rest else {
            return None;
        };
        let size = usize::from(u16::from_be_bytes([high, low])) + 2;
        let part = rest.get(4..size)?;
        rest = rest.get(size..)?;
        match (name, part) {
            (0xc0..=0xc2, [_, _, _, _, _, _, colours @ ..]) => frame = Some((name, part, colours)),
            (0xda, [colours, ..]) => {
                let (name, head, all) = frame?;
                let (all, _) = all.as_chunks::<3>();
                if name != 0xc2 && usize::from(*colours) == all.len() {
                    return Some(0);
                }
                return samples(head, all);
            }
            // The reader takes one byte more of a first part that is as short as this.
            (0xe0, [_, _, _, _]) => return None,
            (0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe, _) => {}
            _ => return None,
        }
    }
}

/// All samples of a frame, in whole blocks.
fn samples(head: &[u8], colours: &[[u8; 3]]) -> Option<u64> {
    let [_, high, low, wide, narrow, ..] = *head else {
        return None;
    };
    let side = |high, low, most: u64| u64::from(u16::from_be_bytes([high, low])).div_ceil(8 * most);
    let factors = || {
        colours
            .iter()
            .map(|[_, factors, _]| (u64::from(factors >> 4), u64::from(factors & 15)))
    };
    let most_wide = factors().map(|(wide, _)| wide).max()?.max(1);
    let most_high = factors().map(|(_, high)| high).max()?.max(1);
    let units = side(wide, narrow, most_wide) * side(high, low, most_high);
    Some(64 * units * factors().map(|(wide, high)| wide * high).sum::<u64>())
}

#[cfg(test)]
#[path = "need_tests.rs"]
mod tests;
