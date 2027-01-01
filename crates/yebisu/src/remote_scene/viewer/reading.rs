//! A file of the host on its way, and what it is. It comes in parts, one question
//! at a time. Everything about it is untrusted: what it is, is told from its first
//! bytes and never from its name, and no more is kept than is allowed.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use yebisu_scene_wire::ClientControl;

/// What is read of a text to show it.
pub(super) const MAX_TEXT: u64 = 1 << 20;
/// A picture is unpacked only from a file this small.
pub(super) const MAX_PICTURE: u64 = 12 << 20;
/// What is read of any file, to hand it on.
pub(in crate::remote_scene) const MAX_FILE: u64 = 32 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Picture,
    Pdf,
    /// Nothing here shows it.
    Other,
}

impl Kind {
    fn of(start: &[u8]) -> Self {
        const PICTURES: [&[u8]; 4] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a"];
        let is_webp = start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP");
        if is_webp || PICTURES.iter().any(|begins| start.starts_with(begins)) {
            Self::Picture
        } else if start.starts_with(b"%PDF-") {
            Self::Pdf
        } else if is_text(start) {
            Self::Text
        } else {
            Self::Other
        }
    }
}

/// Whether this is the beginning of a text. Its last letter may be cut.
fn is_text(start: &[u8]) -> bool {
    let whole = match std::str::from_utf8(start) {
        Ok(_) => start.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(_) => return false,
    };
    let odd = |byte: &&u8| {
        byte.is_ascii_control() && !matches!(byte, b'\n' | b'\r' | b'\t' | 0x0c | 0x1b)
    };
    (whole > 0 || start.is_empty()) && !start.iter().any(|byte| odd(&byte))
}

/// A part as the host sent it.
#[derive(Debug)]
pub(in crate::remote_scene) struct Part<'a> {
    pub(in crate::remote_scene) offset: u64,
    pub(in crate::remote_scene) total: u64,
    pub(in crate::remote_scene) data: &'a str,
    pub(in crate::remote_scene) error: &'a str,
}

/// Why there is nothing, or no more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::remote_scene) enum Trouble {
    /// In the host's words.
    Host(String),
    /// It has so many bytes.
    TooLarge(u64),
    /// Its parts do not belong together.
    Changed,
}

#[derive(Debug)]
pub(in crate::remote_scene) struct Reading {
    path: String,
    bytes: Vec<u8>,
    /// Of the whole file; known with the first part.
    total: Option<u64>,
    kind: Option<Kind>,
    asked: Option<u32>,
    /// All of it is wanted, to hand it on.
    wants_all: bool,
    trouble: Option<Trouble>,
}

impl Reading {
    pub(in crate::remote_scene) fn new(path: String) -> Self {
        Self {
            path,
            bytes: Vec::new(),
            total: None,
            kind: None,
            asked: None,
            wants_all: false,
            trouble: None,
        }
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) const fn kind(&self) -> Option<Kind> {
        self.kind
    }

    pub(in crate::remote_scene) const fn total(&self) -> Option<u64> {
        self.total
    }

    pub(in crate::remote_scene) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(in crate::remote_scene) const fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    /// How much of it is read before it can be shown, or handed on.
    fn wanted(&self) -> u64 {
        let Some(total) = self.total else {
            return 1;
        };
        let most = match self.kind {
            _ if self.wants_all => MAX_FILE,
            Some(Kind::Text) => return total.min(MAX_TEXT),
            Some(Kind::Picture) => MAX_PICTURE,
            // Nothing of it is shown.
            Some(Kind::Pdf | Kind::Other) | None => 0,
        };
        if total <= most { total } else { 0 }
    }

    /// Whether everything that was wanted is here.
    pub(in crate::remote_scene) fn is_done(&self) -> bool {
        self.total.is_some() && self.bytes.len() as u64 >= self.wanted()
    }

    pub(in crate::remote_scene) fn is_whole(&self) -> bool {
        self.total == Some(self.bytes.len() as u64)
    }

    pub(super) fn can_be_whole(&self) -> bool {
        self.trouble.is_none() && self.total.is_some_and(|total| total <= MAX_FILE)
    }

    pub(in crate::remote_scene) fn want_all(&mut self) {
        self.wants_all = true;
        if let Some(total) = self.total.filter(|total| *total > MAX_FILE) {
            self.trouble = Some(Trouble::TooLarge(total));
        }
    }

    /// The next question, if one is to be asked and none is on its way.
    pub(in crate::remote_scene) fn next(&mut self, id: u32) -> Option<ClientControl> {
        if self.asked.is_some() || self.trouble.is_some() || self.is_done() {
            return None;
        }
        self.asked = Some(id);
        Some(ClientControl::Fetch {
            id,
            path: self.path.clone(),
            offset: self.bytes.len() as u64,
        })
    }

    pub(in crate::remote_scene) fn is_asked(&self, id: u32) -> bool {
        self.asked == Some(id)
    }

    /// The connection is another one; what is here still counts.
    pub(in crate::remote_scene) fn ask_again(&mut self) {
        self.asked = None;
    }

    pub(in crate::remote_scene) fn put(&mut self, part: &Part<'_>) {
        self.asked = None;
        if !part.error.is_empty() {
            self.fail(Trouble::Host(part.error.to_owned()));
            return;
        }
        // A log may grow meanwhile. What it was at first is read.
        let total = *self.total.get_or_insert(part.total);
        let here = self.bytes.len() as u64;
        let bytes = STANDARD.decode(part.data).ok().filter(|bytes| {
            part.offset == here && part.total >= total && (!bytes.is_empty() || total == 0)
        });
        let Some(bytes) = bytes else {
            self.fail(Trouble::Changed);
            return;
        };
        let room = usize::try_from(total.min(MAX_FILE) - here.min(MAX_FILE)).unwrap_or(0);
        self.bytes.extend(bytes.into_iter().take(room));
        if self.kind.is_none() {
            self.kind = Some(Kind::of(&self.bytes));
        }
        if self.wants_all {
            self.want_all();
        }
    }

    #[cfg(test)]
    pub(in crate::remote_scene) const fn asked(&self) -> Option<u32> {
        self.asked
    }

    fn fail(&mut self, trouble: Trouble) {
        self.trouble = Some(trouble);
        self.bytes = Vec::new();
    }
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
