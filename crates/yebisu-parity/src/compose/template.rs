//! The one paste of a message: its text, then the paths of its photos.
use super::{MAX_ATTACHMENTS, MAX_TEXT_BYTES, clean, trim_end_newlines};
use crate::{Error, Result};

/// The longest path a host can answer, in bytes.
const MAX_PATH_BYTES: usize = 4096;

/// A message that waits for the host's paths of its photos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    text: String,
    images: usize,
}

impl Template {
    /// Cleans `text`; refuses an empty message and one over the limits.
    pub fn new(text: &str, images: usize) -> Result<Self> {
        if images > MAX_ATTACHMENTS {
            return Err(Error::TooLarge {
                what: "the photo list",
                limit: MAX_ATTACHMENTS,
            });
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge {
                what: "the text",
                limit: MAX_TEXT_BYTES,
            });
        }
        let cleaned = clean(text);
        let text = trim_end_newlines(&cleaned);
        if images == 0 && text.trim().is_empty() {
            return Err(Error::Missing("a message"));
        }
        Ok(Self {
            text: text.to_owned(),
            images,
        })
    }

    /// The cleaned text, without the photos.
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// How many host paths `render` needs.
    pub fn images(&self) -> usize {
        self.images
    }

    /// The text of the paste, with one path from the host for each photo.
    pub fn render(&self, host_paths: &[String]) -> Result<String> {
        if host_paths.len() != self.images {
            return Err(Error::Invalid("the number of photos"));
        }
        let mut output = self.text.clone();
        let line_end = if output.contains('\n') { '\n' } else { ' ' };
        for (index, path) in host_paths.iter().enumerate() {
            let path = escape_path(path)?;
            if index > 0 {
                output.push(' ');
            } else if !output.is_empty() && !output.ends_with(char::is_whitespace) {
                output.push(line_end);
            }
            output.push_str(&path);
        }
        Ok(output)
    }
}

/// Checks a path from a host and escapes it for a shell.
///
/// The result is the same as yebisu's image paste gives (`core/paste_path.rs`).
pub fn escape_path(path: &str) -> Result<String> {
    if !path.starts_with('/') || path.len() > MAX_PATH_BYTES || path.chars().any(char::is_control) {
        return Err(Error::Invalid("the path from the host"));
    }
    let mut output = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_ascii() && !c.is_ascii_alphanumeric() && !"/._-+,:@%".contains(c) {
            output.push('\\');
        }
        output.push(c);
    }
    Ok(output)
}
