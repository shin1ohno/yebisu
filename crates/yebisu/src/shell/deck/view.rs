//! The open deck's frame (docs/answer-deck-screen.md, section 2): header,
//! what only a line tells of, the evidence with the decision beside or below
//! it, and the footer. Places are the same on every card, so a hand can stay
//! where it is.
use super::{tap::Tap, words};
use crate::{
    app::Smoke,
    ask::{
        deck::{Item, Standing},
        now_ms,
    },
    layout::ControlsClearance,
    qa_ax::ids,
    shell::{
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, ElementId, MouseButton, Role, Stateful, Window, div, prelude::*, px,
    rgb,
};

const HEADER: f32 = 52.;
const FOOTER: f32 = 44.;
/// Two lines of a note.
const NOTE: f32 = 52.;
/// A filled button there, with the footer's edges around it.
const FOOTER_BUTTON: f32 = 36.;
/// The header says when a question goes back to its terminal this long
/// before.
const HOLD_SOON_MS: u64 = 5 * 60_000;

/// How the window is divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    /// The decision is a column on the right.
    Wide,
    /// It is a panel below, the recommendation beside the choices.
    Stacked,
    /// It is a panel below, one thing under the other.
    Narrow,
}

impl Class {
    pub(super) fn of(width: f32, height: f32) -> Self {
        if width >= 1100. && height >= 600. {
            Self::Wide
        } else if width >= 560. {
            Self::Stacked
        } else {
            Self::Narrow
        }
    }

    pub(super) fn word(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Stacked => "stacked",
            Self::Narrow => "narrow",
        }
    }
}

/// The part of the window the deck uses, and how.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub(super) class: Class,
    pub(super) width: f32,
    /// Between the header and the footer.
    pub(super) body: f32,
}

