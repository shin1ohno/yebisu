//! `TILE`: glyph masks, icons and pictures, sent once by id. One or more of
//! `u32 id, u8 format, u16 width, u16 height`, then the pixels.

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::at_most,
    limits::{MAX_TILE_PIXELS, MAX_TILE_SIDE, MAX_TILES},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TileFormat {
    /// One byte of coverage per pixel, for [`Mask`](crate::Paint::Mask).
    Coverage = 0,
    /// Blue, green, red, alpha; straight alpha. For [`Image`](crate::Paint::Image).
    Bgra = 1,
}

impl TileFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Coverage => 1,
            Self::Bgra => 4,
        }
    }
}

/// Pixels, top row first, without padding. Always as large as it says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    format: TileFormat,
    width: u16,
    height: u16,
    bytes: Box<[u8]>,
}

impl Tile {
    pub fn new(
        format: TileFormat,
        width: u16,
        height: u16,
        bytes: impl Into<Box<[u8]>>,
    ) -> Result<Self> {
        let bytes = bytes.into();
        if byte_count(format, width, height)? != bytes.len() {
            return Err(Error::Range("tile bytes"));
        }
        Ok(Self {
            format,
            width,
            height,
            bytes,
        })
    }

    /// A tile of pixels that may be larger than a tile can be, and the whole
    /// number it was divided by to fit: 1 when nothing was lost. A source
    /// rectangle in the original's pixels has to be divided by it too.
    pub fn shrunk(
        format: TileFormat,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(Self, u32)> {
        Self::divided(format, width, height, bytes, 1)
    }

    /// [`shrunk`](Self::shrunk) by at least `least`: a picture shown much
    /// smaller than it is need not cross the link whole.
    pub fn divided(
        format: TileFormat,
        width: u32,
        height: u32,
        bytes: &[u8],
        least: u32,
    ) -> Result<(Self, u32)> {
        let side = |side: u32| usize::try_from(side).map_err(|_| Error::Range("tile side"));
        let (width, height) = (side(width)?, side(height)?);
        let count = width.checked_mul(height).and_then(|pixels| {
            let own = pixels.checked_mul(format.bytes_per_pixel())?;
            (own > 0 && own == bytes.len()).then_some(own)
        });
        count.ok_or(Error::Range("tile bytes"))?;
        let fits = |by: usize| {
            let (w, h) = (width.div_ceil(by), height.div_ceil(by));
            w.max(h) <= MAX_TILE_SIDE.into() && w * h <= MAX_TILE_PIXELS
        };
        // Ends at the longer side, which makes one pixel.
        let longer = width.max(height);
        let least = usize::try_from(least).map_or(longer, |least| least.clamp(1, longer));
        let by = (least..=longer).find(|by| fits(*by)).unwrap_or(1);
        let side =
            |side: usize| u16::try_from(side.div_ceil(by)).map_err(|_| Error::Range("tile side"));
        let (w, h) = (side(width)?, side(height)?);
        let bytes = if by == 1 {
            bytes.to_vec()
        } else {
            averaged(format, width, bytes, by)
        };
        let by = u32::try_from(by).map_err(|_| Error::Range("tile side"))?;
        Ok((Self::new(format, w, h, bytes)?, by))
    }

    pub fn format(&self) -> TileFormat {
        self.format
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Every pixel the average of a square of `by` by `by`, colours weighted by
/// their alpha.
fn averaged(format: TileFormat, width: usize, bytes: &[u8], by: usize) -> Vec<u8> {
    let rows = bytes.chunks(width * format.bytes_per_pixel());
    let rows: Vec<&[u8]> = rows.collect();
    let mut out = Vec::new();
    for band in rows.chunks(by) {
        for left in (0..width).step_by(by) {
            let right = (left + by).min(width);
            let pixels = band.iter().flat_map(|row| {
                let size = format.bytes_per_pixel();
                row.get(left * size..right * size)
                    .unwrap_or_default()
                    .chunks_exact(size)
            });
            let mut count = 0_u64;
            let (mut color, mut alpha) = ([0_u64; 3], 0_u64);
            for pixel in pixels {
                count += 1;
                match *pixel {
                    [value] => alpha += u64::from(value),
                    [b, g, r, a] => {
                        alpha += u64::from(a);
                        for (sum, value) in color.iter_mut().zip([b, g, r]) {
                            *sum += u64::from(value) * u64::from(a);
                        }
                    }
                    _ => {}
                }
            }
            let mean = |sum: u64, count: u64| {
                let count = count.max(1);
                u8::try_from((sum + count / 2) / count).unwrap_or(u8::MAX)
            };
            if format == TileFormat::Bgra {
                out.extend(color.map(|sum| mean(sum, alpha)));
            }
            out.push(mean(alpha, count));
        }
    }
    out
}

fn byte_count(format: TileFormat, width: u16, height: u16) -> Result<usize> {
    for side in [width, height] {
        if side == 0 {
            return Err(Error::Range("tile side"));
        }
        at_most("tile side", side.into(), MAX_TILE_SIDE.into())?;
    }
    let pixels = usize::from(width) * usize::from(height);
    at_most("tile pixels", pixels, MAX_TILE_PIXELS)?;
    Ok(pixels * format.bytes_per_pixel())
}

/// Bytes of one entry in a `TILE` body, without its pixels.
pub(crate) const TILE_HEADER_BYTES: usize = 9;

/// Appends one entry; a `TILE` body is one or more of them.
pub(crate) fn put_tile(out: &mut Vec<u8>, id: u32, tile: &Tile) {
    out.put_u32(id);
    out.put_u8(tile.format as u8);
    out.put_u16(tile.width);
    out.put_u16(tile.height);
    out.put(&tile.bytes);
}

pub(crate) fn read_tiles(body: &[u8]) -> Result<Vec<(u32, Tile)>> {
    let mut reader = Reader::new(body);
    let mut tiles = Vec::new();
    loop {
        at_most("tiles", tiles.len() + 1, MAX_TILES)?;
        let id = reader.u32()?;
        let format = match reader.u8()? {
            0 => TileFormat::Coverage,
            1 => TileFormat::Bgra,
            value => {
                return Err(Error::Unknown {
                    what: "tile format",
                    value: value.into(),
                });
            }
        };
        let (width, height) = (reader.u16()?, reader.u16()?);
        let bytes = reader.take(byte_count(format, width, height)?)?;
        tiles.push((id, Tile::new(format, width, height, bytes)?));
        if reader.is_empty() {
            return Ok(tiles);
        }
    }
}
