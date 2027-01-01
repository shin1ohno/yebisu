//! What the person has to know or decide: the state of a link that shows no live
//! picture, and questions of the host. Texts of the host are shown as plain
//! text, cut short, and named as the host's. How a question is asked and when an
//! answer counts is one rule for all of them (`question.rs`).
pub(crate) use super::address::Address;
use super::{
    RemoteSurface, SurfaceEvent, files,
    letters::{MARK, marked},
    sent,
    viewer::{Part, is_place},
};
use crate::{
    question::Asks,
    shell::{
        scroll_indicator::ScrollIndicator,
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
use yebisu_scene_wire::{ClientControl, HostControl, Pick};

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
pub(super) enum Question {
    OpenUrl {
        address: Address,
        /// The person pressed something for it, and the host chose where it leads.
        is_wanted: bool,
    },
    ReadClipboard {
        id: u32,
        from: Uplink,
    },
    /// A file, or a folder; with `reveal` the folder that it lies in.
    ShowPlace {
        path: String,
        reveal: bool,
    },
    /// A sheet asks this one (`files.rs`), after a card if it comes again.
    Pick {
        id: u32,
        pick: Pick,
        from: Uplink,
    },
}

#[derive(Debug, Default)]
pub(super) struct Notice {
    questions: VecDeque<Question>,
    /// The host's own words about why it ends, or shows nothing new.
    pub(super) said: Option<String>,
    /// The newest picture that had come when it said them.
    pub(super) said_over: Option<(u32, u32)>,
    /// The last words for the app's note that came while a question was there.
    held: Option<SurfaceEvent>,
    /// The sheet for files was answered, and the person has pressed nothing in the
    /// host's window since. The sheet covers the way out of the window, so it does
    /// not come up again by itself: a host could always have another question.
    pub(super) is_pick_answered: bool,
    /// Of a long address.
    address: ScrollIndicator,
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

    /// The first question is answered.
    pub(super) fn take_first(&mut self) -> Option<Question> {
        self.questions.pop_front()
    }

    /// Forgets questions that nobody waits for any more. True when the first one
    /// was among them.
    ///
    /// A host asks for files again on every link until it is answered. So such a
    /// question outlives its link, until the next one shows that it does not come
    /// again (`is_live`).
    fn forget_closed(&mut self, is_live: bool) -> bool {
        let waits = |question: &Question| match question {
            Question::ReadClipboard { from, .. } => from.is_open(),
            Question::Pick { from, .. } => from.is_open() || !is_live,
            Question::OpenUrl { .. } | Question::ShowPlace { .. } => true,
        };
        let is_gone = self.questions.front().is_some_and(|first| !waits(first));
        self.questions.retain(waits);
        is_gone
    }

    /// Whether this is asked already.
    fn has_pick(&self, new: u32, over: &Uplink) -> bool {
        let is_it = |question: &Question| match question {
            Question::Pick { id, from, .. } => *id == new && from.connection() == over.connection(),
            _ => false,
        };
        self.questions.iter().any(is_it)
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
    let start: String = text.chars().take(MAX_TEXT).collect();
    let mut short = marked(&start).replace(MARK, " ");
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
        self.notice.held = Some(SurfaceEvent::Notice(words));
        self.release_note(cx);
    }

    /// Nothing is asked any more, here or in the gallery.
    pub(super) fn release_note(&mut self, cx: &mut Context<Self>) {
        if !self.notice.asks()
            && !self.gallery_asks(cx)
            && let Some(note) = self.notice.held.take()
        {
            cx.emit(note);
        }
    }

    /// A question that waits already, asked again over another connection.
    pub(super) fn hear_again(&mut self, event: &Event, cx: &mut Context<Self>) {
        let HostControl::Pick { id, pick } = &event.control else {
            return;
        };
        for (at, question) in self.notice.questions.iter_mut().enumerate() {
            if let Question::Pick {
                id: known,
                pick: same,
                from,
            } = question
                && *known == *id
                && *same == *pick
                && !from.is_open()
            {
                *from = event.from.clone();
                if at == 0 {
                    self.follow_files(*id, &event.from, cx);
                }
                return;
            }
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
                let is_of_now = event.from.connection() == self.screen.connection();
                if self.status.is_connected() && !is_of_now {
                    // Said over a link that has ended, and the next one stands.
                    return;
                }
                self.notice.said = Some(shortened(&text)).filter(|text| !text.is_empty());
                self.notice.said_over = self.newest;
                return;
            }
            HostControl::Content {
                id,
                offset,
                total,
                data,
                error,
            } => {
                let (data, error) = (&data, &error);
                let part = Part {
                    offset,
                    total,
                    data,
                    error,
                };
                self.hear_content(id, &part, window, cx);
                return;
            }
            HostControl::ClipboardFile { path, .. } => {
                self.take_clip(path, event.from, cx);
                return;
            }
            HostControl::ClipboardWrite { text } => {
                self.forget_clip();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                return;
            }
            HostControl::Sound { name } => {
                self.hear_sound(name, event.from, cx);
                return;
            }
            HostControl::SoundEnd { name } => {
                self.end_sound(&name, cx);
                return;
            }
            HostControl::Badge { text } => {
                self.hear_badge(&text, &event.from, cx);
                return;
            }
            HostControl::NotifyEnd { tag } => {
                let is_it = |note: &mut SurfaceEvent| matches!(note, SurfaceEvent::Notify { tag: held, .. } if *held == tag);
                if self.notice.held.take_if(is_it).is_none() {
                    cx.emit(SurfaceEvent::NotifyEnd(tag));
                }
                return;
            }
            HostControl::Notify { tag, title, body } => {
                let words = [shortened(&title), shortened(&body)];
                let words: Vec<_> = words.into_iter().filter(|text| !text.is_empty()).collect();
                let words = said_by(&self.host, &words.join(": "));
                self.notice.held = Some(SurfaceEvent::Notify { words, tag });
                self.release_note(cx);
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
                self.notice.ask(Question::OpenUrl {
                    address,
                    is_wanted: false,
                })
            }
            HostControl::OpenFile { path, reveal } => {
                if !is_place(&path) {
                    let words = format!("{} wanted to show a file without a place.", self.host);
                    self.note(words, cx);
                    return;
                }
                self.notice.ask(Question::ShowPlace { path, reveal })
            }
            HostControl::ClipboardRead { id } => self.notice.ask(Question::ReadClipboard {
                id,
                from: event.from,
            }),
            HostControl::Pick { id, pick } => {
                if self.notice.has_pick(id, &event.from) {
                    return;
                }
                let from = event.from;
                self.notice.ask(Question::Pick { id, pick, from })
            }
            HostControl::Folder { id, page } => {
                self.hear_folder(id, page, cx);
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
        if self.notice.forget_closed(self.screen.is_live()) {
            self.gate.close();
            if !self.files_are_looked_at() {
                self.close_files(window, cx);
            }
        }
        // Nothing takes the person away from what they look at.
        let can_ask = self.notice.asks() && !self.looks();
        if can_ask && !self.gate.is_open() && self.gate.open() {
            self.let_go(cx);
            self.notice.address = ScrollIndicator::default();
            if !self.notice.is_pick_answered {
                self.show_pick(window, cx);
            }
        }
        self.cover_gallery(self.gate.is_open(), cx);
        self.release_note(cx);
        self.follow_keyboard(window);
    }

    /// The sheet of the first question, if that asks for files.
    fn show_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Question::Pick { id, pick, from }) = self.notice.questions.front() {
            let (id, pick, from) = (*id, pick.clone(), from.clone());
            self.choose_files(id, pick, from, window, cx);
        }
    }

    /// The person wants to open an address that the host gave. It is a question
    /// like every other link of the host.
    #[cfg(feature = "gallery-list")]
    pub(super) fn ask_to_open(
        &mut self,
        address: Address,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = Question::OpenUrl {
            address,
            is_wanted: true,
        };
        // Where so many wait, one of them is on the screen.
        if self.notice.ask(question).is_ok() {
            self.ask_next(window, cx);
        }
    }

    /// The person pressed a button of the question, or a key.
    fn answered(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if yes && matches!(self.notice.questions.front(), Some(Question::Pick { .. })) {
            // The sheet answers it. Until then it is the question that is asked.
            self.show_pick(window, cx);
            return;
        }
        self.gate.close();
        match self.notice.take_first() {
            Some(Question::ShowPlace { path, reveal }) if yes => {
                self.show_place(&path, reveal, window, cx);
            }
            Some(question) => answer(&question, yes, cx),
            None => {}
        }
        self.ask_next(window, cx);
        cx.notify();
    }

    fn press_answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.gate.takes_press(cx) {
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
        let is_live = self.screen.is_live();
        if !is_live && self.fit.is_none() {
            return Some(("There is no room for the host's window here.".into(), false));
        }
        if self.notice.said.is_some() && (is_live || self.status.is_connected()) {
            // The link stands, but nothing new comes over it, whether the host took
            // the window away first or not. It does not dial by itself then.
            return Some(("The host's window has stopped.".into(), true));
        }
        if is_live {
            return None;
        }
        let again = matches!(self.status, Status::Waiting { .. } | Status::Failed(_));
        let is_memory = self.screen.windows().is_empty() && !self.screen.layers().is_empty();
        let words = match self.status {
            Status::Online | Status::Stalled { .. } if is_memory => {
                "The host has no window now. This is its last picture.".into()
            }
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
            self.question_card(question, cx)?
        } else if self.sheet_is_shown() {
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

    fn question_card(&self, question: &Question, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = &self.host;
        let (words, detail, yes, no) = match question {
            Question::Pick { .. } if self.files_are_shown() => return None,
            Question::Pick { .. } => (
                format!("{host} asks for files again."),
                None,
                "Choose…",
                "Cancel",
            ),
            Question::ShowPlace { path, reveal } => {
                let is_folder = *reveal || path.ends_with('/');
                let what = if is_folder { "a folder" } else { "a file" };
                (
                    format!("{host} wants to show {what}."),
                    Some(place_lines(path)),
                    "Show",
                    "Cancel",
                )
            }
            Question::OpenUrl { address, is_wanted } => (
                if *is_wanted {
                    format!("Open this address? It comes from {host}.")
                } else {
                    format!("{host} wants to open a link.")
                },
                Some(address_lines(address, &self.notice.address)),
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
        let is_on = self.gate.is_calm(cx);
        let button = |id, label, yes| {
            crate::settings_sheet::button(id, label, is_on).on_click(
                cx.listener(move |this, _, window, cx| this.press_answer(yes, window, cx)),
            )
        };
        let card = card("remote-question")
            .child(div().font_weight(weight::SEMIBOLD).child(words))
            .children(detail)
            .child(
                buttons()
                    .child(button("remote-answer-no", no, false).font_weight(weight::SEMIBOLD))
                    .child(button("remote-answer-yes", yes, true)),
            );
        Some(card.into_any_element())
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
        Question::OpenUrl { address, .. } if yes => cx.open_url(address.whole()),
        Question::OpenUrl { .. } | Question::ShowPlace { .. } => {}
        Question::Pick { id, from, .. } => {
            // Only its sheet says yes.
            sent(from.send(ClientControl::Picked {
                id: *id,
                paths: None,
            }));
        }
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
fn address_lines(address: &Address, scroll: &ScrollIndicator) -> AnyElement {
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
                .track_scroll(scroll.handle())
                .text_points(text::SECONDARY)
                .child(address.whole().to_owned())
                // It is there from the start, so nobody takes a part for the whole.
                .child(scroll.thumb_kept(true)),
        )
        .into_any_element()
}

/// The name of a file or folder, and below it where it is.
fn place_lines(path: &str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(metric::INLINE_GAP))
        .child(
            div()
                .id("remote-question-name")
                .debug_selector(|| "remote-question-name".into())
                .line_clamp(3)
                .child(files::read(files::last(path))),
        )
        .child(
            div()
                .text_color(rgb(color::MUTED))
                .text_points(text::SECONDARY)
                .child(files::short_path(path)),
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
