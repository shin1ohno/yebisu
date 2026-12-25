//! When the model of an editor may be believed. A terminal inside vim looks
//! much like its text, and a shell's echo like an insertion, so letters are
//! only drawn while the screen speaks for the editor itself.

use super::{
    Editor,
    read::{self, Banner},
    view::{Mode, View},
};
use crate::grid::Grid;
use std::fmt;

/// Whether this engine knows the keys of the program.
pub(crate) fn modelled(name: &str) -> bool {
    matches!(
        name,
        "less"
            | "man"
            | "nano"
            | "nvim"
            | "pico"
            | "rnano"
            | "rvim"
            | "vi"
            | "view"
            | "vim"
            | "vimdiff"
    ) || name.starts_with("vim.")
}

fn named(banner: Banner) -> bool {
    !matches!(banner, Banner::None | Banner::Other)
}

/// Never prints a character.
impl fmt::Debug for Editor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.trace())
    }
}

impl Editor {
    /// Forgets which mode the pending keys were typed in.
    pub(crate) fn blind(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        self.base = Some(View::new(Mode::Unknown, None));
        self.replay();
        self.hide();
        if self.on.is_some_and(super::Kind::vi) {
            self.strange = Some(self.numbered);
        }
    }

    /// What it is about to do, without any text.
    pub(crate) fn trace(&self) -> String {
        let mode = |view: &View| match view.mode {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Replace => "replace",
            Mode::Visual { .. } => "visual",
            Mode::Entry(_) => "entry",
            Mode::Unknown => "unknown",
        };
        let known = |view: &View| if view.clear() { "+" } else { "" };
        let one = |view: &View| format!("{}{}", mode(view), known(view));
        let keys: Vec<String> = self
            .pending
            .iter()
            .map(|sent| {
                let drawn = if sent.drawn { " drawn" } else { "" };
                format!("[{} {}{drawn}]", sent.number, one(&sent.view))
            })
            .collect();
        format!(
            "{:?} {} banner {:?} banners {} quiet {} unsaid {} strange {} stuck {} missed {} {}",
            self.on,
            self.base.as_ref().map_or_else(|| "none".to_owned(), one),
            self.sign_now.map(|sign| sign.banner),
            self.banners,
            self.quiet,
            self.unsaid,
            self.strange.is_some(),
            self.stuck,
            self.missed.is_some(),
            keys.join(" "),
        )
    }

    /// Nothing is drawn.
    pub(super) fn hide(&mut self) {
        self.overlay = None;
        for sent in &mut self.pending {
            sent.drawn = false;
        }
    }

    /// A key was sent. Behind a command that this engine does not know, the
    /// window may be another program's.
    pub(super) fn suspect(&mut self) {
        let unknown = |sent: &super::Sent| sent.view.mode == Mode::Unknown;
        if self.on.is_some_and(super::Kind::vi) && self.pending.back().is_some_and(unknown) {
            self.strange = Some(self.numbered);
        }
    }

    /// A screen was compared with the views; `last` is the mode behind the
    /// newest key that was found on it.
    pub(super) fn judge(&mut self, banner: Banner, last: Option<Mode>) {
        if named(banner) {
            self.unsaid = false;
            self.quiet = false;
        } else if self.banners && last.is_some_and(Mode::types) {
            // Letters were typed, and this editor would say so.
            self.unsaid = true;
        }
        let Some(number) = self.strange else { return };
        let waits = self.pending.front().is_some_and(|p| p.number <= number);
        let entry = |base: &View| matches!(base.mode, Mode::Entry(_)) && base.entry.is_some();
        if !waits && (named(banner) || self.base.as_ref().is_some_and(entry)) {
            self.strange = None;
        }
    }

    /// Whether the screen speaks for the mode that the guesses rest on.
    pub(super) fn vouched(&self) -> bool {
        let types = self.base.as_ref().is_some_and(|base| base.mode.types());
        let silent = !self.sign_now.is_some_and(|sign| named(sign.banner));
        let modern = self.on.is_some_and(super::Kind::vi)
            && self.habits().is_some_and(|habits| habits.modern);
        let unsaid = self.unsaid || types && silent && modern && !self.quiet;
        self.strange.is_none() && !unsaid
    }

    /// Its own mode line, or nano's title, says that letters are text.
    pub(crate) fn says_it_types(&self, grid: &Grid) -> bool {
        let types = self.base.as_ref().is_some_and(|base| base.mode.types());
        let said = match self.on {
            Some(super::Kind::Nano) => grid.row_text(0).trim_start().starts_with("GNU nano"),
            Some(kind) if kind.vi() => self
                .sign_now
                .is_some_and(|sign| matches!(sign.banner, Banner::Insert | Banner::Replace)),
            _ => false,
        };
        types && said
    }

    /// The caret is in a window where vim runs another program.
    pub(crate) fn runs_terminal(&self, grid: &Grid) -> bool {
        let Some(kind) = self.on.filter(|kind| kind.vi()) else {
            return false;
        };
        let marked = |text: &str| {
            ["[running]", "[finished]", "[Terminal]", "term://"]
                .iter()
                .any(|mark| text.contains(mark))
        };
        let below = match read::area(grid, kind) {
            Some(area) => marked(&grid.row_text(area.bottom)),
            None => (0..grid.rows).any(|y| marked(&grid.row_text(y))),
        };
        // A tab of its own.
        below || grid.row_text(0).contains("!/")
    }
}
