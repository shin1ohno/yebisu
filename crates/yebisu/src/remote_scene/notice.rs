//! What the person has to know or decide: the state of a link that shows no live
//! picture, and questions of the host. Texts of the host are shown as plain
//! text, cut short, and named as the host's.
use super::{RemoteSurface, SurfaceEvent, sent};
use crate::shell::{
    style::{color, metric, radius, shadow, text, weight},
    text_size::TextPoints as _,
};
use gpui::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, SharedString, Styled as _,
    Window, div, prelude::*, px, rgb,
};
use std::collections::VecDeque;
use yebisu_scene_client::{Event, Status, Uplink};
use yebisu_scene_wire::{ClientControl, HostControl};

/// Questions that may wait. More are refused as if the person had said no.
const MAX_QUESTIONS: usize = 4;
/// Characters of one text of the host.
const MAX_TEXT: usize = 400;
const WIDTH: f32 = 420.0;
const RETRY: &str = "Try Again";
const CLOSE: &str = "Close";

/// The host asks, the person answers.
#[derive(Clone, Debug)]
enum Question {
    /// Only https; anything else is never offered.
    OpenUrl {
        url: String,
    },
    ReadClipboard {
        id: u32,
        from: Uplink,
    },
}

#[derive(Debug, Default)]
pub(super) struct Notice {
    questions: VecDeque<Question>,
    /// The host's own words about why it ends, or shows nothing new.
    pub(super) said: Option<String>,
    /// The picture that was in front when it said them.
    pub(super) said_over: Option<(u32, u32)>,
}

impl Notice {
    /// Whether something waits for an answer: the picture then takes no input.
    pub(super) fn asks(&self) -> bool {
        !self.questions.is_empty()
    }

    /// Takes questions off the screen that nobody waits for any more.
    pub(super) fn forget_closed(&mut self) {
        self.questions.retain(|question| match question {
            Question::ReadClipboard { from, .. } => from.is_open(),
            Question::OpenUrl { .. } => true,
        });
    }

    fn ask(&mut self, question: Question) -> Result<(), Question> {
        if self.questions.len() >= MAX_QUESTIONS {
            return Err(question);
        }
        self.questions.push_back(question);
        Ok(())
    }
}

