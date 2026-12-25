//! The questions that lie over the gallery: the approval of code that will run on
//! the host with everything its user may do, and removing.
use super::{
    CALM, Gallery, Place,
    look::Look,
    model::{Approval, Card},
    parts::{self, Tone},
};
use crate::shell::{
    style::{metric, radius, shadow, text, tint, weight},
    text_size::TextPoints as _,
};
use gpui::{AnyElement, Context, Rgba, Role, Window, div, prelude::*, px, rgb};

const WIDTH: f32 = 560.0;

impl Gallery {
    pub(super) fn render_card(
        &self,
        place: &Place,
        look: &Look,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = self.model.card.as_ref()?;
        let (title, body, yes) = match card {
            Card::Approval(approval) => (
                format!(
                    "“{}” runs with full power on {}",
                    approval.item.name, self.host
                ),
                self.approval(approval, look),
                "Approve and Install",
            ),
            Card::Remove { name, .. } => (
                format!("Remove “{name}” from {}?", self.host),
                vec![
                    div()
                        .child(
                            "Its code is taken out and your approval is forgotten. What it saved \
                             stays, and terminals it opened go on. The host's windows start again.",
                        )
                        .into_any_element(),
                ],
                "Remove",
            ),
        };
        let is_on = self.model.can_say_yes();
        let is_approval = matches!(card, Card::Approval(_));
        let tone = if is_approval {
            Tone::Main
        } else {
            Tone::Danger
        };
        let bounds = place.bounds;
        let width = bounds.size.width.min(px(WIDTH));
        let panel = div()
            .id("gallery-card")
            .debug_selector(|| "gallery-card".into())
            .role(Role::AlertDialog)
            .aria_label(title.clone())
            .occlude()
            .w(width)
            .max_h(bounds.size.height)
            .flex()
            .flex_col()
            .bg(rgb(look.surface))
            .text_color(rgb(look.text))
            .text_points(text::BASE)
            .border_1()
            .border_color(rgb(look.line))
            .rounded(px(radius::SHEET))
            .shadow(vec![shadow::SHEET.box_shadow()])
            .overflow_hidden()
            .child(
                div()
                    .id("gallery-card-title")
                    .role(Role::Heading)
                    .flex_none()
                    .p(px(metric::SIDE))
                    .border_b_1()
                    .border_color(rgb(look.line))
                    .text_points(text::PAGE_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .when(is_approval, |title| title.text_color(rgb(look.yellow)))
                    .child(title),
            )
            .child(
                div()
                    .id("gallery-card-body")
                    .debug_selector(|| "gallery-card-body".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(self.card_thumb.handle())
                    .p(px(metric::SIDE))
                    .flex()
                    .flex_col()
                    .gap(px(metric::SIDE))
                    .children(body)
                    .child(self.card_thumb.thumb()),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(metric::INLINE_GAP))
                    .p(px(metric::GAP))
                    .border_t_1()
                    .border_color(rgb(look.line))
                    .child(
                        parts::button("gallery-no", "Cancel", Tone::Usual, true, look)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change(window, cx, |model| model.answer_card(false));
                            }))
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::GALLERY_CANCEL,
                                "Cancel",
                            )),
                    )
                    .child(
                        parts::button("gallery-yes", yes, tone, is_on, look)
                            .when(is_on, |button| {
                                button.on_click(cx.listener(|this, _, window, cx| {
                                    if this.is_calm(cx) {
                                        this.change(window, cx, |model| model.answer_card(true));
                                    }
                                }))
                            })
                            .children(crate::qa_ax::mark(crate::qa_ax::ids::GALLERY_APPROVE, yes)),
                    ),
            );
        let middle = bounds.center();
        let size = window.viewport_size();
        Some(
            div()
                .id("gallery-card-place")
                .absolute()
                .inset_0()
                .occlude()
                .bg::<Rgba>(tint::SHEET_SCRIM.into())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    // As wide as the window and as high as the sheet, around its middle.
                    div()
                        .absolute()
                        .left(middle.x - size.width / 2.0)
                        .top(bounds.origin.y)
                        .w(size.width)
                        .h(bounds.size.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(panel),
                )
                .into_any_element(),
        )
    }

    /// The approval has been on the screen for long enough to be read as one: a
    /// second tap of "Install" does not approve anything.
    fn is_calm(&self, cx: &Context<Self>) -> bool {
        let now = cx.background_executor().now();
        self.card_since
            .is_none_or(|since| now.saturating_duration_since(since) >= CALM)
    }

    fn approval(&self, approval: &Approval, look: &Look) -> Vec<AnyElement> {
        let mut body = Vec::new();
        if approval.again {
            let title = "Its files have changed since you approved them.";
            let words = ["Read again what they do.".to_owned()];
            body.push(
                parts::notes("gallery-changed", title, words, look.yellow).into_any_element(),
            );
        }
        if approval.facts.hash.is_empty() {
            let title = "It cannot be approved.";
            let words = ["The host did not say which files the approval is for.".to_owned()];
            body.push(parts::notes("gallery-no-sum", title, words, look.red).into_any_element());
        }
        let statement = if approval.statement.is_empty() {
            format!(
                "Its code can do on {} everything you can do there: read, change and delete your \
                 files, start programs, use your logins and send data anywhere. There is no \
                 sandbox.",
                self.host
            )
        } else {
            approval.statement.clone()
        };
        body.push(
            div()
                .id("gallery-statement")
                .debug_selector(|| "gallery-statement".into())
                .child(statement)
                .into_any_element(),
        );
        body.push(parts::heading("WHAT READING ITS FILES TELLS", look));
        body.push(parts::sentences("gallery-card-needs", &approval.needs));
        body.push(parts::facts(&approval.facts, look));
        body
    }
}
