//! What the screen does not show: strings inside control sequences. They carry
//! titles, links, clipboards and pictures past every rule that reads the grid.
//!
//! The scanner follows the same state machine as the emulator's parser, byte
//! for byte, so both agree where a string begins and ends.

use std::ops::Range;

/// Bytes of a string that is judged as text. A longer one is hidden whole.
const MAX_TEXT: usize = 64 << 10;
/// Printed characters that can be a value, where the screen shows others.
const MIN_RUN: usize = 8;
/// Bytes of a colour sequence; longer ones change nothing that matters here.
const MAX_COLOUR: usize = 128;
/// Changes of brightness remembered, for QR codes drawn with colours.
const MAX_SHADES: usize = 1 << 16;

/// Changes between dark and bright paper from which on output can have drawn a
/// QR code with coloured blanks; the smallest one has twice as many.
pub(super) const COLOURFUL: u64 = 80;

const ESC: u8 = 0x1b;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    /// Inside a string: OSC, DCS, APC, PM or SOS.
    Osc,
    Dcs,
    Other,
}

impl State {
    /// `vte` 0.15, as in `yebisu_recall::tap`.
    fn next(self, byte: u8) -> Self {
        use State::*;
        match (self, byte) {
            (_, ESC) => Escape,
            (Ground, _) | (_, 0x18 | 0x1a) => Ground,
            (Escape, 0x20..=0x2f) => EscapeIntermediate,
            (Escape, b'P') => DcsEntry,
            (Escape, b'X' | b'^' | b'_') => Other,
            (Escape, b'[') => CsiEntry,
            (Escape, b']') => Osc,
            (Escape | EscapeIntermediate, 0x30..=0x7e) => Ground,
            (CsiEntry | CsiParam | CsiIntermediate | CsiIgnore, 0x40..=0x7e) => Ground,
            (CsiEntry | CsiParam | CsiIntermediate, 0x20..=0x2f) => CsiIntermediate,
            (CsiEntry, 0x30..=0x3f) | (CsiParam, 0x30..=0x3b) => CsiParam,
            (CsiParam, 0x3c..=0x3f) | (CsiIntermediate, 0x30..=0x3f) => CsiIgnore,
            (Osc, 0x07) => Ground,
            (DcsEntry | DcsParam | DcsIntermediate, 0x40..=0x7e) => Dcs,
            (DcsEntry | DcsParam | DcsIntermediate, 0x20..=0x2f) => DcsIntermediate,
            (DcsEntry, 0x30..=0x3f) | (DcsParam, 0x30..=0x3b) => DcsParam,
            (DcsParam, 0x3c..=0x3f) | (DcsIntermediate, 0x30..=0x3f) => Other,
            (Dcs, 0x9c) => Ground,
            (state, _) => state,
        }
    }

    fn is_string(self) -> bool {
        matches!(self, Self::Osc | Self::Dcs | Self::Other)
    }
}

/// Whether the ink and the paper of text are bright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shade {
    pub ink: bool,
    pub paper: bool,
}

/// What is told about the strings of a stream.
pub(super) trait Strings {
    /// A finished string that is text, and where it lies.
    fn text(&mut self, text: &[u8], at: u64);
    /// Bytes that must not be kept, and what to write in their place.
    fn hide(&mut self, range: Range<u64>, with: u8, kind: &'static str);
}

enum Payload {
    /// Too short to tell; all bytes so far.
    Text(Vec<u8>),
    Hidden {
        with: u8,
        kind: &'static str,
    },
}

#[derive(Default)]
pub(super) struct Scanner {
    state: State,
    /// What began the string: `]`, `P` with its final byte, `_`, `^` or `X`.
    opener: u8,
    /// The string's first byte, and its content.
    string: Option<(u64, Payload)>,
    /// Parameters of the sequence being read.
    sequence: Vec<u8>,
    colours: Colours,
    shades: Vec<Change>,
    /// Changes of the paper so far.
    papers: u64,
    signs: Signs,
}

/// The line-drawing characters: a program, or a binary file somebody printed,
/// can make the screen show `┌` for every `l`. The bytes stay what they are.
#[derive(Default)]
struct Signs {
    /// Whether the first and the second set are line-drawing characters.
    drawing: [bool; 2],
    /// Which of the two is used.
    second: bool,
    /// Printed characters whose signs the screen does not show, and where they
    /// begin.
    run: Vec<u8>,
    start: u64,
}

impl Signs {
    /// Takes a byte that belongs to no sequence.
    fn print(&mut self, byte: u8, here: u64, out: &mut impl Strings) {
        if byte.is_ascii_graphic() && self.drawing[usize::from(self.second)] {
            if self.run.is_empty() {
                self.start = here;
            }
            self.run.push(byte);
            if self.run.len() < MAX_TEXT {
                return;
            }
        }
        self.end(out);
        match byte {
            0x0e => self.second = true,
            0x0f => self.second = false,
            _ => {}
        }
    }

