//! The underline that shows, while Command is held, that the web address
//! under the pointer opens (L66, artboard OpenUrl). It is the fork's hovered
//! link line (`TerminalPainter::paint_link`): one point, solid, in each
//! cell's text colour, on every row of the address, where an explicit
//! hyperlink's dashes are drawn at rest, so it replaces them. A finger has no
//! hover, so only a pointer shows it; links that open nothing show none.
use super::{Link, Target};
use crate::{
    app::Smoke,
    input_geometry::PanePlacement,
    mod_view::LinkAt,
    shell::mod_links::{ModLink, ModSurface},
    terminal::in_rect,
    terminal_view::TerminalView,
};
use gpui::{Context, ModifiersChangedEvent, MouseMoveEvent, Pixels, Point, Window};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::ops::Range;

/// Where the pointer rests over the terminal, the rows last underlined, and
/// whether the window's Command can be believed.
#[derive(Default)]
pub(crate) struct Hover {
    position: Option<Point<Pixels>>,
    shown: Vec<(u16, Range<u16>)>,
    /// The link in a mod's text under the pointer, and where it goes. A mod
    /// underlines its links itself.
    in_mod: Option<(ModLink, LinkAt)>,
    /// The address the last draw showed beside a labelled link (`preview.rs`).
    pub(super) previewed: Option<String>,
    /// Whether the window was active at the last render.
    active: Option<bool>,
    /// Set when the scene became active again: a key released while
    /// another app was in front (Safari, after an open) never reaches this
    /// one, so the window may still believe Command is held. Cleared by the
    /// next modifier change the keyboard sends.
    stale: bool,
}

impl Hover {
    /// Where the pointer rests over the terminal.
    pub(super) fn position(&self) -> Option<Point<Pixels>> {
        self.position
    }

    /// The link in a mod's text under the pointer.
    pub(super) fn in_mod(&self) -> Option<&(ModLink, LinkAt)> {
        self.in_mod.as_ref()
    }

    /// The address shown beside the hovered link now.
    #[cfg(test)]
    pub(crate) fn previewed(&self) -> Option<&str> {
        self.previewed.as_deref()
    }

    /// The rows underlined now.
    #[cfg(test)]
    pub(crate) fn underlined(&self) -> &[(u16, Range<u16>)] {
        &self.shown
    }

    /// Takes the pointer to rest at `position` (QA's forced hover).
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn rest_at(&mut self, position: Point<Pixels>) {
        self.position = Some(position);
    }
}

impl Hover {
    /// Notes the window's activity at a render; becoming active again
    /// stops trusting the window's held modifiers.
    pub(crate) fn observe_active(&mut self, active: bool) {
        if self.active == Some(false) && active {
            self.stale = true;
        }
        self.active = Some(active);
    }

    /// Whether the window's held Command reflects the keyboard.
    pub(crate) fn trusts_keyboard(&self) -> bool {
        !self.stale
    }
}

impl TerminalView {
    /// The rows of the web address under the resting pointer while Command
    /// is held; none otherwise.
    pub(crate) fn hovered_web_rows(&self, command: bool) -> Vec<(u16, Range<u16>)> {
        self.hovered_web_link(command)
            .map(|link| link.rows().collect())
            .unwrap_or_default()
    }

    /// The link that opens under the resting pointer while Command is held.
    pub(super) fn hovered_web_link(&self, command: bool) -> Option<Link> {
        let position = self.link_hover.position.filter(|_| command)?;
        let (_, surface) = self.coherent_frame()?;
        let (column, row) = self.geometry.cell_at(&surface, position, None)?;
        match self.read_link(&surface, column, row) {
            // Only an address that opens as read: a candidate Herdr must
            // still resolve, or one Herdr 2's marks cannot settle, shows no
            // line, as its extent is not known.
            Some(
                link @ Link {
                    target: Target::Web(_) | Target::Terminal(_),
                    unproven: false,
                    ..
                },
            ) => Some(link),
            _ => None,
        }
    }

    /// Underlines the hovered web address, after the frame is painted.
    pub(crate) fn paint_link_hover(
        &self,
        surface: &PaneSurfaceFrame,
        panes: &[PanePlacement<'_>],
        window: &mut Window,
    ) {
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        let forced = super::qa::forced_hover();
        #[cfg(not(any(test, all(target_os = "ios", target_abi = "sim"))))]
        let forced = false;
        let held = window.modifiers().platform && self.link_hover.trusts_keyboard();
        let rows = self.hovered_web_rows(held || forced);
        let Some((row, columns)) = rows.first() else {
            return;
        };
        // Framed panes paint the frame from their own origin; one pane, or
        // none, from the grid's.
        let origin = panes
            .iter()
            .find(|placement| in_rect(placement.pane.inner_rect, columns.start, *row))
            .map_or(self.geometry.grid.origin, |placement| {
                placement.frame_origin
            });
        self.painter.paint_link(
            &surface.frame,
            origin,
            self.geometry.cell_width,
            &rows,
            window,
        );
    }
}

impl Smoke {
    /// The pointer moved over the terminal. A drag is no hover.
    pub(crate) fn link_hover_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.terminal.link_hover.position =
            event.pressed_button.is_none().then_some(event.position);
        self.refresh_link_hover(event.modifiers.platform, cx);
    }

    /// Command went down or up while the pointer may rest on an address.
    pub(crate) fn link_hover_modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        cx: &mut Context<Self>,
    ) {
        // The keyboard spoke: the window's modifiers are current again.
        self.terminal.link_hover.stale = false;
        if self.terminal.link_hover.in_mod.is_some() {
            // The preview comes and goes with Command.
            cx.notify();
        }
        self.refresh_link_hover(event.modifiers.platform, cx);
    }

    /// The pointer is over `link` in the text of the mod at `surface`.
    pub(crate) fn link_hover_mod(
        &mut self,
        surface: &ModSurface,
        link: LinkAt,
        cx: &mut Context<Self>,
    ) {
        let before = self.terminal.link_hover.in_mod.take();
        if before.is_none_or(|(_, before)| before.url != link.url) {
            cx.notify();
        }
        let read = self.mod_link(surface, &link);
        self.terminal.link_hover.in_mod = read.map(|read| (read, link));
    }

    /// The pointer is over no link of the mod at `surface`, unless it was
    /// told of one at `at`.
    pub(crate) fn link_hover_left_mod(
        &mut self,
        surface: &ModSurface,
        at: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let left =
            |(read, link): &mut (ModLink, LinkAt)| read.surface == *surface && Some(link.at) != at;
        if self.terminal.link_hover.in_mod.take_if(left).is_some() {
            cx.notify();
        }
    }

    /// The pointer left the terminal.
    pub(crate) fn link_hover_left(&mut self, cx: &mut Context<Self>) {
        self.terminal.link_hover.position = None;
        self.refresh_link_hover(false, cx);
    }

    /// Repaints only when the underlined rows change.
    fn refresh_link_hover(&mut self, command: bool, cx: &mut Context<Self>) {
        let rows = self.terminal.hovered_web_rows(command);
        if rows != self.terminal.link_hover.shown {
            self.terminal.link_hover.shown = rows;
            cx.notify();
        }
    }
}
