//! Files of every form that the readers take, of any size and without the data of a
//! real picture: what a reader keeps depends on the form and the size alone.

/// Bits with the lowest of a byte first, as in deflate and WebP.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    /// The first letter goes first.
    fn push(&mut self, code: &str) {
        for bit in code.bytes() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let (b'1', Some(last)) = (bit, self.bytes.last_mut()) {
                *last |= 1 << (self.used % 8);
            }
            self.used += 1;
        }
    }

    /// The lowest bit goes first.
    fn number(&mut self, value: u32, bits: u32) {
        for bit in 0..bits {
            self.push(if value >> bit & 1 == 1 { "1" } else { "0" });
        }
    }
}

fn be16(value: u32) -> [u8; 2] {
    (value as u16).to_be_bytes()
}

// PNG.

/// So many zeros or a few more, packed 150 to one.
pub(crate) fn zeros(size: u64) -> Vec<u8> {
    let groups = size.div_ceil(258);
    // The only block, with the fixed codes, and a zero.
    let mut bits = Bits::default();
    bits.push("11000110000");
    for _ in 0..groups {
        // 258 times what was there last.
        bits.push("1100010100000");
    }
    bits.push("0000000");
    let sum = ((groups * 258 + 1) % 65_521) as u32;
    [
        &[0x78, 0x01],
        &bits.bytes[..],
        &(sum << 16 | 1).to_be_bytes(),
    ]
    .concat()
}

/// One part of a PNG.
pub(crate) fn part(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let sum = name.iter().chain(data).fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
        })
    });
    let size = (data.len() as u32).to_be_bytes();
    [&size[..], name, data, &(!sum).to_be_bytes()].concat()
}

/// The numbers of PNG for the colours, the bits of one and the seven passes.
#[derive(Clone, Copy)]
pub(crate) struct Png {
    pub(crate) colours: u8,
    pub(crate) bits: u8,
    pub(crate) passes: bool,
}

impl Png {
    /// With `parts` before the picture.
    pub(crate) fn file(self, (width, height): (u32, u32), parts: &[u8]) -> Vec<u8> {
        let of_one = u64::from(self.bits) * [1, 0, 3, 1, 2, 0, 4][usize::from(self.colours)];
        let row = (u64::from(width) * of_one).div_ceil(8) + 1;
        // Seven passes have at most this many rows more, with a byte for each.
        let size = row * u64::from(height) + 8 * (u64::from(height) + 8);
        let kind = [self.bits, self.colours, 0, 0, u8::from(self.passes)];
        let head = [&width.to_be_bytes()[..], &height.to_be_bytes(), &kind].concat();
        let table = if self.colours == 3 {
            part(b"PLTE", &[1, 2, 3])
        } else {
            Vec::new()
        };
        [
            b"\x89PNG\r\n\x1a\n",
            &part(b"IHDR", &head)[..],
            &table,
            parts,
            &part(b"IDAT", &zeros(size)),
            &part(b"IEND", b""),
        ]
        .concat()
    }
}

// JPEG.

/// A part of a JPEG.
pub(crate) fn segment(name: u8, data: &[u8]) -> Vec<u8> {
    [&[0xff, name][..], &be16(data.len() as u32 + 2), data].concat()
}

/// What the frame of a JPEG says: 0xc0 or 0xc1 for a plain one, 0xc2 for passes; of
/// each colour how many samples lie beside and above each other; and which colours
/// every scan has.
#[derive(Clone, Copy)]
pub(crate) struct Jpeg<'a> {
    pub(crate) frame: u8,
    pub(crate) colours: &'a [(u32, u32)],
    pub(crate) scans: &'a [&'a [usize]],
}

