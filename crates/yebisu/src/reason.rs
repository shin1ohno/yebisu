//! Why the user's last act had no effect, one text for each terminal
//! (docs/terminal.md, "The status line"). It is apart from the live status,
//! which every update of the host replaces.
use crate::{app::Smoke, live::Live, terminal_view::TerminalView};
use sheprd_client::text::unsafe_char;

/// A reason lies over the terminal and can quote a host, which is not trusted
/// to be brief.
const REASON_CHARS: usize = 300;
/// What a tap shows can be a whole web address (`terminal_links/plain.rs`).
pub(crate) const DETAIL_CHARS: usize = 8_400;

pub(crate) struct Reason {
    text: String,
    /// `None` once the text outlives its connection.
    generation: Option<u64>,
    /// Drawn without a tap on the mark. What only adds to an act that worked,
    /// such as the address that was opened, is not.
    by_itself: bool,
}

/// One line of at most `limit` characters of plain text: line breaks and other control characters
/// become spaces, and the characters that reorder a text go.
pub(crate) fn plain(text: &str, limit: usize) -> String {
    let mut whole = text.trim().chars();
    let mut line: String = whole
        .by_ref()
        .take(limit)
        .filter_map(|c| match c {
            '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => Some(' '),
            c => (!unsafe_char(c)).then_some(c),
        })
        .collect();
    if whole.next().is_some() {
        line.push('…');
    }
    line
}

impl TerminalView {
    /// The user's act had no effect, and this is why.
    pub(crate) fn refuse(&mut self, why: impl std::fmt::Display) {
        self.set_reason(plain(&why.to_string(), REASON_CHARS), true);
    }

    /// What an act did, where no row shows it.
    pub(crate) fn note(&mut self, text: &str) {
        self.set_reason(plain(text, DETAIL_CHARS), false);
    }

    fn set_reason(&mut self, text: String, by_itself: bool) {
        self.reason = Some(Reason {
            text,
            generation: Some(self.link.generation),
            by_itself,
        });
    }

    /// The user acts: what was said about the act before has been read.
    pub(crate) fn end_reason(&mut self) {
        self.reason = None;
    }

    /// The app is leaving the front, where the text cannot be read, and may
    /// end the connection meanwhile: the text waits for the return, also on a
    /// connection dialed again. Until one is up, the line says why not.
    pub(crate) fn keep_reason_for_the_return(&mut self) {
        if let Some(reason) = &mut self.reason {
            reason.generation = None;
        }
    }

    pub(crate) fn reason(&self) -> Option<&str> {
        self.current_reason().map(|reason| reason.text.as_str())
    }

    fn current_reason(&self) -> Option<&Reason> {
        self.reason
            .as_ref()
            .filter(|reason| match reason.generation {
                Some(generation) => generation == self.link.generation,
                None => self.live.connected,
            })
    }

    /// The host's newest state. What the host refused comes with it and
    /// outlives it; so does the first word of a version that does not fit.
    pub(crate) fn take_live(&mut self, mut live: Live) {
        let refused = live.refused.take();
        let before = std::mem::replace(&mut self.live, live);
        let stopped = self
            .mismatch()
            .filter(|_| before.status != self.live.status);
        if let Some(why) = stopped.or(refused) {
            self.refuse(why);
        }
    }

    /// Why this host's version does not fit, for as long as that stands.
    pub(crate) fn mismatch(&self) -> Option<String> {
        let refused =
            |core: &crate::core::Session| core.ended() == Some(crate::core_redial::INCOMPATIBLE);
        if let Some(stop) = self.link.stop_reason.get() {
            Some(format!("Version mismatch: {stop:?}"))
        } else {
            let core = self.core.as_ref().is_some_and(refused);
            core.then(|| self.live.status.clone())
        }
    }
}

impl Smoke {
    /// Whether the status line draws its text without a tap. Under a sheet or
    /// a field a reason waits until that is closed.
    pub(crate) fn says_why(&self) -> bool {
        let covered = self.input_modal() || self.native_field_open();
        let reason = self.terminal.current_reason();
        reason.is_some_and(|reason| {
            // Something nearer, such as a move on its way, can take the line.
            reason.by_itself && !covered && self.terminal_status().starts_with(&reason.text)
        })
    }
}

#[cfg(test)]
#[path = "reason_tests.rs"]
pub(crate) mod tests;
