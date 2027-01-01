//! Settings > About > Send feedback: the person's words, the exact issue
//! that opens on GitHub, and the button that opens it in the browser. The
//! model is `settings_pages/feedback.rs`; no network code runs here.
use super::{button, choice_row, feedback_field::FeedbackField, group_heading, segment, segments};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    settings_pages::{
        Page,
        feedback::{self, Details, Herdr, Issue},
        window_report,
    },
    shell::style::{color, metric, radius, weight},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(crate) const ROW: &str = "Send feedback…";
pub(super) const TITLE: &str = "Send feedback";
pub(super) const INTRO: &str = "yebisu sends nothing itself. “Open on GitHub” opens a new issue in the browser with exactly the text below, and you submit it there. Anyone who can see the repository can read it.";
const OPEN: &str = "Open on GitHub";
const COPY: &str = "Copy text";
const DETAILS: &str = "App details";
const DETAILS_NOTE: &str = "Versions, device type and window size. Never terminal text, or the names of your hosts, users or spaces.";
const PREVIEW: &str = "WHAT OPENS ON GITHUB";
const CUT: &str = "Your text is too long for a link, so the issue stops early. “Copy text” has all of it, to paste on GitHub.";
const FULL: &str = "That did not fit: this field holds 16 KB of text.";

/// The draft, kept in memory while the app runs.
#[derive(Default)]
pub(crate) struct FeedbackState {
    pub(crate) field: Option<Entity<FeedbackField>>,
    leave_out_details: bool,
    /// The title and body drawn last.
    #[cfg(test)]
    pub(crate) drawn: Option<(TextLayout, TextLayout)>,
}

impl Smoke {
    /// The row on the About page.
    pub(super) fn feedback_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        button("settings-feedback", ROW, true)
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_page = Page::Feedback;
                // The pages share one scroll position.
                this.shell
                    .indicators
                    .settings_content
                    .handle()
                    .set_offset(Point::default());
                cx.notify();
            }))
            .children(qa_ax::mark(ids::SETTINGS_FEEDBACK_ROW, ROW))
    }

    /// The Send feedback page closes, with the sheet or for another page:
    /// its field gives up the composition and the keyboard focus. Returns
    /// whether it had the focus.
    pub(crate) fn leave_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(field) = &self.feedback.field else {
            return false;
        };
        field.update(cx, |field, cx| field.leave(cx));
        let focused = field.read(cx).focus_handle().is_focused(window);
        if focused {
            self.settings_focus.focus(window, cx);
            window.notify_text_input_changed(&self.settings_focus);
        }
        focused
    }

    /// The feedback field types this key itself (UIKit's text system does).
    pub(super) fn feedback_accepts_key(
        &self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &App,
    ) -> bool {
        let keystroke = &event.keystroke;
        self.settings_page == Page::Feedback
            && !keystroke.modifiers.platform
            && !keystroke.modifiers.control
            && self
                .feedback
                .field
                .as_ref()
                .is_some_and(|field| field.read(cx).focus_handle().is_focused(window))
            && keystroke
                .key_char
                .as_ref()
                .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
    }

    /// What the page adds unless the person leaves it out. Only kinds and
    /// numbers; nothing a host sent.
    fn feedback_details(&self, window: &Window) -> Details {
        let herdr = match (self.terminal.live.connected, self.terminal.core_mode) {
            (false, _) => Herdr::NotConnected,
            (true, false) => Herdr::Connected {
                major: 1,
                protocol: sheprd_client::protocol::endpoint::ENDPOINT_PROTOCOL_GENERATION,
            },
            (true, true) => Herdr::Connected {
                major: 2,
                protocol: sheprd_core_client::hello::GENERATION,
            },
        };
        let viewport = window.viewport_size();
        Details {
            version: window_report::version(),
            build: window_report::build_number(),
            system: feedback::system_version(),
            on_mac: self.on_mac,
            herdr,
            window: (viewport.width.into(), viewport.height.into()),
            compact: self.compact_window_at(window),
            zoom_percent: self.text_scale.shown().percent(),
        }
    }

    pub(super) fn settings_feedback(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity().downgrade();
        let scroll = self.shell.indicators.settings_content.handle().clone();
        let field = self
            .feedback
            .field
            .get_or_insert_with(|| {
                let field = cx.new(|cx| FeedbackField::new(owner, scroll, cx));
                cx.observe(&field, |_, _, cx| cx.notify()).detach();
                field
            })
            .clone();
        let details = (!self.feedback.leave_out_details).then(|| self.feedback_details(window));
        let (issue, written, full) = {
            let field = field.read(cx);
            let text = field.text();
            (
                Rc::new(Issue::compose(text, details.as_ref())),
                !text.trim().is_empty(),
                field.full,
            )
        };
        let mut options = segments(DETAILS);
        for (id, label, leave_out) in [
            ("feedback-details-include", "Include", false),
            ("feedback-details-leave-out", "Leave out", true),
        ] {
            options = options.child(
                segment(
                    id.to_owned(),
                    label,
                    self.feedback.leave_out_details == leave_out,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.feedback.leave_out_details = leave_out;
                    cx.notify();
                }))
                .children(
                    leave_out
                        .then(|| qa_ax::mark(ids::SETTINGS_FEEDBACK_LEAVE_OUT, label))
                        .flatten(),
                ),
            );
        }
        // The strings drawn are the ones the buttons below hold.
        let title = StyledText::new(issue.title.clone());
        let body = StyledText::new(issue.body.clone());
        #[cfg(test)]
        {
            self.feedback.drawn = Some((title.layout().clone(), body.layout().clone()));
        }
        let opened = issue.clone();
        let copied = issue.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(metric::SIDE))
            .child(field)
            .children(full.then(|| notice("feedback-full", FULL)))
            .child(choice_row(DETAILS, Some(DETAILS_NOTE), options))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(metric::INLINE_GAP))
                    .child(group_heading(PREVIEW))
                    .child(
                        div()
                            .id("feedback-preview")
                            .debug_selector(|| "feedback-preview".into())
                            .w_full()
                            .min_w_0()
                            .p(px(metric::INSET))
                            .flex()
                            .flex_col()
                            .gap(px(metric::INLINE_GAP))
                            .border_1()
                            .border_color(rgb(color::RAISED))
                            .rounded(radius::of(radius::CONTROL))
                            .child(div().w_full().font_weight(weight::SEMIBOLD).child(title))
                            .child(div().w_full().child(body)),
                    ),
            )
            .children(issue.is_cut().then(|| notice("feedback-cut", CUT)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(metric::INLINE_GAP))
                    .child(
                        button("feedback-open", OPEN, written)
                            .when(written, |open| {
                                open.on_click(move |event, _, cx| {
                                    // The second tap of a double tap is no second page.
                                    if event.click_count() > 1 {
                                        return;
                                    }
                                    cx.open_url(&opened.url());
                                    qa_ax::count("feedback_open");
                                })
                            })
                            .children(qa_ax::mark(ids::SETTINGS_FEEDBACK_OPEN, OPEN)),
                    )
                    .child(
                        button("feedback-copy", COPY, written)
                            .when(written, |copy| {
                                copy.on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copied.copy_text().to_owned(),
                                    ));
                                })
                            })
                            .children(qa_ax::mark(ids::SETTINGS_FEEDBACK_COPY, COPY)),
                    ),
            )
            .into_any_element()
    }
}

fn notice(id: &'static str, text: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Status)
        .text_color(rgb(color::YELLOW))
        .child(text)
}

#[cfg(test)]
#[path = "feedback_tests.rs"]
mod tests;
