//! What the person has to know or decide: the state of a link that shows no live
//! picture, and questions of the host. Texts of the host are shown as plain
//! text, cut short, and named as the host's. How a question is asked and when an
//! answer counts is one rule for all of them (`question.rs`).
#[cfg(feature = "gallery-list")]
pub(crate) use super::address::is_unseen;
pub(crate) use super::address::{Address, reorders};
use super::{RemoteSurface, SurfaceEvent, sent};
use crate::{
    question::Asks,
    shell::{
        style::{color, metric, radius, shadow, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, ClipboardItem, Context, HighlightStyle, IntoElement, KeyDownEvent, ParentElement,
    SharedString, Styled as _, StyledText, Window, div, prelude::*, px, rgb,
};
use std::collections::VecDeque;
use yebisu_scene_client::{Event, Status, Uplink};
use yebisu_scene_wire::{ClientControl, HostControl};

/// Questions that may wait. More are refused as if the person had said no.
const MAX_QUESTIONS: usize = 4;
/// Characters of one text of the host.
const MAX_TEXT: usize = 400;
const WIDTH: f32 = 420.0;
/// A long address scrolls in this height.
const ADDRESS: f32 = 132.0;
const RETRY: &str = "Try Again";
const CLOSE: &str = "Close";

/// The host asks, the person answers.
#[derive(Clone, Debug)]
enum Question {
    OpenUrl(Address),
    ReadClipboard { id: u32, from: Uplink },
}

#[derive(Debug, Default)]
pub(super) struct Notice {
    questions: VecDeque<Question>,
    /// The host's own words about why it ends, or shows nothing new.
    pub(super) said: Option<String>,
    /// The newest picture that had come when it said them.
    pub(super) said_over: Option<(u32, u32)>,
    /// The last words for the app's note that came while a question was there.
    held: Option<String>,
}

impl Notice {
    /// Whether something waits for an answer. It may still wait for a finger to
    /// lift before it comes up.
    pub(super) fn asks(&self) -> bool {
        !self.questions.is_empty()
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.questions.len()
    }

    /// Forgets questions that nobody waits for any more. True when the first one
    /// was among them.
    fn forget_closed(&mut self) -> bool {
        let waits = |question: &Question| match question {
            Question::ReadClipboard { from, .. } => from.is_open(),
            Question::OpenUrl(_) => true,
        };
        let is_gone = self.questions.front().is_some_and(|first| !waits(first));
        self.questions.retain(waits);
        is_gone
    }

    fn ask(&mut self, question: Question) -> Result<(), Question> {
        if self.questions.len() >= MAX_QUESTIONS {
            return Err(question);
        }
        self.questions.push_back(question);
        Ok(())
    }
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

/// A text of the host among yebisu's own notices. yebisu's name of the host comes
/// first, where no text of the host can push it away.
pub(crate) fn said_by(host: &str, words: &str) -> String {
    format!("{host}: {}", shortened(words))
}

impl Asks for RemoteSurface {
    fn gate(&mut self) -> &mut crate::question::Gate {
        &mut self.gate
    }

    /// A sheet of yebisu above the surface has the focus. A note above it has
    /// none, and may carry words of the host.
    fn is_on_top(&self, window: &Window, cx: &Context<Self>) -> bool {
        !self.around.is_noted
            && (self.focus.contains_focused(window, cx)
                || self.focus.is_focused(window)
                || self.gallery_has_focus(window, cx))
    }

    fn fingers_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_next(window, cx);
    }
}

impl RemoteSurface {
    /// Gives the app's note these words, once no question is there that the note
    /// would cover. It shows only the last ones.
    pub(super) fn note(&mut self, words: String, cx: &mut Context<Self>) {
        self.notice.held = Some(words);
        self.release_note(cx);
    }

    /// Nothing is asked any more, here or in the gallery.
    pub(super) fn release_note(&mut self, cx: &mut Context<Self>) {
        if !self.notice.asks()
            && !self.gallery_asks(cx)
            && let Some(words) = self.notice.held.take()
        {
            cx.emit(SurfaceEvent::Notice(words));
        }
    }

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
                self.notice.said_over = self.newest;
                return;
            }
            HostControl::ClipboardWrite { text } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                return;
            }
            HostControl::Notify { title, body, .. } => {
                let words = [shortened(&title), shortened(&body)];
                let words: Vec<_> = words.into_iter().filter(|text| !text.is_empty()).collect();
                let words = said_by(&self.host, &words.join(": "));
                self.note(words, cx);
                return;
            }
            HostControl::OpenUrl { url } => {
                let Some(address) = Address::new(&url) else {
                    let words = format!(
                        "{} wanted to open a link. yebisu opens only https, without a user name \
                         in the address, and only what is short enough to be read.",
                        self.host
                    );
                    self.note(words, cx);
                    return;
                };
                self.notice.ask(Question::OpenUrl(address))
            }
            HostControl::ClipboardRead { id } => self.notice.ask(Question::ReadClipboard {
                id,
                from: event.from,
            }),
            HostControl::Pick { id, .. } => {
                // It would wait for ever otherwise.
                sent(event.from.send(ClientControl::Picked { id, paths: None }));
                let words = format!(
                    "{} asked for a file. yebisu cannot choose files there yet.",
                    self.host
                );
                self.note(words, cx);
                return;
            }
            // Nothing to show for them yet (docs/remote-scene.md).
            _ => return,
        };
        if let Err(question) = asked {
            answer(&question, false, cx);
        }
        self.ask_next(window, cx);
    }

    /// Brings the first question up once no finger is down, and takes one off the
    /// screen that nobody waits for any more. While one is there the picture takes
    /// no input.
    pub(super) fn ask_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notice.forget_closed() {
            self.gate.close();
        }
        if self.notice.asks() && !self.gate.is_open() && self.gate.open() {
            self.let_go(cx);
        }
        self.cover_gallery(self.gate.is_open(), cx);
        self.release_note(cx);
        self.follow_keyboard(window);
    }

    /// The person pressed a button of the question, or a key.
    fn answered(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.gate.close();
        if let Some(question) = self.notice.questions.pop_front() {
            answer(&question, yes, cx);
        }
        self.ask_next(window, cx);
        cx.notify();
    }

    fn press_answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.gate.takes_press(cx.background_executor().now()) {
            self.answered(yes, window, cx);
        }
    }

    /// The keys while a question is there.
    pub(super) fn notice_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gate.is_refused_by(event, cx) {
            self.answered(false, window, cx);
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
        let question = self.notice.questions.front();
        let card = if let Some(question) = question.filter(|_| self.gate.is_open()) {
            self.question_card(question, cx)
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

    fn question_card(&self, question: &Question, cx: &mut Context<Self>) -> AnyElement {
        let host = &self.host;
        let (words, detail, yes, no) = match question {
            Question::OpenUrl(address) => (
                format!("{host} wants to open a link."),
                Some(address_lines(address)),
                "Open",
                "Cancel",
            ),
            Question::ReadClipboard { .. } => (
                format!("A program on {host} wants to read this iPad's clipboard."),
                None,
                "Allow Once",
                "Don't Allow",
            ),
        };
        let is_on = self.gate.is_calm(cx.background_executor().now());
        let button = |id, label, yes| {
            crate::settings_sheet::button(id, label, is_on).on_click(
                cx.listener(move |this, _, window, cx| this.press_answer(yes, window, cx)),
            )
        };
        card("remote-question")
            .child(div().font_weight(weight::SEMIBOLD).child(words))
            .children(detail)
            .child(
                buttons()
                    .child(button("remote-answer-no", no, false).font_weight(weight::SEMIBOLD))
                    .child(button("remote-answer-yes", yes, true)),
            )
            .into_any_element()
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
        Question::OpenUrl(address) if yes => cx.open_url(address.whole()),
        Question::OpenUrl(_) => {}
        Question::ReadClipboard { id, from } => {
            let text = yes.then(|| cx.read_from_clipboard()?.text());
            // Allowed but empty is an answer too: there is no text.
            let text = text.map(Option::unwrap_or_default);
            sent(from.send(ClientControl::Clipboard { id: *id, text }));
        }
    }
}

/// The site for itself, its registered end bright, and below it all that is
/// opened.
fn address_lines(address: &Address) -> AnyElement {
    let bright = HighlightStyle {
        color: Some(rgb(color::TEXT).into()),
        font_weight: Some(weight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let site = StyledText::new(address.site().to_owned())
        .with_highlights([(address.registered(), bright)]);
    div()
        .flex()
        .flex_col()
        .gap(px(metric::INLINE_GAP))
        .text_color(rgb(color::MUTED))
        .child(
            div()
                .id("remote-question-site")
                .debug_selector(|| "remote-question-site".into())
                .child(site),
        )
        .child(
            div()
                .id("remote-question-address")
                .debug_selector(|| "remote-question-address".into())
                .max_h(px(ADDRESS))
                .overflow_y_scroll()
                .text_points(text::SECONDARY)
                .child(address.whole().to_owned()),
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
