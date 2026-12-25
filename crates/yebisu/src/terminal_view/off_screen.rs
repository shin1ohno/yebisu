//! The terminals of the hosts that are not on screen. Their computers are not
//! driven from here, and they keep up with the window's size, so that one that
//! comes back is not drawn at its old size first and then again (herdr-app
//! #756). A window that comes back to the front is `core/worker/reclaim.rs`'s.
use super::TerminalView;
use crate::{app::Smoke, core::Command, input_geometry::InputGeometry};
use gpui::{Pixels, Size, px};
use sheprd_client::ConnectOptions;

/// The connection a size was sent on, the room and the cell it was for.
pub(crate) type Fitted = (u64, Size<Pixels>, (u32, u32));

impl TerminalView {
    /// Tells a Herdr 2 worker once that its view is drawn: a space connected
    /// in the background has attached nothing yet, and no frame would come.
    pub(super) fn show_core(&mut self) {
        let generation = self.link.generation;
        if self.looked != Some(generation)
            && let Some(core) = &self.core
            && core.send(Command::Show).is_ok()
        {
            self.looked = Some(generation);
        }
    }

    /// Another host takes the screen: from now on this view's computer is
    /// not driven from here. Herdr 1 hears it from `poll_terminal`.
    pub(crate) fn leave_screen(&mut self) {
        if !self.core_mode {
            return;
        }
        self.looked = None;
        let host = self.reconnect.target.clone();
        if let Some(core) = &self.core
            && let Some(size) = self.last_core_size(&host, core.name())
        {
            // A full queue only leaves the size to the next paint's fit.
            let _ = core.send(Command::Refit(size));
        }
    }

    /// Asks for the size this view would have in `geometry`, with the cell
    /// of `shown`, the options of the terminal on screen.
    fn fit(&mut self, geometry: InputGeometry, shown: ConnectOptions) {
        let cell = (shown.cell_width_px, shown.cell_height_px);
        let wanted = (self.link.generation, geometry.grid.size, cell);
        if !self.live.connected || self.fitted == Some(wanted) {
            return;
        }
        self.geometry = InputGeometry {
            slide: None,
            ..geometry
        };
        let surface = self.live.surface.clone();
        let panes = surface
            .as_deref()
            .map_or_else(Vec::new, |surface| self.geometry.framed_panes(surface));
        let viewport = self.viewport_size(&panes);
        if viewport.width < px(geometry.cell_width) || viewport.height < px(geometry.cell_height) {
            return;
        }
        let options = ConnectOptions {
            surface_size: crate::terminal::viewport(
                viewport.width.into(),
                viewport.height.into(),
                geometry.cell_width,
                geometry.cell_height,
            ),
            ..shown
        };
        let cells = options.surface_size;
        let sent = if self.core_mode {
            let size = sheprd_backend::Size::new(cells.cols, cells.rows).ok();
            let sent = self
                .core
                .as_ref()
                .zip(size)
                .is_some_and(|(core, size)| core.send(Command::Refit(size)).is_ok());
            // Without a frame the size knows no pane's borders (`core_size.rs`).
            if sent && surface.is_some() {
                self.note_core_size(options);
            }
            sent
        } else if let (Some(handle), Some(snapshot)) = (&self.link.handle, &self.live.snapshot) {
            // Herdr sizes the program for the view that has the focus; this
            // one only gets its frames in the new size.
            let sent = handle.resize(&snapshot.boot_id, options).is_ok();
            if sent {
                self.size = Some(options);
            }
            sent
        } else {
            false
        };
        if sent {
            self.fitted = Some(wanted);
        }
    }
}

impl Smoke {
    /// After the terminal on screen took its size: the others follow it.
    pub(super) fn fit_hidden_terminals(&mut self) {
        let Some(shown) = self.terminal.size else {
            return;
        };
        if self.shell.settle.holds() || self.text_scale.holds_resize() {
            return;
        }
        let geometry = self.terminal.own_geometry();
        let cell = (shown.cell_width_px, shown.cell_height_px);
        self.terminal.fitted = Some((self.terminal.link.generation, geometry.grid.size, cell));
        self.shell.settle.last = Some(shown);
        for view in self
            .board
            .hidden
            .values_mut()
            .chain(self.board.hidden_core.values_mut())
        {
            view.fit(geometry, shown);
        }
    }

    /// What a new Herdr 1 connection asks for before its first frame: the size
    /// drawn last, so the programs do not go through 80 x 24 (#2140).
    pub(super) fn first_options(&self) -> ConnectOptions {
        self.shell.settle.last.unwrap_or_default()
    }
}

#[cfg(all(test, unix))]
#[path = "../terminal_view_tests/off_screen.rs"]
mod tests;
