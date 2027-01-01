//! Git and the agents' own records at the end of the report, as drawn: a line each,
//! and everything about them once they are open.
use super::{
    aside::{Kind, Part},
    parts::{self, Glyph},
    report_view::card,
};
use crate::{
    app::Smoke,
    shell::{
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

fn name(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Git => ("night-git", "Git, as it is now"),
        Kind::Records => ("night-records", "Records of agents"),
    }
}

impl Smoke {
    pub(super) fn report_parts(&self, parts: &[Part], cx: &mut Context<Self>) -> AnyElement {
        if parts.is_empty() {
            return div().into_any_element();
        }
        let mut card = card("night-parts");
        for part in parts {
            let open = self.shell.night.report.open_parts.contains(&part.kind);
            card = card.child(part_head(part, open, cx));
            if open {
                card = card.child(part_lines(part));
            }
        }
        card.into_any_element()
    }
}

fn part_head(part: &Part, open: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let kind = part.kind;
    let (id, title) = name(kind);
    let brief = part.brief.clone();
    let does = if open { "Shows less" } else { "Shows all" };
    let glyph = if open { Glyph::Fold } else { Glyph::Unfold };
    parts::control(id, format!("{title}: {brief}. {does}"))
        .debug_selector(move || id.into())
        .aria_expanded(open)
        .justify_start()
        .px(px(metric::INSET))
        .py(px(metric::TIGHT_GAP))
        .gap(px(metric::ROW_GAP))
        .hover(|head| head.bg(rgb(color::RAISED)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(weight::BOLD).child(title))
                .child(
                    div()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(brief),
                ),
        )
        .child(glyph.draw(color::ACCENT))
        .on_click(cx.listener(move |this, _, _, cx| this.turn_part(kind, cx)))
        .into_any_element()
}

fn part_lines(part: &Part) -> AnyElement {
    let id = name(part.kind).0;
    let lines = part.lines.iter().map(|line| {
        div()
            .px(px(metric::INSET))
            .py(px(metric::TIGHT_GAP))
            .flex()
            .flex_col()
            .children(
                line.whose
                    .clone()
                    .map(|whose| div().font_weight(weight::MEDIUM).child(whose)),
            )
            .child(div().text_color(rgb(color::MUTED)).child(line.said.clone()))
    });
    div()
        .debug_selector(move || format!("{id}-lines"))
        .flex()
        .flex_col()
        .pb(px(metric::TIGHT_GAP))
        .children(lines)
        .into_any_element()
}
