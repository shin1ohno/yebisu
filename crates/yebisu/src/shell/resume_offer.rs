//! "Claude ran here before the restart": a note over the pane in use while
//! a restart of the host left a shell where an agent was (herdr-app #1568).
//! Continue types the command the note shows and Return, once; nothing is
//! ever typed without that press.
use crate::shell::style::{color, metric, radius, shadow, text};
use crate::shell::text_size::TextPoints as _;
use crate::{app::Smoke, core::resume::Offer, terminal::InputTarget};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};

const GONE: &str = "This terminal runs something else now";

impl Smoke {
    /// The pane in use and the agent it can go on with.
    pub(crate) fn resume_offer(&self) -> Option<(String, Offer)> {
        let core = self.terminal.core.as_ref();
        let core = core.filter(|_| self.terminal.core_mode && self.terminal.live.connected)?;
        let snapshot = self.terminal.live.snapshot.as_ref()?;
        let pane = snapshot.focused_pane_id.clone()?;
        let offer = core.resume_offer(&pane)?;
        Some((pane, offer))
    }

    /// Continue, pressed on the note of `pane`.
    pub(crate) fn continue_agent(&mut self, pane: &str) {
        let offer = self.resume_offer().filter(|(shown, _)| shown == pane);
        let command = offer.and_then(|(_, offer)| offer.command);
        self.refresh_terminal_input();
        let destination = self.terminal.input.destination.clone();
        let destination = destination
            .filter(|to| matches!(&to.target, InputTarget::Pane(target) if target == pane));
        let (Some(command), Some(destination)) = (command, destination) else {
            self.terminal.live.status = GONE.into();
            return;
        };
        self.forget_agent(pane);
        self.send_terminal(crate::terminal_input::GeneratedInput {
            destination,
            event: sheprd_backend::ClientPaneInputEvent::TextCommit(format!("{command}\r")),
        });
    }

    fn forget_agent(&self, pane: &str) {
        if let Some(core) = &self.terminal.core {
            core.forget_resume_offer(pane);
        }
    }

    pub(crate) fn render_resume_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pane, offer) = self.resume_offer()?;
        let button = |id: &'static str, label: &'static str, ink| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .h(px(metric::TOUCH))
                .px(px(metric::INLINE_GAP))
                .flex()
                .items_center()
                .text_color(rgb(ink))
                .child(label)
        };
        let place = if offer.folder.is_empty() {
            String::new()
        } else {
            format!(" in {}", offer.folder)
        };
        let (go_on, dismiss) = (pane.clone(), pane);
        let note = div()
            .debug_selector(|| "resume-offer".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .px(px(metric::SIDE))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .text_points(text::SECONDARY)
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .child(format!(
                "{} ran here{place} before the host restarted.",
                offer.app
            ))
            // Whole: the folder in it is the host's word.
            .children(offer.command.clone().map(|command| {
                div()
                    .debug_selector(|| "resume-command".into())
                    .max_w_full()
                    .text_color(rgb(color::MUTED))
                    .child(command)
            }))
            .children(offer.command.map(|_| {
                button("resume-continue", "Continue", color::ACCENT).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.continue_agent(&go_on);
                        cx.notify();
                    },
                ))
            }))
            .child(
                button("resume-dismiss", "Dismiss", color::MUTED).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.forget_agent(&dismiss);
                        cx.notify();
                    },
                )),
            );
        Some(
            div()
                .absolute()
                .bottom(px(metric::SIDE))
                .left_0()
                .right_0()
                .px(px(metric::SIDE))
                .flex()
                .justify_center()
                .child(crate::front_layer::front_layer(
                    note.into_any_element(),
                    self.front_layers.clone(),
                ))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "resume_offer_tests.rs"]
mod tests;
