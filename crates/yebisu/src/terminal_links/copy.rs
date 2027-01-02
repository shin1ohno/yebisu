//! Copy Link and Copy Path on the link card (parity #1362, #1751, #426).
//!
//! What is copied is the whole text the card shows, never the label a link
//! is drawn as, and only once the finger lifted. A link that yebisu does not
//! open, such as `ssh://` or a file path, can still be copied: it goes to the
//! clipboard and to nothing else. An address whose end is not proven, or text
//! with characters nobody can see, is not copied at all.
use super::{
    Refusal, plain,
    touch::{CHANGED, Card, CardContext, Proof},
};
use crate::app::Smoke;
use gpui::{ClipboardItem, Context, Window};

/// The longest path the card copies.
const MAX_PATH_BYTES: usize = 4096;

/// What the card's Copy button writes to the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Copies<'a> {
    Link(&'a str),
    Path(&'a str),
}

impl Copies<'_> {
    fn text(self) -> String {
        match self {
            Self::Link(text) | Self::Path(text) => text.to_owned(),
        }
    }

    fn done(self) -> &'static str {
        match self {
            Self::Link(_) => "Link copied",
            Self::Path(_) => "Path copied",
        }
    }
}

impl Card {
    /// What Copy writes now; `None` disables it.
    pub(crate) fn copies(&self) -> Option<Copies<'_>> {
        if self.held {
            return None;
        }
        match &self.proof {
            Proof::Proven(url) => Some(Copies::Link(url)),
            Proof::Refused(Refusal::Path) => self.path.as_deref().map(Copies::Path),
            Proof::Refused(Refusal::Scheme(_) | Refusal::Credentials) => self
                .destination
                .as_deref()
                .filter(|text| plain::copyable(text))
                .map(Copies::Link),
            Proof::Refused(_) | Proof::Resolving | Proof::Terminal(_) => None,
        }
    }

    /// Whether the card is about a file path, copyable or not.
    pub(crate) fn names_path(&self) -> bool {
        self.proof == Proof::Refused(Refusal::Path)
    }
}

/// The path `text` names, as a terminal on its host would find it: a relative
/// one goes on from `folder`, the folder of the program in the pane. Without
/// a known folder it stays as shown. The `:12:3` a compiler prints after a
/// path is left out, as no tool takes it back.
pub(super) fn path(text: &str, folder: Option<&str>) -> Option<String> {
    let path = match plain::scheme(text) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file") => file_address(text)?,
        _ => position(text).0.to_owned(),
    };
    let path = match folder.filter(|folder| folder.starts_with('/')) {
        Some(folder) if !path.starts_with(['/', '~']) && !plain::windows_path(&path) => {
            let mut relative = path.as_str();
            while let Some(rest) = relative.strip_prefix("./") {
                relative = rest;
            }
            format!("{}/{relative}", folder.trim_end_matches('/'))
        }
        _ => path,
    };
    (!path.is_empty() && path.len() <= MAX_PATH_BYTES && all_shown(&path)).then_some(path)
}

/// The line `text` names after its path: `a.rs:12` and `a.rs:12:3` say 12.
pub(super) fn line(text: &str) -> Option<usize> {
    position(text).1
}

/// The machine a `file:` address names, when it names one: `ls --hyperlink`
/// writes the computer it runs on, which `ssh` in the pane can change.
pub(super) fn machine(text: &str) -> Option<String> {
    let scheme = plain::scheme(text)?;
    let rest = text.get(scheme.len() + 1..)?.strip_prefix("//")?;
    let host = percent_decoded(&rest[..rest.find('/')?])?;
    let named = scheme.eq_ignore_ascii_case("file") && !host.is_empty();
    named.then_some(host)
}

/// `text` without the line after it, and that line: `a.rs:12:3`, `a.rs#L12`,
/// and `#12` after a `file:` address.
fn position(text: &str) -> (&str, Option<usize>) {
    if let Some((path, mark)) = text.rsplit_once('#')
        && !path.is_empty()
    {
        let file = plain::scheme(text).is_some_and(|s| s.eq_ignore_ascii_case("file"));
        // `#L12-L20` and `#L12C3` begin at line 12.
        let from = |mark: &'_ str| mark.find(['-', 'C']).unwrap_or(mark.len());
        let number = mark
            .strip_prefix('L')
            .map(|mark| &mark[..from(mark)])
            .or(file.then_some(mark));
        let number = number.filter(|n| n.bytes().all(|b| b.is_ascii_digit()));
        if let Some(line) = number.and_then(|number| number.parse().ok()) {
            return (path, Some(line));
        }
    }
    let path = without_position(text);
    let line = text
        .strip_prefix(path)
        .and_then(|rest| rest.split(':').nth(1));
    (path, line.and_then(|line| line.parse().ok()))
}

/// Whether every character of `text` shows, blanks included.
pub(crate) fn all_shown(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || plain::unseen(c))
}

/// `text` without the line and column after it: `a.rs:12`, `a.rs:12:3`.
fn without_position(text: &str) -> &str {
    let mut path = text;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((before, number))
                if !before.is_empty()
                    && !number.is_empty()
                    && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                path = before;
            }
            _ => break,
        }
    }
    path
}

/// The path of a `file:` address, its percent escapes read.
fn file_address(text: &str) -> Option<String> {
    let rest = position(text).0.split_once(':')?.1;
    let path = match rest.strip_prefix("//") {
        // The host names the machine the pane is on, or nothing.
        Some(rest) => &rest[rest.find('/')?..],
        None => rest,
    };
    percent_decoded(path).filter(|path| path.starts_with('/'))
}

/// `text` with its percent escapes read; `None` when that is no UTF-8.
pub(crate) fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut left = text.as_bytes();
    while let Some((&byte, rest)) = left.split_first() {
        let escaped = (byte == b'%')
            .then(|| rest.get(..2))
            .flatten()
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match escaped {
            Some(value) => {
                bytes.push(value);
                left = &rest[2..];
            }
            None => {
                bytes.push(byte);
                left = rest;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

impl Smoke {
    /// The folder of the program in the pane `context` was read from, as the
    /// host last said: the foreground program's, not the one the shell
    /// started in. `None` when the host did not say.
    pub(super) fn link_folder(&self, context: &CardContext) -> Option<String> {
        let pane = context.pane.as_ref().map(|(pane, ..)| pane.as_str());
        self.pane_files(pane).ok().flatten()
    }

    /// Copy Link or Copy Path, for the card `token` named when it was drawn:
    /// the clipboard takes the text and the card closes. Nothing opens and
    /// nothing goes to the terminal.
    pub(crate) fn url_card_copy(&mut self, token: u64, window: &Window, cx: &mut Context<Self>) {
        if self.url_card_waits(window) {
            return;
        }
        let actions = &mut self.terminal.url_actions;
        let ready = actions
            .card
            .take_if(|card| card.token == token && card.copies().is_some());
        let Some(card) = ready else {
            actions.stale += 1;
            crate::qa_ax::count("url_card_stale");
            return;
        };
        if !self.url_card_current(&card, Some(window)) {
            self.link_status(CHANGED.into());
            self.url_card_receipt("revoked");
        } else if let Some(copies) = card.copies() {
            cx.write_to_clipboard(ClipboardItem::new_string(copies.text()));
            self.link_status(copies.done().into());
            crate::qa_ax::count("url_card_copy");
            self.url_card_receipt("copied");
        }
        cx.notify();
    }
}