/// Reorders the letters around it: an address could look like another one.
pub(crate) fn reorders(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Takes no place, so nobody sees that it is there.
pub(crate) fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// A text of the host for one line or a short paragraph.
pub(crate) fn shortened(text: &str) -> String {
    let clean = |c: char| {
        if c.is_control() || reorders(c) {
            ' '
        } else {
            c
        }
    };
    let mut short: String = text.chars().take(MAX_TEXT).map(clean).collect();
    if text.chars().nth(MAX_TEXT).is_some() {
        short.push('…');
    }
    short.trim().to_owned()
}

/// Whether a link of the host may be offered at all: the person decides from
/// what the card shows, so all of it has to be seen as it is.
pub(crate) fn is_web(url: &str) -> bool {
    let rest = url.strip_prefix("https://");
    let odd = |c: char| c.is_control() || c.is_whitespace() || reorders(c) || is_unseen(c);
    rest.is_some_and(|rest| !rest.is_empty()) && !url.chars().any(odd)
}

impl RemoteSurface {
    /// Something of the host that is no picture.
    pub(super) fn hear(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if self.gallery_hears(&event.control, cx) {
            return;
        }
        let asked = match event.control {
            HostControl::ScrollEdge { win } => {
                self.scroll_edge(win);
                return;
            }
            HostControl::Error { text } => {
                self.notice.said = Some(shortened(&text)).filter(|text| !text.is_empty());
                self.notice.said_over = self.picture();
                return;
            }
            HostControl::ClipboardWrite { text } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                return;
            }
            HostControl::Notify { title, body, .. } => {
                let words = [shortened(&title), shortened(&body)];
                let words: Vec<_> = words.into_iter().filter(|text| !text.is_empty()).collect();
                cx.emit(SurfaceEvent::Notice(words.join(": ")));
                return;
            }
            HostControl::OpenUrl { url } if is_web(&url) => {
                self.notice.ask(Question::OpenUrl { url })
            }
            HostControl::OpenUrl { .. } => {
                cx.emit(SurfaceEvent::Notice(
                    "The host's window wanted to open a link that is not https.".into(),
                ));
                return;
            }
            HostControl::ClipboardRead { id } => self.notice.ask(Question::ReadClipboard {
                id,
                from: event.from,
            }),
            HostControl::Pick { id, .. } => {
                // It would wait for ever otherwise.
                sent(event.from.send(ClientControl::Picked { id, paths: None }));
                cx.emit(SurfaceEvent::Notice(
                    "The host's window asked for a file. yebisu cannot choose files there yet."
                        .into(),
                ));
                return;
            }
            // Nothing to show for them yet (docs/remote-scene.md).
            _ => return,
        };
        if let Err(question) = asked {
            answer(&question, false, cx);
        }
        self.let_go(cx);
        self.follow_keyboard(window);
    }

    /// Yes or no to the first question.
    pub(super) fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = self.notice.questions.pop_front() {
            answer(&question, yes, cx);
        }
        self.follow_keyboard(window);
        cx.notify();
    }

    /// Return and Escape, while a question has the keyboard.
    pub(super) fn notice_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "enter" => self.answer(true, window, cx),
            "escape" => self.answer(false, window, cx),
            _ => {}
        }
    }

    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = &self.link {
            if self.status.is_connected() {
                // A new client makes the host start its window again.
                link.pause();
                link.resume();
            } else {
                link.retry();
            }
        }
        cx.notify();
    }

    /// The whole sentence about a link without a live picture.
    pub(super) fn trouble(&self) -> Option<(SharedString, bool)> {
        if self.broken {
            return Some(("yebisu could not start the connection.".into(), false));
        }
        if self.screen.is_live() {
            // The link stands, but nothing new comes over it.
            let stopped = self.notice.said.is_some();
            return stopped.then(|| ("The host's window has stopped.".into(), true));
        }
        if self.fit.is_none() {
            return Some(("There is no room for the host's window here.".into(), false));
        }
        let again = matches!(self.status, Status::Waiting { .. } | Status::Failed(_));
        let words = match self.status {
            Status::Online | Status::Stalled { .. } => {
                "Waiting for the host's first picture.".into()
            }
            status => status.to_string(),
        };
        Some((words.into(), again))
    }

    pub(super) fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = if let Some(question) = self.notice.questions.front() {
            question_card(question, cx)
        } else if self.gallery_is_shown() {
            // The gallery says it in its own place.
            return None;
        } else {
            let (words, again) = self.trouble()?;
            self.trouble_card(words, again, cx)
        };
        Some(
            div()
                .id("remote-notice-place")
                .absolute()
                .size_full()
                .pt(px(self.around.safe_area.top + super::chrome::BAR))
                .pb(px(self.around.keyboard.max(self.around.safe_area.bottom)))
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }

    fn trouble_card(&self, words: SharedString, again: bool, cx: &mut Context<Self>) -> AnyElement {
        let said = self.notice.said.as_ref();
        card("remote-notice")
            .child(div().font_weight(weight::SEMIBOLD).child(words))
            .children(said.map(|said| {
                div()
                    .text_color(rgb(color::MUTED))
                    .child(format!("The host says: {said}"))
            }))
            .children(again.then(|| {
                buttons()
                    .child(
                        crate::settings_sheet::button("remote-notice-close", CLOSE, true)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SurfaceEvent::Close))),
                    )
                    .child(
                        crate::settings_sheet::button("remote-retry", RETRY, true)
                            .relative()
                            .on_click(cx.listener(|this, _, _, cx| this.retry(cx)))
                            .children(crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_RETRY, RETRY)),
                    )
            }))
            .into_any_element()
    }
}

fn answer(question: &Question, yes: bool, cx: &mut Context<RemoteSurface>) {
    match question {
        Question::OpenUrl { url } if yes => cx.open_url(url),
        Question::OpenUrl { .. } => {}
        Question::ReadClipboard { id, from } => {
            let text = yes.then(|| cx.read_from_clipboard()?.text());
            // Allowed but empty is an answer too: there is no text.
            let text = text.map(Option::unwrap_or_default);
            sent(from.send(ClientControl::Clipboard { id: *id, text }));
        }
    }
}

fn question_card(question: &Question, cx: &mut Context<RemoteSurface>) -> AnyElement {
    let (words, detail, yes, no) = match question {
        Question::OpenUrl { url } => (
            "The host's window wants to open a link.",
            Some(shortened(url)),
            "Open",
            "Cancel",
        ),
        Question::ReadClipboard { .. } => (
            "A program on the host wants to read this iPad's clipboard.",
            None,
            "Allow Once",
            "Don't Allow",
        ),
    };
    card("remote-question")
        .child(div().font_weight(weight::SEMIBOLD).child(words))
        .children(detail.map(|detail| div().text_color(rgb(color::MUTED)).child(detail)))
        .child(
            buttons()
                .child(
                    crate::settings_sheet::button("remote-answer-no", no, true).on_click(
                        cx.listener(|this, _, window, cx| this.answer(false, window, cx)),
                    ),
                )
                .child(
                    crate::settings_sheet::button("remote-answer-yes", yes, true)
                        .on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx))),
                ),
        )
        .into_any_element()
}

fn card(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .occlude()
        .w(px(WIDTH))
        .max_w_full()
        .mx(px(metric::SIDE))
        .p(px(metric::SIDE))
        .flex()
        .flex_col()
        .gap(px(metric::GAP))
        .rounded(px(radius::SHEET))
        .border_1()
        .border_color(rgb(color::RAISED))
        .bg(rgb(color::SURFACE))
        .shadow(vec![shadow::SHEET.box_shadow()])
        .text_points(text::NAME)
}

fn buttons() -> gpui::Div {
    div().flex().justify_end().gap(px(metric::INLINE_GAP))
}

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;
