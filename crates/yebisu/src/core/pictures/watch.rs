//! A terminal of the tab in use that is only looked at, with its pictures: the
//! rules of `core/observer.rs`, which previews use. Its size is the host's, from
//! a list the caller has anyway, and at another one the host paints it anew.
//! It never types, resizes, takes the focus or answers.
use super::{PictureTerminal, open, replay};
use crate::core::observer;
use sheprd_backend::{ClientPaneInputEvent, Role, Size};
use sheprd_core_client::Result;

/// The size the emulator gets for a terminal of `size`: one column holds no
/// wide character.
pub(super) fn held(size: Size) -> Size {
    Size::new(size.cols().max(observer::LEAST), size.rows()).unwrap_or(size)
}

impl PictureTerminal {
    pub(in crate::core) fn watches(&self) -> bool {
        self.role == Role::Observer
    }

    /// The host lists the terminal with `listed` cells. At another size it is
    /// painted anew, and without its pictures: the host does not keep them.
    pub(in crate::core) fn follow(&mut self, listed: Size) -> Result<()> {
        if !self.watches() {
            return Ok(());
        }
        if listed == self.size {
            self.asked = None;
        }
        if listed == self.size || self.asked == Some(listed) || self.end.is_some() {
            return Ok(());
        }
        self.again(listed)?;
        self.asked = Some(listed);
        Ok(())
    }

    /// Whether the program would get bytes for `event`: a mouse report, or the
    /// arrow keys a wheel turn is for a pager.
    pub(in crate::core) fn wants(&self, event: &ClientPaneInputEvent) -> bool {
        self.end.is_none() && !self.emulator.encode(event).is_empty()
    }

    /// Attaches anew at `size`. Refused, the attachment that is there stays.
    fn again(&mut self, size: Size) -> Result<()> {
        let history = if self.replays { replay(size.cols()) } else { 0 };
        let opened = open(&self.backend, &self.address, size, self.role, history)?;
        self.leave();
        self.begin(opened);
        Ok(())
    }

    /// Nothing was painted in time: asked once more, without history.
    pub(super) fn silent(&mut self) {
        if !std::mem::take(&mut self.replays) {
            return;
        }
        if let Err(error) = self.again(self.size) {
            tracing::debug!(%error, "Herdr 2 watched terminal");
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
