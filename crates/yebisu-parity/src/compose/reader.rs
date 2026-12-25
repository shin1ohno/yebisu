//! What the program in the pane needs from a message, beside its text.
use super::Template;

/// The program in the pane, as its host reports it when the person sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reader {
    /// A Return just after a paste becomes a part of the paste, so another key
    /// goes between them.
    pub(super) key_first: bool,
    /// The program shows a question and waits for one key.
    pub(super) asks: bool,
}

impl Reader {
    /// `app` is the host's name of the program, for example `codex`. `asks` is
    /// true while the program is blocked on a question or a permission.
    pub fn new(app: Option<&str>, asks: bool) -> Self {
        Self {
            key_first: app.is_some_and(|app| app.eq_ignore_ascii_case("codex")),
            asks,
        }
    }

    /// Whether another key goes between a text and the Return after it.
    pub fn key_first(&self) -> bool {
        self.key_first
    }

    /// The key that answers the program's question, when the whole message is
    /// that key. Longer text goes as a paste: typed into a menu, a digit in
    /// the middle of a sentence would choose an option.
    pub fn answer<'a>(&self, template: &'a Template) -> Option<&'a str> {
        let text = template.text();
        let one_key = matches!(text.as_bytes(), [key] if key.is_ascii_alphanumeric());
        (self.asks && template.images() == 0 && one_key).then_some(text)
    }
}
