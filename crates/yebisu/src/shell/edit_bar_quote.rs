//! Quote: the selected terminal text goes into the compose draft with `> `
//! before each line (herdr-app #1110, #691). The clipboard and the terminal
//! get nothing.
//!
//! The quote has the rows that Copy writes. Rows that a program filled to the
//! edge are not joined: a frame that an agent draws looks the same as a
//! wrapped line, and would become one long line.
use super::{EditBarItem, edit_bar_items};
use crate::{app::Smoke, host_text::unseen};
use gpui::{Context, Window};
use yebisu_parity::compose::{Msg, clean};

pub(super) const LABEL: &str = "Quote";
const NOTHING: &str = "Nothing to quote";
const TOO_LONG: &str = "The selection is too long to quote";

/// The bar's buttons: Quote follows the two copies, while it is offered.
pub(super) fn items(selecting: bool, quotes: bool) -> Vec<EditBarItem> {
    let mut items = edit_bar_items(selecting);
    if quotes && let Some(paste) = items.iter().position(|item| *item == EditBarItem::Paste) {
        items.insert(paste, EditBarItem::Quote);
    }
    items
}

/// `text` as a quote, `None` when it shows nothing. The blanks that fill a row
/// go, and so do the empty rows around the text; one inside it is a bare `>`.
fn quoted(text: &str) -> Option<String> {
    // First the line ends: each line that `clean` makes gets its own mark.
    let text: String = clean(text)
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !unseen(*c))
        .collect();
    let lines: Vec<&str> = text.split('\n').map(str::trim_end).collect();
    let first = lines.iter().position(|line| !line.is_empty())?;
    let last = lines.iter().rposition(|line| !line.is_empty())?;
    let marked: Vec<String> = lines[first..=last]
        .iter()
        .map(|line| format!("> {line}").trim_end().to_owned())
        .collect();
    Some(marked.join("\n"))
}

/// `quote` with the line ends it needs after `before`. An empty line follows
/// it, because Markdown reads text on the next line as more of the quote; one
/// is before it too, unless the draft starts here.
fn on_lines_of_its_own(before: &str, quote: &str) -> String {
    let ends = before.len() - before.trim_end_matches('\n').len();
    let missing = if before.is_empty() {
        0
    } else {
        2_usize.saturating_sub(ends)
    };
    format!("{}{quote}\n\n", "\n".repeat(missing))
}

impl Smoke {
    /// Whether there is a selection to quote. Whatever keeps Compose from
    /// opening (a sheet, a field, a lost connection) has ended the selection
    /// (`sync_handoff`), so a selection also has a draft it can go to.
    pub(crate) fn offers_quote(&self) -> bool {
        self.copyable_selection().is_some()
    }

    /// Opens the compose sheet and puts the selection at the caret of its
    /// draft. As after Copy the selection stays, and as after every sheet it
    /// comes back as the highlight that does not pause typing.
    pub(crate) fn quote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_handoff();
        cx.notify();
        // Read before the sheet takes the selection away.
        let Some(text) = self
            .copyable_selection()
            .map(|selection| self.selection_text(selection, false))
        else {
            return;
        };
        let quote = match text.as_deref().map(quoted) {
            Some(Some(quote)) => quote,
            refused => {
                let reason = refused.map_or(TOO_LONG, |_| NOTHING);
                self.terminal.live.status = reason.into();
                return;
            }
        };
        self.open_compose(window, cx);
        self.put_quote(quote, window, cx);
    }

    /// Puts `quote` at the caret of the open sheet's draft. Without a sheet,
    /// `open_compose` said why; if that was a question about old drafts, the
    /// quote waits for its answer.
    pub(in crate::shell) fn put_quote(
        &mut self,
        quote: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.compose_field() else {
            self.shell.compose.quote = Some(quote);
            return;
        };
        field.update(cx, |field, cx| {
            let editor = field.composer().editor();
            let caret = editor.selected().end;
            let text = on_lines_of_its_own(editor.text_in(&(0..caret)).1, &quote);
            // Over the limit the draft stays, and the sheet says why.
            field.update(Msg::Paste(text), window, cx);
        });
        // The bar can be where the sheet has its buttons now.
        self.ignore_second_tap(cx);
    }
}

#[cfg(test)]
#[path = "edit_bar_tests/quote_text.rs"]
mod tests;
