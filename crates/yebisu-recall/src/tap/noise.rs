//! Pseudo-random terminal output for tests: what programs send, what they
//! should not send, and plain bytes, from a seed that repeats it.

use std::{io::Write, ops::Range};

/// `count` seeds from 0, or those of `YEBISU_SEEDS=from+count` for a long run.
pub(crate) fn seeds(count: u64) -> Range<u64> {
    let range = std::env::var("YEBISU_SEEDS").unwrap_or_default();
    match range.split_once('+') {
        Some((from, count)) => {
            let number = |text: &str| text.parse().unwrap_or(0);
            number(from)..number(from) + number(count)
        }
        None => 0..count,
    }
}

/// SplitMix64.
pub(crate) struct Noise(pub u64);

const WORDS: [&str; 36] = [
    "the ",
    "error: ",
    "Compiling ",
    "src/main.rs:42 ",
    "ok",
    " ",
    "    ",
    "日本語",
    "エージェント",
    "記録",
    "が",
    "ｶﾀｶﾅ",
    "は\u{3099}",
    "é",
    "👨‍👩‍👧",
    "👍🏽",
    "⚠\u{fe0f}",
    "─",
    "│",
    "●",
    "…",
    "①",
    "한글",
    "e\u{301}",
    "\u{200d}",
    "x",
    "0123456789",
    "🇯🇵",
    "、",
    "Ａ",
    "각",
    "\u{ad}",
    "\u{200b}",
    "\u{1160}",
    "\u{85}",
    "\u{9b}7m",
];
const SGR: [u16; 23] = [
    0, 1, 2, 3, 4, 7, 8, 9, 21, 22, 23, 24, 27, 28, 29, 31, 39, 42, 49, 59, 93, 104, 5,
];
const MODES: [u16; 21] = [
    1, 6, 7, 12, 25, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1042, 1049, 1049, 1049, 2004, 3, 47,
    9001, 2026,
];
const CONTROLS: [&str; 9] = [
    "\r\n", "\n", "\r", "\x08", "\t", "\r\n\r\n", "\x0b", "\x07", "\t\t",
];
const ESCAPES: [&str; 32] = [
    "\x1b7",
    "\x1b8",
    "\x1b[s",
    "\x1b[u",
    "\x1bM",
    "\x1bD",
    "\x1bE",
    "\x1bH",
    "\x1b[g",
    "\x1b[3g",
    "\x1b(0",
    "\x1b(B",
    "\x1b)0",
    "\x1b)B",
    "\x0e",
    "\x0f",
    "lqqqk",
    "\x1b*0",
    "\x1b[4h",
    "\x1b[4l",
    "\x1b[20h",
    "\x1b[20l",
    "\x1b=",
    "\x1b>",
    "\x1b[>1u",
    "\x1b[<u",
    "\x1b[22t",
    "\x1b[23t",
    "\x1b[!p",
    "\x1b[22J",
    "\x1b[3g\x1b[9Z",
    "\x1b[?5W",
];
const STRINGS: [&str; 9] = [
    "\x1b]2;題名 a;b\x07",
    "\x1b]0;title\x1b\\",
    "\x1b]4;5;#a1b2c3\x07",
    "\x1b]104\x07",
    "\x1b]11;#102030\x07",
    "\x1b]8;;http://a/b;c\x07",
    "\x1b]8;id=k7;https://ex.jp/日\x1b\\",
    "\x1b]8;;\x07",
    "\x1bPq#0;2;0;0;0\x1b\\",
];

impl Noise {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a [u8] {
        from[self.below(from.len())].as_bytes()
    }

    /// Mostly a position on the screen, sometimes far outside.
    fn position(&mut self, side: usize) -> usize {
        if self.chance(5) {
            self.below(70_000)
        } else {
            self.below(side + 2)
        }
    }

