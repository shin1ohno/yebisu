//! The engine's part for the moments when another program or another place
//! takes the keys: a line, a box and a program that is not known each start
//! without the trust of the one before.

use super::{Engine, Wrap};
use crate::learn::leaves_line;

impl Engine {
    /// The keys go into an agent's box.
    pub(super) fn in_box(&self) -> bool {
        self.lock
            .as_ref()
            .is_some_and(|lock| matches!(lock.field.wrap, Wrap::Box(_)))
    }

    /// What was typed until now was typed before the user saw what comes.
    pub(super) fn unsee(&mut self) {
        for pending in &mut self.pending {
            pending.seen = false;
        }
    }

    /// The first `count` keys stand on a line that no editor reads: what the
    /// kernel shows there may still be read by the next prompt.
    pub(super) fn cook(&mut self, count: usize) {
        let plain = |lock: &super::Lock| {
            lock.prompt.trust == Some(crate::trust::Trust::Never) && lock.was.is_none()
        };
        if self.front.bracketed == Some(false) && self.lock.as_ref().is_some_and(plain) {
            let keys = self.pending.iter().take(count).cloned();
            self.cooked.extend(keys);
            let over = self.cooked.len().saturating_sub(super::MAX_PENDING);
            self.cooked.drain(..over);
        }
    }

    /// Bracketed paste changed. `reads`: an editor begins to read, first of
    /// all what was typed ahead.
    pub(super) fn cooked_come_back(&mut self, reads: bool) {
        let keys = std::mem::take(&mut self.cooked);
        if reads {
            for mut key in keys.into_iter().rev() {
                (key.seen, key.drawn, key.kept) = (false, false, false);
                (key.state, key.edit) = (None, None);
                self.pending.push_front(key);
            }
        }
    }

    /// The caret stands on a line while a box or another program's field is
    /// locked. Returns false when the screen may be half drawn.
    pub(super) fn leave_field(&mut self, fresh: bool) -> bool {
        let field = |lock: &super::Lock| lock.prompt.trust.is_none();
        if self.lock.as_ref().is_some_and(field) {
            if fresh {
                return false;
            }
            self.unlock();
            self.unsee();
        }
        true
    }

    /// The shell's line gave way to something else, by what was submitted
    /// on it.
    pub(super) fn hand_over(&mut self) {
        let submit = self
            .pending
            .iter()
            .position(|pending| leaves_line(&pending.key));
        match submit {
            Some(at) if self.on_line() => self.leave_line(at),
            // Nobody knows what the shell was told to do.
            Some(_) => self.front.wary = true,
            None => {}
        }
        self.left = false;
        self.unsee();
    }

    /// Another program reads, in a place whose rules are not known.
    pub(super) fn drop_field(&mut self) {
        if !self.on_line() && !self.in_box() {
            self.unlock();
            self.unsee();
        }
    }

    /// How many of the pending keys were pressed on the line they go to.
    pub(super) fn pressed_here(&self) -> usize {
        self.pending
            .iter()
            .take_while(|pending| pending.seen)
            .count()
    }
}