impl Smoke {
    /// The open deck over the whole window, or `None` while it is closed.
    pub(crate) fn render_answer_deck(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.shell.deck.visit.as_ref()?;
        if self.deck_may_leave() {
            cx.defer_in(window, |this, window, cx| this.go_on_leaving(window, cx));
        }
        // A sheet that was above the deck gave the keys to the terminal.
        self.sync_deck_field(window, cx);
        let item = self.shell.deck.deck.current().cloned();
        self.sync_deck_rows(item.as_ref());
        let visit = self.shell.deck.visit.as_ref()?;
        let focus = visit.focus.clone();
        // Left, top, width and height that no bar or keyboard covers.
        let (left, top, width, height) = self.palette_usable_viewport(window);
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        let width = self.shell.deck.qa.width().unwrap_or(width);
        let class = Class::of(width, f32::from(window.viewport_size().height));
        let frame = Frame {
            class,
            width,
            body: (height - HEADER - FOOTER).max(0.),
        };
        let clearance = self.platform_window_controls(window).clearance();
        let body = match &item {
            _ if self.deck_is_leaving() => self.deck_opening(),
            Some(item) => self.deck_card(item, frame, cx),
            None => self.deck_end(cx),
        };
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.report_answer_deck(class);
        let panel = div()
            .id("answer-deck")
            .debug_selector(|| "answer-deck".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .child(self.deck_header(item.as_ref(), class, clearance, cx))
            .child(body)
            .child(self.deck_footer(cx))
            .child(self.watch_deck_paint(cx));
        Some(
            div()
                .id("answer-deck-overlay")
                .debug_selector(|| "answer-deck-overlay".into())
                .role(Role::Dialog)
                .aria_label(words::text("answer-deck-title"))
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgb(color::BACKGROUND))
                .text_color(rgb(color::TEXT))
                .track_focus(&focus)
                .capture_key_down(cx.listener(Self::note_deck_key))
                .on_key_down(cx.listener(Self::deck_key))
                .on_key_up(cx.listener(Self::deck_key_up))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }

    fn deck_header(
        &self,
        item: Option<&Item>,
        class: Class,
        clearance: ControlsClearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let deck = &self.shell.deck.deck;
        let (place, count) = deck.position();
        let position = item.map(|_| {
            crate::i18n::text_with(
                "answer-deck-position",
                &[("at", place.into()), ("count", count.into())],
            )
        });
        let leading = if clearance.rail_top > 0. {
            clearance.header_leading
        } else {
            metric::SMALL_INSET
        };
        let several = deck.waiting() > 1;
        div()
            .id("answer-deck-header")
            .h(px(HEADER))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .pl(px(leading))
            .pr(px(clearance.tab_row_trailing.max(metric::SMALL_INSET)))
            .bg(rgb(color::SURFACE))
            .border_b_1()
            .border_color(rgb(color::RAISED))
            .child(
                button(
                    "answer-deck-close",
                    words::text("answer-deck-close"),
                    Look::Plain,
                )
                .child(self.deck_tap(Tap::Close, cx))
                .children(crate::qa_ax::mark(ids::DECK_CLOSE, "Close")),
            )
            .children(position.map(|position| {
                div()
                    .id("answer-deck-position")
                    .debug_selector(|| "answer-deck-position".into())
                    .flex_none()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(position)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(color::MUTED))
                    // There is no room for it in a narrow window: it stands
                    // above the question there.
                    .children(
                        item.filter(|_| class != Class::Narrow)
                            .map(|item| self.deck_who(item)),
                    ),
            )
            .children(
                item.and_then(hold_left)
                    .map(|left| div().flex_none().text_color(rgb(color::YELLOW)).child(left)),
            )
            .when(several, |header| {
                header
                    .child(
                        button("answer-deck-back", "‹".into(), Look::Plain)
                            .child(self.deck_tap(Tap::Back, cx))
                            .children(crate::qa_ax::mark(ids::DECK_PREVIOUS, "Back")),
                    )
                    .child(
                        button(
                            "answer-deck-later",
                            format!("{} ›", words::text("answer-deck-later")),
                            Look::Plain,
                        )
                        .child(self.deck_tap(Tap::Later, cx))
                        .children(crate::qa_ax::mark(ids::DECK_LATER, "Later")),
                    )
            })
            .into_any_element()
    }

    /// The same for a narrow window: the host first, for the line may be cut
    /// and the same folder can wait on two hosts.
    pub(super) fn deck_where(&self, item: &Item) -> String {
        let host = self.setup.host_name(item.host()).display().to_owned();
        let card = item.card();
        let project = card.map_or("", |card| card.project_name()).to_owned();
        let agent = card.map_or_else(String::new, |card| card.agent.clone());
        let age = words::age(now_ms().saturating_sub(item.since_ms));
        let parts = [host, project, agent, age].into_iter();
        let parts = parts.filter(|part| !part.trim().is_empty());
        parts.collect::<Vec<_>>().join(" · ")
    }

    /// Project, host, agent and since when, always in sight.
    fn deck_who(&self, item: &Item) -> String {
        let host = self.setup.host_name(item.host()).display().to_owned();
        let mut line = Vec::new();
        if let Some(card) = item.card() {
            line.push(card.project_name().to_owned());
            line.push(host);
            line.push(format!("{} {}", card.agent, card.agent_version));
            line.push(card.session_name.clone());
        } else {
            line.push(host);
            if let Some((session, terminal)) = item.terminal() {
                line.push(format!("{session} {terminal}"));
            }
        }
        line.push(words::age(now_ms().saturating_sub(item.since_ms)));
        line.retain(|part| !part.trim().is_empty());
        line.join(" · ")
    }

    /// The oldest answer that had no effect, until the owner has read it. It
    /// stands with the evidence, so the buttons never move for it, and it is
    /// of one height whatever it says.
    pub(super) fn deck_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notes = self.shell.deck.deck.record().notes();
        let note = notes.first()?;
        let more = notes.len() - 1;
        let host = self.setup.host_name(&note.host).display().to_owned();
        Some(
            div()
                .id("answer-deck-notes")
                .debug_selector(|| "answer-deck-notes".into())
                .flex_none()
                .h(px(NOTE))
                .w_full()
                .flex()
                .items_center()
                .gap(px(metric::GAP))
                .px(px(metric::SIDE))
                .bg(rgb(color::RAISED))
                .border_b_1()
                .border_color(rgb(color::YELLOW))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .child(words::note(note, &host)),
                )
                .children((more > 0).then(|| {
                    div()
                        .id("answer-deck-notes-more")
                        .debug_selector(|| "answer-deck-notes-more".into())
                        .flex_none()
                        .text_color(rgb(color::MUTED))
                        .child(words::count("answer-deck-notes-more", more))
                }))
                .child(
                    button(
                        "answer-deck-notes-clear",
                        words::text("answer-deck-notes-clear"),
                        Look::Plain,
                    )
                    .child(self.deck_tap(Tap::NoteRead(note.clone()), cx))
                    .children(crate::qa_ax::mark(ids::DECK_NOTE, "OK")),
                )
                .into_any_element(),
        )
    }

    fn deck_card(&mut self, item: &Item, frame: Frame, cx: &mut Context<Self>) -> AnyElement {
        let evidence = self.deck_evidence(item, frame.class, cx);
        let decision = self.deck_decision(item, frame, cx);
        div()
            .id("answer-deck-card")
            .debug_selector(|| "answer-deck-card".into())
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .map(|card| match frame.class {
                Class::Wide => card.flex_row(),
                Class::Stacked | Class::Narrow => card.flex_col(),
            })
            .child(evidence)
            .child(decision)
            .children(crate::qa_ax::mark(ids::DECK_CARD, "Question"))
            .into_any_element()
    }

