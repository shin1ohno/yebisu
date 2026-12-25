//! One Kitty graphics command: its control keys, read from untrusted bytes,
//! and the answer to it. Unknown keys are ignored, as the protocol says; a
//! value that cannot be read refuses the command.
use std::fmt::Write as _;

/// The longest control data read. The protocol's own keys need far less.
pub(super) const MAX_CONTROL: usize = 1024;

/// Why a command is refused, with the protocol's error name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refusal {
    // keep-sorted start
    #[error("EBADPNG:not a readable PNG image")]
    BadPng,
    #[error("EFBIG:image too large")]
    Big,
    #[error("EINVAL:compressed data not readable")]
    Compression,
    #[error("EINVAL:invalid control data")]
    Control,
    #[error("EINVAL:invalid base64 data")]
    Encoding,
    #[error("EINVAL:unknown image format")]
    Format,
    #[error("ENOSPC:no room for more images")]
    Full,
    #[error("EPERM:only direct transmission is allowed")]
    Medium,
    #[error("ENOENT:no such image")]
    Missing,
    #[error("ENODATA:insufficient image data")]
    Short,
    #[error("EINVAL:image width and height needed")]
    Size,
    #[error("ENOTSUP:not supported")]
    Unsupported,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Action {
    #[default]
    Transmit,
    TransmitAndPlace,
    Query,
    Place,
    Delete,
    /// Animation: frames, control and composition.
    Animate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Format {
    Rgb,
    #[default]
    Rgba,
    Png,
}

/// The keys of one command. Zero is the protocol's "not given".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Command {
    pub(super) action: Action,
    /// Whether `a` was given: a chunk that goes on has none.
    pub(super) named: bool,
    pub(super) quiet: u32,
    pub(super) format: Format,
    pub(super) direct: bool,
    pub(super) zlib: bool,
    pub(super) more: bool,
    pub(super) image_width: u32,
    pub(super) image_height: u32,
    pub(super) id: u32,
    pub(super) number: u32,
    pub(super) placement: u32,
    pub(super) delete: u8,
    /// `x`, `y`, `w`, `h`: the source rectangle, or a delete's cell.
    pub(super) source: [u32; 4],
    /// `X`, `Y`: pixels into the first cell.
    pub(super) offset: [u32; 2],
    pub(super) cols: u32,
    pub(super) rows: u32,
    pub(super) keeps_cursor: bool,
    pub(super) placeholders: bool,
    /// `P`: placed relative to another placement.
    pub(super) relative: bool,
    pub(super) z: i32,
}

impl Command {
    pub(super) fn parse(control: &[u8]) -> Result<Self, (Self, Refusal)> {
        let mut command = Self {
            direct: true,
            delete: b'a',
            ..Self::default()
        };
        let mut refusal = None;
        for pair in control.split(|byte| *byte == b',') {
            if pair.is_empty() {
                continue;
            }
            // The rest is read all the same: an answer needs the ids.
            if let Err(error) = command.key(pair) {
                refusal.get_or_insert(error);
            }
        }
        match refusal {
            Some(refusal) => Err((command, refusal)),
            None => Ok(command),
        }
    }

    fn key(&mut self, pair: &[u8]) -> Result<(), Refusal> {
        let [key, b'=', value @ ..] = pair else {
            return Err(Refusal::Control);
        };
        let number = || {
            std::str::from_utf8(value)
                .ok()
                .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
                .and_then(|text| text.parse::<u32>().ok())
                .ok_or(Refusal::Control)
        };
        let letter = || match value {
            [letter] => Ok(*letter),
            _ => Err(Refusal::Control),
        };
        match key {
            b'a' => {
                self.named = true;
                self.action = match letter()? {
                    b't' => Action::Transmit,
                    b'T' => Action::TransmitAndPlace,
                    b'q' => Action::Query,
                    b'p' => Action::Place,
                    b'd' => Action::Delete,
                    b'f' | b'a' | b'c' => Action::Animate,
                    _ => return Err(Refusal::Control),
                };
            }
            b'q' => self.quiet = number()?,
            b'f' => {
                self.format = match number()? {
                    24 => Format::Rgb,
                    32 => Format::Rgba,
                    100 => Format::Png,
                    _ => return Err(Refusal::Format),
                };
            }
            b't' => self.direct = letter()? == b'd',
            b'o' => {
                if letter()? != b'z' {
                    return Err(Refusal::Compression);
                }
                self.zlib = true;
            }
            b'm' => self.more = number()? == 1,
            b's' => self.image_width = number()?,
            b'v' => self.image_height = number()?,
            b'i' => self.id = number()?,
            b'I' => self.number = number()?,
            b'p' => self.placement = number()?,
            b'd' => self.delete = letter()?,
            b'x' => self.source[0] = number()?,
            b'y' => self.source[1] = number()?,
            b'w' => self.source[2] = number()?,
            b'h' => self.source[3] = number()?,
            b'X' => self.offset[0] = number()?,
            b'Y' => self.offset[1] = number()?,
            // `s` and `v` of an animation, and frame keys, are never used.
            b'c' => self.cols = number()?,
            b'r' => self.rows = number()?,
            b'C' => self.keeps_cursor = number()? == 1,
            b'U' => self.placeholders = number()? == 1,
            b'P' => self.relative = number()? != 0,
            b'z' => {
                self.z = std::str::from_utf8(value)
                    .ok()
                    .and_then(|text| text.parse().ok())
                    .ok_or(Refusal::Control)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether this command only goes on with an upload already begun.
    pub(super) fn goes_on(&self) -> bool {
        !self.named && self.id == 0 && self.number == 0 && self.image_width == 0
    }

    /// Whether this is an answer that came back, as from a program that prints
    /// what it reads: answered again, it would never end.
    pub(super) fn echoes(&self) -> bool {
        !self.named && self.image_width == 0 && self.format == Format::default()
    }

    /// Whether the program names an image in this command and did not ask for
    /// silence: else no answer can come of it.
    pub(super) fn answers(&self) -> bool {
        self.quiet < 2 && (self.id != 0 || self.number != 0)
    }

    /// The answer to this command for image `id`, or `None` when the program
    /// asked for none. Only numbers and fixed text go back.
    pub(super) fn answer(&self, id: u32, outcome: Result<(), Refusal>) -> Option<Vec<u8>> {
        let quiet = match outcome {
            Ok(()) => self.quiet >= 1,
            Err(_) => self.quiet >= 2,
        };
        if quiet || !self.answers() {
            return None;
        }
        let mut text = String::from("\x1b_G");
        let mut comma = "";
        for (key, value) in [("i", id), ("I", self.number), ("p", self.placement)] {
            if value != 0 {
                let _ = write!(text, "{comma}{key}={value}");
                comma = ",";
            }
        }
        let _ = match outcome {
            Ok(()) => write!(text, ";OK\x1b\\"),
            Err(refusal) => write!(text, ";{refusal}\x1b\\"),
        };
        Some(text.into_bytes())
    }
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