    fn end(&mut self, out: &mut impl Strings) {
        if self.run.len() >= MIN_RUN {
            out.text(&self.run, self.start);
        }
        self.run.clear();
    }

    /// `ESC ( 0` and its relatives.
    fn choose(&mut self, set: &[u8], byte: u8) {
        match set {
            b"(" => self.drawing[0] = byte == b'0',
            b")" => self.drawing[1] = byte == b'0',
            _ => {}
        }
    }
}

/// From `at` on, characters have this brightness.
#[derive(Debug, Clone, Copy)]
struct Change {
    at: u64,
    shade: Shade,
    /// How often the paper had changed by then.
    papers: u64,
}

/// Dropped with their whole content: clipboards, files and pictures sent
/// through the terminal.
fn hidden_command(text: &[u8]) -> Option<&'static str> {
    const COMMANDS: &[(u32, &[u8], &str)] = &[
        (52, b"", "clipboard"),
        (5522, b"", "clipboard"),
        (5113, b"", "file"),
        (1337, b"Copy", "clipboard"),
        (1337, b"File=", "picture"),
        (1337, b"MultipartFile=", "picture"),
        (1337, b"FilePart=", "picture"),
        (1337, b"SetUserVar=", "variable"),
    ];
    let end = text.iter().position(|byte| *byte == b';')?;
    // Terminals read a number: `052` is 52.
    let number: u32 = std::str::from_utf8(&text[..end])
        .ok()?
        .trim()
        .parse()
        .ok()?;
    COMMANDS
        .iter()
        .find(|(known, start, _)| *known == number && text[end + 1..] == **start)
        .map(|(_, _, kind)| *kind)
}

impl Scanner {
    /// Reads `bytes`, the first of which is byte `at` of the recording.
    pub fn feed(&mut self, bytes: &[u8], at: u64, out: &mut impl Strings) {
        let mut index = 0;
        while index < bytes.len() {
            let drawing = self.signs.drawing.contains(&true);
            if self.state == State::Ground && drawing {
                let here = at + index as u64;
                if bytes[index] == ESC {
                    self.signs.end(out);
                } else {
                    self.signs.print(bytes[index], here, out);
                    index += 1;
                    continue;
                }
            } else if self.state == State::Ground {
                match bytes[index..].iter().position(|byte| *byte == ESC) {
                    Some(found) => index += found,
                    None => return,
                }
            }
            let byte = bytes[index];
            let was = self.state;
            self.state = was.next(byte);
            let here = at + index as u64;
            if was.is_string() {
                if self.state == was {
                    self.payload(byte, here, out);
                } else {
                    self.close(out);
                }
            }
            match self.state {
                State::Escape => {
                    self.sequence.clear();
                }
                State::Osc | State::Dcs | State::Other if !was.is_string() => {
                    self.opener = if self.state == State::Osc { b']' } else { byte };
                    self.open(here + 1);
                }
                State::CsiParam
                | State::CsiIntermediate
                | State::DcsIntermediate
                | State::EscapeIntermediate => {
                    if self.sequence.len() < MAX_COLOUR && (0x20..0x7f).contains(&byte) {
                        self.sequence.push(byte);
                    }
                }
                State::Ground
                    if byte == b'm' && matches!(was, State::CsiEntry | State::CsiParam) =>
                {
                    self.colour(here + 1);
                }
                State::Ground if was == State::EscapeIntermediate => {
                    self.signs.choose(&self.sequence, byte);
                }
                State::Ground if was == State::Escape && byte == b'c' => {
                    self.signs = Signs::default();
                }
                _ => {}
            }
            index += 1;
        }
    }

