//! The size a Herdr 2 connection starts with. A program reflows at every
//! size its terminal takes, on the computer too, so a view that connects
//! again attaches with the size it had, not a default corrected later.
use super::TerminalView;
use gpui::Pixels;
use sheprd_backend::Size;
use sheprd_client::ConnectOptions;

/// The last size sent to a space's worker, and the grid it was measured for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CoreSize {
    host: String,
    space: String,
    grid: gpui::Size<Pixels>,
    options: ConnectOptions,
}

impl TerminalView {
    /// Remembers `options`, which the worker of the current space took.
    pub(super) fn note_core_size(&mut self, options: ConnectOptions) {
        let Some(core) = &self.core else {
            return;
        };
        self.core_size = Some(CoreSize {
            host: self.reconnect.target.clone(),
            space: core.name().to_owned(),
            grid: self.geometry.grid.size,
            options,
        });
    }

    /// Tells the worker once that the window came to the front. In Stage
    /// Manager it stays on the screen behind another one, so no lifecycle
    /// phase says that it is back (`reconnect.rs` hears those).
    pub(super) fn tell_core_in_front(&mut self, active: bool, boot: &str) {
        let now = (self.link.generation, boot.to_owned(), active);
        if self.surface_focus.as_ref() == Some(&now) {
            return;
        }
        if active {
            self.session_returned();
        }
        self.surface_focus = Some(now);
    }

    /// The size this view sent last for `space` of `host`.
    pub(crate) fn last_core_size(&self, host: &str, space: &str) -> Option<Size> {
        let kept = self
            .core_size
            .as_ref()
            .filter(|kept| kept.host == host && kept.space == space)?;
        let cells = kept.options.surface_size;
        Size::new(cells.cols, cells.rows).ok()
    }

    /// The size to ask for in this frame. Without a frame the panes and
    /// their borders are unknown, so `measured` is the whole column's; the
    /// size last sent for the same space, column and font already left room
    /// for them, and asking for another one would reflow every pane twice.
    /// False without either: the worker is then told `measured` to attach
    /// with, and the first frame has the size asked for.
    pub(super) fn core_options(
        &self,
        measured: ConnectOptions,
        framed: bool,
    ) -> (ConnectOptions, bool) {
        if framed || !self.core_mode {
            return (measured, true);
        }
        let space = self.core.as_ref().map(crate::core::Session::name);
        self.core_size
            .as_ref()
            .filter(|kept| {
                kept.host == self.reconnect.target
                    && Some(kept.space.as_str()) == space
                    && kept.grid == self.geometry.grid.size
                    && (kept.options.cell_width_px, kept.options.cell_height_px)
                        == (measured.cell_width_px, measured.cell_height_px)
            })
            .map_or_else(
                || {
                    let cells = measured.surface_size;
                    if let Some(core) = &self.core
                        && let Ok(size) = Size::new(cells.cols, cells.rows)
                    {
                        core.note_size(size);
                    }
                    (measured, false)
                },
                |kept| (kept.options, true),
            )
    }
}