impl Jpeg<'_> {
    /// Everything up to the first scan.
    pub(crate) fn head(self, (width, height): (u32, u32)) -> Vec<u8> {
        let mut frame = vec![8];
        frame.extend(be16(height));
        frame.extend(be16(width));
        frame.push(self.colours.len() as u8);
        for (at, (wide, high)) in self.colours.iter().enumerate() {
            frame.extend([at as u8 + 1, (wide << 4 | high) as u8, 0]);
        }
        // Both tables have one code of one bit: nothing more in this block.
        let mut codes = [0; 18];
        codes[1] = 1;
        let other = [&[0x10][..], &codes[1..]].concat();
        let mut steps = [1; 65];
        steps[0] = 0;
        [
            &[0xff, 0xd8][..],
            &segment(0xdb, &steps),
            &segment(0xc4, &codes),
            &segment(0xc4, &other),
            &segment(self.frame, &frame),
        ]
        .concat()
    }

    pub(crate) fn file(self, size: (u32, u32)) -> Vec<u8> {
        self.behind(self.head(size), size)
    }

    /// The scans behind a head.
    pub(crate) fn behind(self, mut file: Vec<u8>, (width, height): (u32, u32)) -> Vec<u8> {
        let (mut most_wide, mut most_high) = (1, 1);
        for (wide, high) in self.colours {
            (most_wide, most_high) = (most_wide.max(*wide), most_high.max(*high));
        }
        // Passes start with the first number of each block only.
        let (last, bits) = if self.frame == 0xc2 { (0, 1) } else { (63, 2) };
        for scan in self.scans {
            let mut head = vec![scan.len() as u8];
            for at in *scan {
                head.extend([*at as u8 + 1, 0]);
            }
            head.extend([0, last, 0]);
            file.extend(segment(0xda, &head));
            let blocks = if let [only] = scan {
                let (wide, high) = self.colours[*only];
                let one = |side: u32, samples: u32, most: u32| (side * samples).div_ceil(8 * most);
                one(width, wide, most_wide) * one(height, high, most_high)
            } else {
                let of_one: u32 = scan
                    .iter()
                    .map(|at| self.colours[*at].0 * self.colours[*at].1)
                    .sum();
                of_one * width.div_ceil(8 * most_wide) * height.div_ceil(8 * most_high)
            };
            file.resize(file.len() + (blocks * bits).div_ceil(8) as usize, 0);
        }
        file.extend([0xff, 0xd9]);
        file
    }
}

// GIF.

/// A GIF of one frame, which need not be as large as the screen it lies on.
pub(crate) fn gif(screen: (u32, u32), frame: (u32, u32), in_passes: bool) -> Vec<u8> {
    let le = |value: u32| (value as u16).to_le_bytes();
    let mut file = b"GIF89a".to_vec();
    file.extend([le(screen.0), le(screen.1)].concat());
    file.extend([0x80, 0, 0, 1, 2, 3, 4, 5, 6, 0x2c, 0, 0, 0, 0]);
    file.extend([le(frame.0), le(frame.1)].concat());
    file.extend([u8::from(in_passes) << 6, 2]);
    // Every code says one dot more than the last. The table is full after 4,090.
    let mut left = u64::from(frame.0) * u64::from(frame.1);
    let mut bits = Bits::default();
    let mut width = 3;
    while left > 0 {
        bits.number(4, width);
        width = 3;
        bits.number(0, width);
        left = left.saturating_sub(1);
        let mut code = 6;
        while left > 0 && code < 4_095 {
            bits.number(code, width);
            left = left.saturating_sub(u64::from(code) - 4);
            code += 1;
            if code == 1 << width {
                width += 1;
            }
        }
    }
    bits.number(5, width);
    for block in bits.bytes.chunks(255) {
        file.push(block.len() as u8);
        file.extend(block);
    }
    file.extend([0, 0x3b]);
    file
}

// WebP.

/// A picture that is packed without loss and is one dot for all.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lossless {
    /// Change the picture in the two ways that keep a small one of their own.
    pub(crate) changes: bool,
    /// So many sets of tables, each as large as it can be.
    pub(crate) tables: u32,
}

/// One dot for all, five times: two numbers that matter and three that do not.
fn one_dot(bits: &mut Bits, high: u32, low: u32) {
    for value in [low, high, 0, 0, 0] {
        bits.push("101");
        bits.number(value, 8);
    }
}

