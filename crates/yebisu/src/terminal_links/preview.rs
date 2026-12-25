//! Where a labelled link goes, shown before it is pressed (parity #314).
//!
//! An OSC 8 hyperlink can be drawn as one address and open another. While
//! Command is held and the pointer rests on a link whose text is not its
//! address, the address shows in a small box by the link. It takes no press,
//! no hover and no layout room, and goes with Command, the pointer or the
//! frame it was read from. A finger has no hover: its Command tap on such a
//! link shows the link card instead of opening (`open.rs`).
use super::{Link, Target, menu::drawn};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::style::{color, metric, radius, shadow, text},
};
use gpui::{
    AnyElement, Context, Pixels, Point, SharedString, Window, anchored, canvas, deferred, div,
    point, prelude::*, px, rgb,
};
use sheprd_client::protocol::PaneSurfaceFrame;

/// The most rows of text the box shows.
const MAX_LINES: usize = 3;

/// The address `link` opens, when the pane draws something else for it.
pub(super) fn hidden_target<'a>(surface: &PaneSurfaceFrame, link: &'a Link) -> Option<&'a str> {
    match &link.target {
        Target::Web(url) if super::touch::drawn_text(surface, link).trim() != url => Some(url),
        _ => None,
    }
}

/// Notes `target` as previewed once `shown`, its text, fits the box: one that
/// is cut there was not seen, and a press on its link asks first.
fn seen_whole(shown: SharedString, target: String, cx: &Context<Smoke>) -> impl IntoElement {
    let owner = cx.entity().downgrade();
    canvas(
        move |bounds, window, cx| {
            let style = window.text_style();
            let size = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(shown.len());
            // GPUI's cache would give back the cut text for the same width.
            let width = bounds.size.width - px(2. * metric::SMALL_INSET) + px(0.01);
            let system = window.text_system();
            let text = system.shape_text(shown, size, &[run], Some(width), None);
            let lines = text.map(|lines| {
                let rows = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
                rows.sum::<usize>()
            });
            if lines.is_ok_and(|lines| lines <= MAX_LINES) {
                // The view may be gone; nothing opens then.
                let _ = owner.update(cx, |this, _| {
                    this.terminal.link_hover.previewed = Some(target);
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Smoke {
    /// The address of the hovered link in a mod's text, and the place below
    /// its line. A mod can hide the words that are the address, so it always
    /// shows.
    fn mod_preview(&self) -> Option<(String, Point<Pixels>)> {
        let (read, link) = self.terminal.link_hover.in_mod()?;
        let Target::Web(url) = super::named_target(&link.url) else {
            return None;
        };
        self.mod_link_current(read)
            .then(|| (url, point(link.at.x, link.at.y + link.line)))
    }

    /// The box, or `None` while no labelled link is hovered with Command.
    pub(super) fn render_link_preview(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.terminal.link_hover.previewed = None;
        if self.url_card_blocker(None).is_some() {
            return None;
        }
        let command = window.modifiers().platform && self.terminal.link_hover.trusts_keyboard();
        let margin = px(metric::SMALL_INSET);
        let (target, canvas, at) = match self.mod_preview() {
            Some((target, at)) if command => (target, self.uncovered_window(window), at),
            _ => {
                let position = self.terminal.link_hover.position()?;
                let link = self.terminal.hovered_web_link(command)?;
                let (_, surface) = self.terminal.coherent_frame()?;
                let target = hidden_target(&surface, &link)?.to_owned();
                let canvas = self.terminal.canvas_bounds?;
                // Below the hovered row, so it hides neither the link nor its line.
                let y = position.y + px(self.terminal.geometry.cell_height);
                (target, canvas, point(canvas.origin.x + margin, y))
            }
        };
        let shown = drawn(&target);
        let seen = seen_whole(shown.clone().into(), target, cx);
        let width = (canvas.size.width - margin * 2.).max(px(0.));
        let body = div()
            .id("link-preview")
            .debug_selector(|| "link-preview".into())
            .max_w(width)
            .px(px(metric::SMALL_INSET))
            .py(px(metric::TIGHT_GAP))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .text_points(text::SECONDARY)
            .rounded(radius::of(radius::CONTROL))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .whitespace_normal()
            .line_clamp(MAX_LINES)
            .child(shown)
            .child(seen);
        Some(
            deferred(anchored().position(at).snap_to_window().child(body))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
