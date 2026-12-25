//! The last coherent frame, kept on screen while the selected view's link
//! is dialed again after Background (docs/p5-design.md). It is only drawn,
//! dimmed: input, the size sent, the focus report and the observations
//! read the view's own `Live`, which starts over. It goes on the first
//! coherent frame of the view's own, a host switch or a version mismatch.
use super::TerminalView;
use crate::{
    hosts::mutants::{Mutant, mutated},
    shell::rename::labels::ChipRename,
};
use gpui::{App, Bounds, Font, Pixels, Window, fill, rgba};
use sheprd_client::protocol::{ClientShellSnapshot, PaneSurfaceFrame};
use std::sync::Arc;

/// The veil's strength over a retained frame: 60 %.
const VEIL_ALPHA: u32 = 0x99;

/// The veil for a theme's `0xRRGGBB` background. The shift drops anything above
/// those 24 bits: the veil's strength is never the theme's.
fn veil(background: u32) -> u32 {
    (background << 8) | VEIL_ALPHA
}

/// A coherent snapshot and surface, and the selection they were shown in.
pub(crate) struct RetainedFrame {
    /// `Board::selection` when it was kept: a host switch moves it on.
    selection: u64,
    snapshot: Arc<ClientShellSnapshot>,
    surface: Arc<PaneSurfaceFrame>,
}

/// A frame to draw: its snapshot and the surface of the same boot and
/// projection.
pub(crate) type Frame = (Arc<ClientShellSnapshot>, Arc<PaneSurfaceFrame>);

impl TerminalView {
    /// Keeps the coherent frame the view shows now, shown in `selection`.
    /// Nothing when it shows none.
    pub(crate) fn retain_frame(&mut self, selection: u64) {
        self.retained = self
            .coherent_frame()
            .map(|(snapshot, surface)| RetainedFrame {
                selection,
                snapshot,
                surface,
            });
    }

    /// The frame to draw in `selection` while the view has no coherent
    /// frame of its own. A frame of the view's own, another selection or a
    /// version mismatch drops it for good. The pair is never split: a new
    /// surface alone is not drawn with the retained snapshot.
    pub(crate) fn retained_frame(&mut self, selection: u64) -> Option<Frame> {
        let kept = self.retained.as_ref()?;
        if kept.selection != selection
            || self.live.version_mismatch.get().is_some()
            || self.coherent_frame().is_some()
        {
            self.retained = None;
            return None;
        }
        if mutated(Mutant::RetainedPairsNewSurface)
            && let Some(surface) = &self.live.surface
        {
            return Some((kept.snapshot.clone(), surface.clone()));
        }
        Some((kept.snapshot.clone(), kept.surface.clone()))
    }

    /// Whether a retained frame waits for the view's own.
    pub(crate) fn retains_frame(&self) -> bool {
        self.retained.is_some()
    }

    /// Draws `frame` under a veil of the theme's `background`, without
    /// selection, search, link or rename marks: none of them applies to a
    /// frame of an ended link.
    pub(super) fn paint_retained(
        &mut self,
        (snapshot, surface): &Frame,
        background: u32,
        font: &Font,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let panes = self.geometry.framed_panes(surface);
        self.paint_surface(
            (snapshot, surface),
            &panes,
            &[],
            font,
            &ChipRename::default(),
            window,
            cx,
        );
        window.paint_quad(fill(bounds, rgba(veil(background))));
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "retained_tests.rs"]
mod tests;
