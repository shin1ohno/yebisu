//! Puts a command together from its pieces: control data, then base64 that
//! is decoded as it arrives, over as many chunks (`m=1`) as the program
//! sends. What is kept is bounded by the size the command promises; data of
//! a refused command is read and dropped, so it never reaches the screen.
use super::{
    Held, MAX_ENCODED, MAX_PIXELS, MAX_SIDE,
    command::{Action, Command, Format, MAX_CONTROL, Refusal},
};
use base64::{
    Engine as _,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

/// Programs differ in whether they pad each chunk.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);
/// Base64 decoded at a time; a multiple of four.
const STEP: usize = 4096;

/// A whole command with the bytes it sent.
#[derive(Debug, Default)]
pub(super) struct Request {
    pub(super) command: Command,
    pub(super) data: Vec<u8>,
    pub(super) held: Held,
    pub(super) refusal: Option<Refusal>,
}

impl Request {
    /// The most bytes this command's data may have.
    fn limit(&self) -> usize {
        let command = &self.command;
        if command.zlib || command.format == Format::Png {
            return MAX_ENCODED;
        }
        raw_length(command).unwrap_or(0)
    }

    fn refuse(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
        self.data = Vec::new();
        self.held = Held::default();
    }

    fn push(&mut self, bytes: &[u8]) {
        if self.refusal.is_some() {
            return;
        }
        if self.data.len() + bytes.len() > self.limit() {
            return self.refuse(Refusal::Big);
        }
        if !self.held.grow(bytes.len()) {
            return self.refuse(Refusal::Full);
        }
        self.data.extend_from_slice(bytes);
    }

    /// Checks what can be known before the data: a refused command keeps none.
    fn check(&mut self) {
        let command = &self.command;
        let refusal = match command.action {
            Action::Animate => Some(Refusal::Unsupported),
            Action::Place | Action::Delete => None,
            _ if !command.direct => Some(Refusal::Medium),
            _ if command.format == Format::Png => None,
            _ => raw_length(command).err(),
        };
        if let Some(refusal) = refusal {
            self.refuse(refusal);
        }
    }
}

/// The bytes a raw image of the command's size has.
pub(super) fn raw_length(command: &Command) -> Result<usize, Refusal> {
    let (width, height) = (command.image_width, command.image_height);
    check_size(width, height)?;
    let pixel = if command.format == Format::Rgb { 3 } else { 4 };
    Ok(width as usize * height as usize * pixel)
}

pub(super) fn check_size(width: u32, height: u32) -> Result<(), Refusal> {
    if width == 0 || height == 0 {
        return Err(Refusal::Size);
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Refusal::Big);
    }
    Ok(())
}

#[derive(Debug, Default)]
pub(super) struct Upload {
    /// Control data of the command being read, until its `;`.
    control: Vec<u8>,
    long: bool,
    in_data: bool,
    /// Base64 not yet decoded: less than `STEP`.
    text: Vec<u8>,
    /// The image whose chunks arrive.
    open: Option<Request>,
}

impl Upload {
    pub(super) fn begin(&mut self) {
        self.control.clear();
        self.text.clear();
        self.long = false;
        self.in_data = false;
    }

    pub(super) fn body(&mut self, mut bytes: &[u8]) {
        if !self.in_data {
            let end = memchr::memchr(b';', bytes);
            let control = &bytes[..end.unwrap_or(bytes.len())];
            if self.control.len() + control.len() > MAX_CONTROL {
                self.long = true;
            } else {
                self.control.extend_from_slice(control);
            }
            let Some(end) = end else {
                return;
            };
            bytes = &bytes[end + 1..];
            self.start();
        }
        while !bytes.is_empty() {
            let take = (STEP - self.text.len()).min(bytes.len());
            self.text.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.text.len() == STEP {
                self.decode();
            }
        }
    }

    /// Reads the control data: a new request, or more of the open one.
    fn start(&mut self) {
        self.in_data = true;
        let control = if self.long {
            Err((Command::default(), Refusal::Control))
        } else {
            Command::parse(&self.control)
        };
        let (command, refusal) = match control {
            Ok(command) => (command, None),
            Err((command, refusal)) => (command, Some(refusal)),
        };
        if let Some(open) = &mut self.open
            && command.goes_on()
        {
            open.command.more = command.more;
            open.command.quiet = open.command.quiet.max(command.quiet);
            if let Some(refusal) = refusal {
                open.refuse(refusal);
            }
            return;
        }
        // Any other command ends an upload that is not complete.
        let mut request = Request {
            command,
            ..Request::default()
        };
        if let Some(refusal) = refusal {
            request.refuse(refusal);
        }
        request.check();
        self.open = Some(request);
    }

    fn decode(&mut self) {
        let text = std::mem::take(&mut self.text);
        if text.is_empty() {
            return;
        }
        let Some(open) = &mut self.open else {
            return;
        };
        if open.refusal.is_none() {
            match BASE64.decode(&text) {
                Ok(bytes) => open.push(&bytes),
                Err(_) => open.refuse(Refusal::Encoding),
            }
        }
        self.text = text;
        self.text.clear();
    }

    /// The command ended; the request once its last chunk is here.
    pub(super) fn end(&mut self) -> Option<Request> {
        if !self.in_data {
            self.start();
        }
        self.decode();
        self.in_data = false;
        let uploads = |command: &Command| {
            matches!(
                command.action,
                Action::Transmit | Action::TransmitAndPlace | Action::Query | Action::Animate
            )
        };
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.command.more && uploads(&open.command))
        {
            return None;
        }
        self.open.take()
    }

    /// The command was cut off: nothing of it, or of its image, is used.
    pub(super) fn abort(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.control.capacity()
            + self.text.capacity()
            + self.open.as_ref().map_or(0, |open| open.data.capacity())
    }
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