    /// Whether the next byte is text or begins a sequence.
    pub fn is_ground(&self) -> bool {
        self.state == State::Ground
    }

    fn open(&mut self, at: u64) {
        // Sixel and ReGIS pictures: nothing can tell what they show, and the
        // run lengths alone would draw a QR code again.
        let picture = self.state == State::Dcs
            && self.sequence.is_empty()
            && matches!(self.opener, b'q' | b'p');
        let payload = if picture {
            Payload::Hidden {
                with: b'?',
                kind: "picture",
            }
        } else {
            Payload::Text(Vec::new())
        };
        self.string = Some((at, payload));
    }

    fn payload(&mut self, byte: u8, here: u64, out: &mut impl Strings) {
        let Some((start, payload)) = &mut self.string else {
            return;
        };
        match payload {
            Payload::Hidden { with, kind } => out.hide(here..here + 1, *with, kind),
            Payload::Text(text) => {
                text.push(byte);
                let osc = self.opener == b']' && matches!(byte, b';' | b'=' | b'y');
                if let Some(kind) = osc.then(|| hidden_command(text)).flatten() {
                    *payload = Payload::Hidden { with: b'*', kind };
                } else if self.opener == b'_' && byte == b';' && text.first() == Some(&b'G') {
                    // Kitty's pictures: the keys stay, the pixels turn blank.
                    *payload = Payload::Hidden {
                        with: b'A',
                        kind: "picture",
                    };
                } else if text.len() > MAX_TEXT {
                    out.hide(*start..here + 1, b'*', "oversize");
                    *payload = Payload::Hidden {
                        with: b'*',
                        kind: "oversize",
                    };
                }
            }
        }
    }

    fn close(&mut self, out: &mut impl Strings) {
        if let Some((start, Payload::Text(text))) = self.string.take()
            && !text.is_empty()
        {
            out.text(&text, start);
        }
    }

    /// The first byte of a string whose end has not come yet, or of a word that
    /// the screen shows as lines.
    pub fn unfinished(&self) -> Option<u64> {
        match &self.string {
            Some((start, Payload::Text(_))) => Some(*start),
            _ => (self.signs.run.len() >= MIN_RUN).then_some(self.signs.start),
        }
    }

    /// Hides what has come of an unfinished string, and all that will.
    pub fn give_up(&mut self, out: &mut impl Strings) {
        self.signs.end(out);
        if let Some((start, payload)) = &mut self.string
            && let Payload::Text(text) = payload
        {
            out.hide(*start..*start + text.len() as u64, b'*', "unfinished");
            *payload = Payload::Hidden {
                with: b'*',
                kind: "unfinished",
            };
        }
    }

    fn colour(&mut self, from: u64) {
        let was = self.colours.shade();
        self.colours.apply(&self.sequence);
        let shade = self.colours.shade();
        if shade != was {
            if self.shades.len() >= MAX_SHADES {
                self.shades.drain(..MAX_SHADES / 2);
            }
            self.papers += u64::from(shade.paper != was.paper);
            self.shades.push(Change {
                at: from,
                shade,
                papers: self.papers,
            });
        }
    }

    /// The last change before byte `at`.
    fn change_before(&self, at: u64) -> Option<&Change> {
        let next = self.shades.partition_point(|change| change.at <= at);
        next.checked_sub(1).and_then(|index| self.shades.get(index))
    }

    /// The brightness of what byte `at` drew.
    pub fn shade_at(&self, at: u64) -> Shade {
        self.change_before(at).map_or(PLAIN, |change| change.shade)
    }

