//! The saved hosts could not be read (a file of a newer version, a read
//! error). The file is kept as it is, so the sheet says that and offers to
//! read it again; it does not look like a new install.
use super::view::button;
use crate::{
    app::Smoke,
    setup::Job,
    shell::style::{color, metric},
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

const NOTE: &str = "The saved hosts could not be read. They are still on this iPad.";

impl Smoke {
    /// The note and its Retry, while the hosts are unknown.
    pub(super) fn hosts_load_failed(
        &self,
        id: &'static str,
        retry: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.setup.load_failed {
            return None;
        }
        let read_again = cx.listener(|this, _, _, cx| this.start_job(Job::Load, cx));
        Some(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_col()
                .items_start()
                .gap(px(metric::INLINE_GAP))
                .child(div().text_color(rgb(color::TEXT)).child(NOTE))
                .child(button(retry, "Retry", !self.setup.busy, true).on_click(read_again))
                .into_any_element(),
        )
    }
}