impl Lossless {
    fn stream(self, mut bits: Bits) -> Vec<u8> {
        if self.changes {
            for change in ["100000", "110000"] {
                bits.push(change);
                bits.push("0");
                one_dot(&mut bits, 0, 0);
            }
        }
        bits.push("0");
        if self.tables == 0 {
            bits.push("01000");
            bits.push("0");
            one_dot(&mut bits, 0, 0);
            one_dot(&mut bits, 0, 0);
            return bits.bytes;
        }
        // With 2,048 colours kept at hand the first table is the largest.
        bits.push("11101");
        bits.push("1111");
        bits.push("0");
        let last = self.tables - 1;
        one_dot(&mut bits, last >> 8, last & 255);
        for _ in 0..self.tables {
            full_table(&mut bits);
            for _ in 1..5 {
                bits.push("1000");
            }
        }
        // For a few dots.
        bits.bytes.extend([0; 64]);
        bits.bytes
    }

    pub(crate) fn picture(self, (width, height): (u32, u32)) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.number(0x2f, 8);
        bits.number(width - 1, 14);
        bits.number(height - 1, 14);
        bits.push("0000");
        self.stream(bits)
    }

    /// As what can be seen through, beside a picture with loss.
    pub(crate) fn alpha(self) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.number(1, 8);
        self.stream(bits)
    }
}

/// 1,768 codes of eleven bits and 560 of twelve, in the fewest bits that say so.
fn full_table(bits: &mut Bits) {
    bits.push("0");
    // Lengths of the codes for 11, 12 and "as before": two, two and one.
    bits.number(16 - 4, 4);
    for length in [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 2] {
        bits.number(length, 3);
    }
    bits.push("0");
    for (code, count) in [("10", 1_768), ("11", 560)] {
        bits.push(code);
        let mut left = count - 1;
        while left > 0 {
            let more = match left {
                0..=2 => 0,
                // So that no less than three are left.
                7 | 8 => 3,
                _ => left.min(6),
            };
            if more == 0 {
                bits.push(code);
                left -= 1;
            } else {
                bits.push("0");
                bits.number(more - 3, 2);
                left -= more;
            }
        }
    }
}

/// A picture with loss.
pub(crate) fn lossy((width, height): (u32, u32)) -> Vec<u8> {
    let blocks = width.div_ceil(16) * height.div_ceil(16);
    // More than it reads: a block takes about four bits here and ten behind.
    let first = blocks.min(500_000) + 64;
    let tag = first << 5 | 1 << 4;
    let mut data = tag.to_le_bytes()[..3].to_vec();
    data.extend([0x9d, 0x01, 0x2a]);
    data.extend((width as u16).to_le_bytes());
    data.extend((height as u16).to_le_bytes());
    data.resize(data.len() + (first + blocks * 2 + 64) as usize, 0);
    data
}

fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let even = &[0][..data.len() % 2];
    [name, &(data.len() as u32).to_le_bytes()[..], data, even].concat()
}

/// A file of parts; each has a name of four letters.
pub(crate) fn webp(parts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut all = b"WEBP".to_vec();
    for (name, data) in parts {
        all.extend(chunk(name, data));
    }
    chunk(b"RIFF", &all)
}

fn le24(value: u32) -> [u8; 3] {
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

/// The first part of a file that moves or can be seen through.
pub(crate) fn extended((width, height): (u32, u32), moves: bool, alpha: bool) -> Vec<u8> {
    let flags = u8::from(moves) << 1 | u8::from(alpha) << 4;
    [&[flags, 0, 0, 0][..], &le24(width - 1), &le24(height - 1)].concat()
}

/// A moving picture of one frame.
pub(crate) fn moving(size: (u32, u32), parts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut frame = [&[0; 6][..], &le24(size.0 - 1), &le24(size.1 - 1), &[0; 4]].concat();
    for (name, data) in parts {
        frame.extend(chunk(name, data));
    }
    webp(&[
        (b"VP8X", &extended(size, true, true)),
        (b"ANIM", &[0; 6]),
        (b"ANMF", &frame),
    ])
}