    /// How often the paper changed between two bytes.
    pub fn paper_changes(&self, between: Range<u64>) -> u64 {
        let papers = |at| self.change_before(at).map_or(0, |change| change.papers);
        papers(between.end).saturating_sub(papers(between.start))
    }

    /// Forgets the brightness of what was drawn before `at`.
    pub fn forget(&mut self, at: u64) {
        let old = self.shades.partition_point(|change| change.at <= at);
        if old > 1024 {
            self.shades.drain(..old - 1);
        }
    }

    /// The emulator starts anew; colours do too.
    pub fn restart(&mut self, at: u64, out: &mut impl Strings) {
        self.close(out);
        self.signs.end(out);
        let shades = std::mem::take(&mut self.shades);
        *self = Self {
            shades,
            papers: self.papers,
            ..Self::default()
        };
        self.shades.push(Change {
            at,
            shade: PLAIN,
            papers: self.papers,
        });
    }
}

/// Bright text on a dark ground.
const PLAIN: Shade = Shade {
    ink: true,
    paper: false,
};

#[derive(Debug, Clone, Copy)]
struct Colours {
    ink: bool,
    paper: bool,
    inverse: bool,
}

impl Default for Colours {
    fn default() -> Self {
        Self {
            ink: PLAIN.ink,
            paper: PLAIN.paper,
            inverse: false,
        }
    }
}

impl Colours {
    fn shade(self) -> Shade {
        if self.inverse {
            Shade {
                ink: self.paper,
                paper: self.ink,
            }
        } else {
            Shade {
                ink: self.ink,
                paper: self.paper,
            }
        }
    }

    fn apply(&mut self, sequence: &[u8]) {
        if sequence.first().is_some_and(|byte| *byte >= b'<') {
            return; // CSI > m and CSI ? m are not colours
        }
        let number = |text: &[u8]| {
            text.iter()
                .filter(|byte| byte.is_ascii_digit())
                .fold(0_u32, |number, byte| {
                    number
                        .saturating_mul(10)
                        .saturating_add(u32::from(byte - b'0'))
                })
        };
        // `4:0` is one parameter with a detail; only colours have details here.
        let mut numbers = sequence.split(|byte| *byte == b';').flat_map(|parameter| {
            let mut parts = parameter.split(|byte| *byte == b':').map(number);
            let first = parts.next().unwrap_or_default();
            let details: Vec<u32> = if matches!(first, 38 | 48) {
                parts.collect()
            } else {
                Vec::new()
            };
            // `38:2::r:g:b` names a colour space first.
            let named = details.len() == 5;
            std::iter::once(first).chain(
                details
                    .into_iter()
                    .enumerate()
                    .filter(move |(at, _)| !(named && *at == 1))
                    .map(|(_, detail)| detail),
            )
        });
        while let Some(number) = numbers.next() {
            match number {
                0 => *self = Self::default(),
                7 => self.inverse = true,
                27 => self.inverse = false,
                30 => self.ink = false,
                31..=37 | 90..=97 => self.ink = true,
                39 => self.ink = PLAIN.ink,
                40 => self.paper = false,
                41..=47 | 100..=107 => self.paper = number != 100,
                49 => self.paper = PLAIN.paper,
                38 | 48 => {
                    let bright = match numbers.next() {
                        Some(5) => numbers.next().is_some_and(is_bright_index),
                        Some(2) => {
                            let [red, green, blue] =
                                [(); 3].map(|()| numbers.next().unwrap_or_default());
                            red * 2 + green * 5 + blue > 4 * 255
                        }
                        _ => continue,
                    };
                    if number == 38 {
                        self.ink = bright;
                    } else {
                        self.paper = bright;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether a colour of the 256 is nearer to white than to black.
fn is_bright_index(index: u32) -> bool {
    match index {
        0 | 8 => false,
        1..=15 => true,
        16..=231 => {
            let cube = index - 16;
            (cube / 36) * 2 + (cube / 6 % 6) * 5 + cube % 6 > 20
        }
        _ => index >= 244,
    }
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
