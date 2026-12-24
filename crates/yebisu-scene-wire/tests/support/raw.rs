//! Messages built by hand, so a test does not depend on the encoder.

pub const TILE: u8 = 1;
pub const PATH: u8 = 2;
pub const DROP: u8 = 3;
pub const FRAME: u8 = 4;
pub const NOTES: u8 = 5;
pub const CONTROL: u8 = 16;
pub const ACK: u8 = 17;
pub const RESYNC: u8 = 18;

#[derive(Clone, Default)]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    pub fn u8(self, value: u8) -> Self {
        self.put(&[value])
    }
    pub fn u16(self, value: u16) -> Self {
        self.put(&value.to_le_bytes())
    }
    pub fn i16(self, value: i16) -> Self {
        self.put(&value.to_le_bytes())
    }
    pub fn u32(self, value: u32) -> Self {
        self.put(&value.to_le_bytes())
    }
    pub fn i32(self, value: i32) -> Self {
        self.put(&value.to_le_bytes())
    }
    pub fn f32(self, value: f32) -> Self {
        self.put(&value.to_le_bytes())
    }
    pub fn put(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }
    pub fn times(self, count: usize, add: impl Fn(Self, usize) -> Self) -> Self {
        (0..count).fold(self, add)
    }
    pub fn area(self, [x, y, w, h]: [u16; 4]) -> Self {
        self.u16(x).u16(y).u16(w).u16(h)
    }
}

pub fn bytes() -> Bytes {
    Bytes::default()
}

/// One message of epoch 1, not deflated.
pub fn message(kind: u8, body: Bytes) -> Vec<u8> {
    envelope(1, kind, 0, 1, &body.0)
}

pub fn envelope(version: u8, kind: u8, flags: u16, epoch: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(8 + body.len()).unwrap_or(u32::MAX);
    bytes()
        .u32(length)
        .u8(version)
        .u8(kind)
        .u16(flags)
        .u32(epoch)
        .put(body)
        .0
}

/// `TILE` with one tile of zeros.
pub fn tile(id: u32, format: u8, width: u16, height: u16) -> Vec<u8> {
    let pixels = usize::from(width) * usize::from(height) * if format == 0 { 1 } else { 4 };
    let head = bytes().u32(id).u8(format).u16(width).u16(height);
    message(TILE, head.put(&vec![0; pixels]))
}

/// A path entry with one contour of `segments` lines.
pub fn path(id: u32, segments: u16) -> Bytes {
    path_head(id)
        .u16(1)
        .f32(0.0)
        .f32(0.0)
        .u16(segments)
        .times(segments.into(), |body, _| body.u8(0).f32(1.0).f32(2.0))
}

/// Id, fill rule and bounds.
pub fn path_head(id: u32) -> Bytes {
    bytes().u32(id).u8(0).f32(0.0).f32(0.0).f32(9.0).f32(9.0)
}

/// A frame head for window 1 of 100 by 80 at scale 2.
pub fn head(frame: u32, base: u32) -> Bytes {
    head_of(1, frame, base, 100, 80, 2.0)
}

pub fn head_of(win: u32, frame: u32, base: u32, width: u16, height: u16, scale: f32) -> Bytes {
    let ids = bytes().u32(win).u32(frame).u32(base);
    ids.u16(width).u16(height).f32(scale)
}

/// A table with one mask that covers the 100 by 80 window.
pub fn one_mask(body: Bytes) -> Bytes {
    body.u16(1).u16(1).u16(0).u16(1).area([0, 0, 100, 80])
}

/// A keyframe with one mask and one literal of the given operations.
pub fn keyframe(frame: u32, count: u32, ops: Bytes) -> Vec<u8> {
    let body = one_mask(head(frame, 0)).u16(1).u8(1).u32(count);
    message(FRAME, body.put(&ops.0))
}

/// `FILL`, 24 bytes with a wide rectangle or 16 without.
pub fn fill() -> Bytes {
    op(1, 0).i16(1).i16(2).u16(3).u16(4).u32(0xff00_00ff)
}

/// Kind, flags, mask 0.
pub fn op(kind: u8, flags: u8) -> Bytes {
    bytes().u8(kind).u8(flags).u16(0)
}