    /// One token of output for a screen of this size.
    pub fn token(&mut self, cols: usize, rows: usize, out: &mut Vec<u8>) {
        let written = match self.below(100) {
            0..=39 => {
                for _ in 0..=self.below(4) {
                    out.extend(self.pick(&WORDS));
                }
                Ok(())
            }
            40..=47 => {
                out.extend(self.pick(&CONTROLS));
                Ok(())
            }
            48..=56 => {
                let (row, col) = (self.position(rows), self.position(cols));
                write!(out, "\x1b[{row};{col}H")
            }
            57..=67 => self.attributes(out),
            68..=81 => {
                let finals = b"ABCDEFGIJKLMPSTXZ@bbd`ae";
                let last = char::from(finals[self.below(finals.len())]);
                let side = match last {
                    'J' | 'K' => 3,
                    'C' | 'D' | 'G' | '@' | 'P' | 'X' | 'b' => cols,
                    _ => rows / 2,
                };
                write!(out, "\x1b[{}{last}", self.position(side))
            }
            82..=84 => {
                let (top, bottom) = (self.position(rows), self.position(rows));
                write!(out, "\x1b[{top};{bottom}r")
            }
            85..=90 => {
                out.extend(self.pick(&ESCAPES));
                Ok(())
            }
            91..=94 => {
                let mode = MODES[self.below(MODES.len())];
                let on = if self.chance(50) { 'h' } else { 'l' };
                write!(out, "\x1b[?{mode}{on}")
            }
            95 => write!(out, "\x1b[{} q", self.below(8)),
            96..=97 => {
                out.extend(self.pick(&STRINGS));
                Ok(())
            }
            98 if self.chance(20) => {
                out.extend(self.pick(&["\x1bc", "\x1b#8"]));
                Ok(())
            }
            98 => self.anything(cols.max(rows), out),
            _ => {
                for _ in 0..self.below(6) {
                    out.push(self.next() as u8);
                }
                Ok(())
            }
        };
        written.unwrap_or_else(|error| panic!("writing to a vector: {error}"));
    }

    /// Any control sequence that the grammar allows.
    fn anything(&mut self, side: usize, out: &mut Vec<u8>) -> std::io::Result<()> {
        out.extend(b"\x1b[");
        if self.chance(25) {
            out.push(b"?>=<"[self.below(4)]);
        }
        for at in 0..self.below(4) {
            if at > 0 {
                out.push(if self.chance(15) { b':' } else { b';' });
            }
            write!(out, "{}", self.position(side))?;
        }
        if self.chance(10) {
            out.push(b" $!\"'\n\x18"[self.below(7)]);
        }
        out.push(0x40 + self.below(63) as u8);
        Ok(())
    }

    fn attributes(&mut self, out: &mut Vec<u8>) -> std::io::Result<()> {
        out.extend(b"\x1b[");
        for at in 0..self.below(4) {
            if at > 0 {
                out.push(b';');
            }
            let (a, b, c) = (self.below(256), self.below(256), self.below(256));
            match self.below(8) {
                0 => write!(out, "38;5;{a}")?,
                1 => write!(out, "48;2;{a};{b};{c}")?,
                2 => write!(out, "4:{}", a % 6)?,
                3 => write!(out, "58:5:{a}")?,
                _ => write!(out, "{}", SGR[a % SGR.len()])?,
            }
        }
        out.push(b'm');
        Ok(())
    }

    pub fn stream(&mut self, cols: usize, rows: usize, tokens: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..tokens {
            self.token(cols, rows, &mut out);
        }
        out
    }

    /// Rows that go on below, and what moves their last cells or erases behind
    /// them.
    pub fn wrapped(&mut self, cols: usize, rows: usize, out: &mut Vec<u8>) {
        let row = 1 + self.below(rows);
        let near = |noise: &mut Self| (cols + 2).saturating_sub(noise.below(5)).max(1);
        let letter = b'a' + self.below(26) as u8;
        let _ = write!(out, "\x1b[{row};1H");
        out.extend(std::iter::repeat_n(letter, cols + self.below(cols)));
        for _ in 0..=self.below(3) {
            let (column, count) = (near(self), 1 + self.below(4));
            let (left, last) = (1 + self.below(cols), b"P@XKKKJ"[self.below(7)]);
            let column = if last == b'P' { left } else { column };
            let count = if last == b'K' || last == b'J' {
                0
            } else {
                count
            };
            let _ = write!(out, "\x1b[{row};{column}H\x1b[{count}{}", char::from(last));
        }
        if self.chance(50) {
            out.extend(self.pick(&WORDS));
        }
    }

    /// Cuts `bytes` into pieces of random sizes, inside sequences too.
    pub fn pieces<'a>(&mut self, bytes: &'a [u8], longest: usize) -> Vec<&'a [u8]> {
        let mut rest = bytes;
        let mut pieces = Vec::new();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(rest.len().min(1 + self.below(longest)));
            pieces.push(piece);
            rest = after;
        }
        pieces
    }
}
