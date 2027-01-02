//! Why a paste did nothing (herdr-app#810). The terminal's status line is
//! replaced by the next frame and its text is hidden behind a tap, or not
//! drawn at all in the compact layout, so a refused paste looked like a dead
//! key. The reason stays over the terminal for a while, in every layout.
use crate::{
    app::Smoke,
    host_text::excerpt,
    layout::TOAST_SIZE,
    notification_view::{HELD, overlay_bottom},
    shell::style::{color, metric, radius},
};
use gpui::{AnyElement, Context, Role, Window, div, prelude::*, px, rgb};
use std::time::{Duration, Instant};

/// The terminal has no place for the text: its line is lost, or something
/// over it holds the keys.
pub(crate) const NO_INPUT: &str = "Not pasted: the terminal takes no input now";

/// Two rows of the Simulator's QA strip.
const QA_STRIP: f32 = 96.;

/// Long enough to read two lines.
const SHOWN: Duration = Duration::from_secs(8);

pub(crate) struct PasteNotice {
    text: String,
    until: Instant,
}

impl Smoke {
    /// Shows `reason`, which may hold a file's name or the host's own words.
    pub(crate) fn refuse_paste(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.paste_notice = Some(PasteNotice {
            text: excerpt(reason.as_bytes()),
            until: Instant::now() + SHOWN,
        });
        cx.notify();
    }

    /// Every poll.
    pub(crate) fn poll_paste_notice(&mut self, now: Instant, cx: &mut Context<Self>) {
        // The open … menu may have its place (`toast_aside`).
        if self.shell.frame.overflow_open
            && let Some(notice) = &mut self.paste_notice
        {
            notice.until = notice.until.max(now + HELD);
        }
        if self
            .paste_notice
            .take_if(|notice| notice.until <= now)
            .is_some()
        {
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn paste_notice_text(&self) -> Option<&str> {
        self.paste_notice
            .as_ref()
            .map(|notice| notice.text.as_str())
    }

    pub(crate) fn render_paste_notice(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let notice = self.paste_notice.as_ref()?;
        let aside = self.toast_aside(window)?;
        // The notification overlay has the same place.
        let above = if self.notifications.toast.is_some() {
            TOAST_SIZE.height
        } else {
            0.
        };
        // So have the controls of the Simulator's QA strip, which a test
        // presses while the notice still shows.
        let strip = if crate::shell::qa_strip::qa_strip_enabled() {
            QA_STRIP
        } else {
            0.
        };
        Some(
            div()
                .id("paste-notice")
                .debug_selector(|| "paste-notice".into())
                .role(Role::Alert)
                .aria_label(notice.text.clone())
                .absolute()
                .bottom(
                    overlay_bottom(&window.insets()) + self.toast_lift(window) + px(above + strip),
                )
                .right(aside + px(metric::INLINE_GAP))
                .max_w(self.toast_max_width(window))
                .p(px(metric::INSET))
                .rounded(radius::of(radius::CONTROL))
                .border_1()
                .border_color(rgb(color::YELLOW))
                .bg(rgb(color::SURFACE))
                .text_color(rgb(color::TEXT))
                .occlude()
                .child(notice.text.clone())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.paste_notice = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}
