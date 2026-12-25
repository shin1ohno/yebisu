//! The engine's part for full-screen editors: who has the keys, and when
//! nothing may be drawn whatever the editor's model says.

use super::{Engine, pieces};
use crate::{
    Hint, Key,
    editor::{Outcome, modelled},
    learn::carries,
    trust,
};
use std::time::Duration;

/// Programs whose screen may hold another program's.
fn holds_others(name: &str) -> bool {
    matches!(name, "screen" | "zellij") || name.starts_with("tmux")
}

impl Engine {
    /// `key` goes to the editor on the screen; false when there is none.
    pub(super) fn editor_key(&mut self, now: Duration, key: &Key) -> bool {
        let outcome = self.editor.key(now, &pieces(key), &self.grid);
        if !self.editor.is_on() {
            return false;
        }
        let hushed = self.hushed();
        if hushed {
            // Never to be drawn, whatever comes next.
            self.editor.blind();
        }
        let hushed = hushed || self.unconfirmed();
        self.follow_editor();
        let count = match outcome {
            Outcome::Drawn if !hushed => &mut self.counters.drawn,
            Outcome::Withheld if !hushed => &mut self.counters.withheld,
            _ => &mut self.counters.silent,
        };
        *count = count.saturating_add(1);
        true
    }

    /// Shows a screen to the editor; false when the screen is not one.
    /// `turned`: another program reads now.
    pub(super) fn edits(&mut self, now: Duration, hint: Hint<'_>, turned: bool) -> bool {
        self.aside = false;
        let edited = self.editor.is_on();
        // An editor that runs a shell in its window keeps the keys too.
        if self.editor.frame(now, &self.grid, hint) || self.editor.is_on() {
            self.give_up_line(turned);
            if self.hushed() {
                self.editor.blind();
            }
            self.follow_editor();
            return true;
        }
        if edited {
            // What was typed for whatever comes after the editor.
            self.pending.clear();
            for (at, number, key, whole) in self.editor.unanswered() {
                self.numbered = number;
                self.push(at, key, whole);
            }
        }
        false
    }

    /// The shell's line is gone with everything typed on it.
    fn give_up_line(&mut self, turned: bool) {
        if turned && self.on_line() {
            self.withdraw();
        }
        self.hand_over();
        self.unlock();
        self.pending.clear();
    }

    pub(super) fn editor_tick(&mut self, now: Duration) -> bool {
        let before = self.overlay.clone();
        self.editor.tick(now, &self.grid);
        self.follow_editor();
        before != self.overlay
    }

    /// The editor's guess is the engine's while an editor is on the screen.
    pub(super) fn follow_editor(&mut self) {
        let hushed = self.hushed() || self.unconfirmed();
        self.overlay.clone_from(&self.editor.overlay);
        if hushed {
            self.overlay = None;
        }
        for took in self.editor.confirmed.drain(..) {
            self.counters.confirm(took);
        }
        let repaired = std::mem::take(&mut self.editor.repaired);
        self.counters.repaired = self.counters.repaired.saturating_add(repaired);
    }

    /// Whether nothing may be drawn, whatever anything else says: a program
    /// is in front that asks for secrets, or the screen may not be the
    /// editor's own.
    pub(super) fn hushed(&self) -> bool {
        let name = self.front.name();
        let hosts = self.editor.is_on() && name.is_some_and(hosts_editor);
        if self.front.asks() && !hosts || self.in_box() && name.is_some_and(carries) {
            return true;
        }
        if self.in_box() && self.front.bracketed == Some(false) {
            // Every agent turns it on for its box.
            return true;
        }
        if !self.editor.is_on() {
            // A shell inside an editor, or an editor that is starting.
            return name.is_some_and(modelled) && self.front.alternate == Some(true);
        }
        let stranger = name.is_some_and(|name| {
            !modelled(name) && !self.front.is_shell() && !holds_others(name) && !hosts_editor(name)
        });
        self.aside
            || stranger
            || name.is_none_or(holds_others) && self.divided()
            || self.editor.runs_terminal(&self.grid)
            || self.asks_here()
    }

    /// The program in front only started the editor, and asks for a password
    /// before or after it: nothing is drawn unless the editor itself says
    /// that letters are typed.
    fn unconfirmed(&self) -> bool {
        let front = &self.front;
        self.editor.is_on()
            && front.name().is_some_and(hosts_editor)
            && !(front.alternate == Some(true)
                && front.bracketed == Some(true)
                && self.editor.says_it_types(&self.grid))
    }

    /// A border of a multiplexer is on the screen: the caret may be in the
    /// pane of another program.
    pub(super) fn divided(&self) -> bool {
        let is = |x: u16, y: u16, signs: &[&str]| {
            self.grid
                .slot(x, y)
                .is_some_and(|slot| signs.contains(&slot.sym.as_str()))
        };
        let (cols, rows) = (self.grid.cols, self.grid.rows);
        let across = |y: u16| (0..cols).filter(|&x| is(x, y, &["─", "━", "═"])).count();
        let down = |x: u16| (0..rows).filter(|&y| is(x, y, &["│", "┃", "║"])).count();
        (0..rows).any(|y| across(y) >= usize::from(cols / 3).max(2))
            || (0..cols).any(|x| down(x) >= usize::from(rows / 3).max(2))
    }

    /// The caret stands behind a question for a secret.
    fn asks_here(&self) -> bool {
        let Some(caret) = self.grid.caret else {
            return false;
        };
        let text: String = (0..caret.x)
            .filter_map(|x| self.grid.slot(x, caret.y))
            .filter(|slot| !slot.spacer)
            .map(|slot| slot.sym.as_str())
            .collect();
        trust::asks(&text) && trust::secret(&text)
    }
}

/// Programs that run an editor and keep their own name in front.
fn hosts_editor(name: &str) -> bool {
    matches!(name, "crontab" | "gh" | "git" | "hg" | "jj" | "svn")
}