    fn deck_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let deck = &self.shell.deck.deck;
        let (held, sending) = (deck.last_held(), deck.on_the_way());
        let undo = held.map(|(label, project)| {
            crate::i18n::text_with(
                "answer-deck-held",
                &[("choice", label.into()), ("project", project.into())],
            )
        });
        let problems = deck.tally().problems;
        let gaps = self.deck_gaps().len();
        let keys = self.hardware_keyboard_attached()
            && deck
                .front()
                .is_some_and(|front| front.standing == Standing::Live);
        div()
            .id("answer-deck-footer")
            .h(px(FOOTER))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .px(px(metric::SMALL_INSET))
            .bg(rgb(color::SURFACE))
            .border_t_1()
            .border_color(rgb(color::RAISED))
            .children(undo.map(|sent| {
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    .child(
                        button(
                            "answer-deck-undo",
                            words::text("answer-deck-undo"),
                            Look::Main,
                        )
                        .h(px(FOOTER_BUTTON))
                        .child(tall(self.deck_tap(Tap::Undo, cx)))
                        .children(crate::qa_ax::mark(ids::DECK_UNDO, "Undo")),
                    )
                    .child(div().min_w_0().truncate().child(sent))
            }))
            .child(
                div()
                    .id("answer-deck-counts")
                    .debug_selector(|| "answer-deck-counts".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(color::MUTED))
                    .child(words::counts(sending, problems)),
            )
            .when(gaps > 0, |footer| {
                footer.child(
                    button(
                        "answer-deck-gaps",
                        words::count("answer-deck-gaps", gaps),
                        Look::Warn,
                    )
                    .child(self.deck_tap(Tap::Gaps, cx))
                    .children(crate::qa_ax::mark(ids::DECK_GAPS, "Not seen")),
                )
            })
            .when(keys, |footer| {
                footer.child(
                    div()
                        .flex_none()
                        .text_points(text::SMALL)
                        .text_color(rgb(color::MUTED))
                        .child(words::text(if deck.draft().typing.is_some() {
                            "answer-deck-keys-typing"
                        } else {
                            "answer-deck-keys"
                        })),
                )
            })
            .into_any_element()
    }
}

/// `tap` for a button of the footer, as high as the footer is.
fn tall(tap: AnyElement) -> AnyElement {
    let beyond = px((FOOTER_BUTTON - FOOTER) / 2.);
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(beyond)
        .bottom(beyond)
        .child(tap)
        .into_any_element()
}

/// When the host gives the question back to the terminal, if that is soon.
fn hold_left(item: &Item) -> Option<String> {
    let until = item.card()?.hold_until_ms?;
    let left = until.saturating_sub(now_ms());
    (left <= HOLD_SOON_MS).then(|| {
        let minutes = usize::try_from(left.div_ceil(60_000)).unwrap_or_default();
        words::count("answer-deck-hold-left", minutes)
    })
}

/// How a button looks: what it lets happen, not how it is recommended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// Text alone.
    Plain,
    Quiet,
    Main,
    /// The second of two steps.
    Confirm,
    /// Text alone that says what is missing.
    Warn,
}

pub(super) fn button(id: &'static str, label: String, look: Look) -> Stateful<Div> {
    button_as(id.into(), id, label, look, None)
}

/// Lines a button's words have.
pub(super) const LABEL_LINES: usize = 2;

/// `button` with an identity of its own; tests find it by `selector`. `over`
/// lies over its words (`sight.rs`).
pub(super) fn button_as(
    id: ElementId,
    selector: &'static str,
    label: String,
    look: Look,
    over: Option<AnyElement>,
) -> Stateful<Div> {
    let (fill, ink, edge) = match look {
        Look::Plain => (None, color::ACCENT, None),
        Look::Quiet => (Some(color::RAISED), color::TEXT, Some(color::SEPARATOR)),
        Look::Main => (Some(color::ACCENT), color::BACKGROUND, None),
        Look::Confirm => (Some(color::YELLOW), color::BACKGROUND, None),
        Look::Warn => (None, color::YELLOW, None),
    };
    div()
        .id(id)
        .debug_selector(move || selector.to_owned())
        .role(Role::Button)
        .aria_label(label.clone())
        .relative()
        .flex_none()
        .h(px(metric::TOUCH))
        .px(px(metric::INSET))
        .flex()
        .items_center()
        .rounded(px(radius::CONTROL))
        .text_color(rgb(ink))
        .when_some(fill, |button, fill| button.bg(rgb(fill)))
        .when_some(edge, |button, edge| {
            button.border_1().border_color(rgb(edge))
        })
        .child(
            div()
                .relative()
                .min_w_0()
                .line_clamp(LABEL_LINES)
                .text_ellipsis()
                .child(label)
                .children(over),
        )
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
