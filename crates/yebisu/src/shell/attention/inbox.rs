//! Where the cards stand: at the top of the sidebar, over the terminal, or
//! one at a time under it.
use super::{
    AgentIdentity, CardOf, Phase, Waiting,
    fitting::{Below, Room},
    view,
};
use crate::{
    app::Smoke,
    core::ask::Sent,
    layout::SIDEBAR_WIDTH,
    shell::{
        design::{self, Card, Design, Inbox, OnScreen, QuestionForm},
        key_band::bar::Placement,
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    rgb,
};
use std::time::Instant;

/// The widest card over the terminal column.
const CARD_WIDTH: f32 = 720.;
/// Two columns need this much each.
const COLUMN_WIDTH: f32 = 400.;
/// Lines of the question the docked card keeps room for when it shows all.
const DOCK_LINES: usize = 4;
/// The room at each side of the docked card for the count and "Later", and
/// the width of the column from which on there is such room.
const SIDE: f32 = 104.;
const DOCK_SIDES: f32 = 640.;
/// The least of the terminal that a dock leaves above the keyboard: a line
/// to write in, and what it answers.
const TERMINAL: f32 = 160.;

impl Smoke {
    /// Opens and closes the inbox over the terminal before a frame is built.
    /// While it covers the terminal nothing types there.
    pub(crate) fn sync_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let design = design::current();
        let now = Instant::now();
        let covered = self.shell.attention.covers.clone();
        let here = self.terminal_now();
        // Another tab, agent or host was opened: that is what to look at.
        if covered.as_ref().is_some_and(|before| *before != here) {
            self.shell.attention.dismiss();
        }
        let asked = self.shell.attention.is_asked_for();
        if design.inbox != Inbox::Main && !asked && covered.is_none() {
            return;
        }
        let any = !self.attention_cards().is_empty();
        let wants = asked || (design.inbox == Inbox::Main && !self.shell.attention.is_dismissed());
        let busy = covered.is_none() && !asked && self.shell.attention.is_typing(now);
        if busy && wants && any {
            self.wake_attention(super::state::TYPING, cx);
        }
        let covers = any && wants && !busy && self.terminal.open && !self.input_modal();
        if !any && asked {
            self.shell.attention.dismiss();
        }
        if covers == covered.is_some() {
            return;
        }
        self.shell.attention.covers = covers.then_some(here);
        if covers {
            self.close_compact_panel();
            self.take_terminal_input();
            window.blur(cx);
            window.dismiss_virtual_keyboard();
        } else {
            // The next frame gives the keys back (`restore_pending_terminal_keys`).
            self.terminal.restore_keys = true;
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
        window.notify_text_input_changed(&self.terminal_focus);
    }

    /// Whether cards cover the terminal, so that it takes no keys.
    pub(crate) fn inbox_covers_terminal(&self) -> bool {
        self.shell.attention.covers.is_some()
    }

    /// The terminal on the screen: which host was chosen, and its pane.
    fn terminal_now(&self) -> (u64, Option<String>) {
        let pane = crate::board::snapshot(&self.terminal.live)
            .and_then(|snapshot| snapshot.focused_pane_id.clone());
        (self.board.selection, pane)
    }

    /// Shows who waits: the cards at the top of the sidebar when they are
    /// there, else over the terminal.
    pub(super) fn open_waiting_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.attention.finger_up();
        let sidebar = !self.compact_window_at(window) && !self.chrome_state().sidebar_hidden;
        if design::current().inbox == Inbox::Sidebar && sidebar {
            let top = gpui::Point::default();
            self.shell.rename.sidebar_scroll.set_offset(top);
        } else {
            self.shell.attention.ask_for_list();
        }
        cx.notify();
    }

    /// Whether the cards stand at the top of the sidebar list, so that its
    /// rows leave the waiting agents out.
    pub(crate) fn sidebar_has_cards(&self) -> bool {
        let design = design::current();
        design.inbox == Inbox::Sidebar && !self.inbox_covers_terminal()
    }

    /// The cards at the top of the sidebar list.
    pub(crate) fn render_waiting_cards(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.sidebar_has_cards() {
            return None;
        }
        let cards = self.listed_cards();
        let count = open(&cards);
        let cards = self.share(cards);
        let cards = self.draw_cards(&cards, SIDEBAR_WIDTH - 2. * metric::INLINE_GAP, cx);
        if cards.is_empty() {
            return None;
        }
        let heading = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(metric::HEADING_ROW))
            .px(px(metric::SIDE - metric::INLINE_GAP))
            .text_points(text::SMALL)
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(color::YELLOW))
            .debug_selector(|| "attention-heading".into())
            .child(format!("WAITING FOR YOU · {count}"));
        Some(
            div()
                .id("attention-cards")
                .relative()
                .flex()
                .flex_none()
                .flex_col()
                .w_full()
                .px(px(metric::INLINE_GAP))
                .pb(px(metric::INLINE_GAP))
                .child(heading)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(metric::INLINE_GAP))
                        .children(cards),
                )
                .child(view::finger_layer(cx))
                .into_any_element(),
        )
    }

    fn listed_cards(&mut self) -> Vec<CardOf> {
        let hides = design::current().on_screen == OnScreen::Hide;
        let mut cards = self.attention_cards();
        cards.retain(|card| !hides || !self.shows_agent(card.id()));
        cards
    }

    /// The cards over the terminal column of `width` points.
    pub(crate) fn render_waiting_inbox(
        &mut self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.inbox_covers_terminal() {
            return None;
        }
        // The terminal is covered, so its agent has no other place here.
        let cards = self.attention_cards();
        let count = open(&cards);
        let cards = self.share(cards);
        let gap = metric::INLINE_GAP;
        let two = design::current().two_columns && width >= 2. * COLUMN_WIDTH + 3. * gap;
        let columns = if two { 2. } else { 1. };
        let list = (width - 2. * gap).min(CARD_WIDTH * if two { 1.5 } else { 1. });
        let card = (list - gap * (columns - 1.)) / columns;
        let cards = self.draw_cards(&cards, card, cx);
        let close = div()
            .id("attention-close")
            .debug_selector(|| "attention-close".into())
            .role(Role::Button)
            .aria_label("Show terminal")
            .h(px(metric::TOUCH))
            .px(px(metric::INSET))
            .flex()
            .flex_none()
            .items_center()
            .text_points(text::NAME)
            .text_color(rgb(color::ACCENT))
            .child("Show terminal")
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.attention.dismiss();
                cx.notify();
            }));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .w(px(list))
            .pt(px(metric::TIGHT_GAP))
            .child(
                div()
                    .px(px(metric::INSET))
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .text_color(rgb(color::YELLOW))
                    .debug_selector(|| "attention-heading".into())
                    .child(format!("{count} waiting for you")),
            )
            .child(close);
        Some(
            div()
                .id("attention-inbox")
                .debug_selector(|| "attention-inbox".into())
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .bg(rgb(color::BACKGROUND))
                .child(head)
                .child(
                    div()
                        .id("attention-inbox-list")
                        .debug_selector(|| "attention-inbox-list".into())
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_none()
                                .flex_wrap()
                                .items_start()
                                .gap(px(gap))
                                .w(px(list))
                                .pt(px(metric::TIGHT_GAP))
                                .pb(px(metric::GAP))
                                .children(cards)
                                .child(view::finger_layer(cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Whether over the software keyboard `more` has room beside a terminal
    /// that can be read and, when one of `waiting` has a question for it, a
    /// dock of one line.
    pub(crate) fn dock_spares(&self, room: f32, more: f32, waiting: &[Waiting]) -> bool {
        if self.shell.fit.keyboard_placement == Placement::Hidden {
            return true;
        }
        // An agent that wants words has the keyboard, and no dock under it.
        let writes = |to: &Waiting| to.wants_keys() && self.shows_agent(&to.line.row.identity);
        let docks = !waiting.is_empty() && !waiting.iter().any(writes);
        let dock = if docks {
            folded_height(&design::current())
        } else {
            0.
        };
        room - more - dock >= TERMINAL
    }

    /// Whether this question was answered in the terminal above the dock: it
    /// is gone from the screen, as the host's next list of agents will say.
    /// Scrolled back, the terminal shows old lines and tells nothing of it.
    fn is_answered_above(&mut self, card: &CardOf) -> bool {
        let read = card.to.ask.as_ref();
        read.is_some_and(|ask| !ask.choices.is_empty())
            && self.shows_agent(card.id())
            && self
                .pad_reads()
                .is_some_and(|(_, above, scrolled)| !scrolled && !above.asks)
    }

    /// Whether a terminal on the screen shows lines above its last ones.
    /// Another height would take it back to the bottom.
    pub(crate) fn reads_back(&self) -> bool {
        let surface = self.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| {
            let mut panes = surface.panes.iter();
            panes.any(|pane| pane.scroll.is_some_and(|at| at.offset_from_bottom > 0))
        })
    }

    /// Whether the shown agent asks more than its terminal shows beside the
    /// dock. The dock would hide what it asks about: then it goes until that
    /// agent waits no more, or the question would be whole again and the dock
    /// come back, without an end.
    fn fills_terminal(
        &mut self,
        cards: &[CardOf],
        above: Option<&AgentIdentity>,
        (width, room): (f32, f32),
        up: bool,
    ) -> bool {
        let design = design::current();
        let before = self.shell.attention.too_long.take();
        if up {
            return false;
        }
        let asks = self
            .shell
            .attention
            .still
            .iter()
            .filter(|to| unanswered(to));
        let mut asks = asks.filter(|to| {
            let id = &to.line.row.identity;
            (above == Some(id) || cards.iter().any(|card| card.id() == id)) && self.shows_agent(id)
        });
        let Some((id, ask)) = asks
            .next()
            .and_then(|to| Some((to.line.row.identity.clone(), to.ask.as_ref()?)))
        else {
            return false;
        };
        let sides = width >= DOCK_SIDES;
        let beside = if sides {
            2. * (SIDE + metric::INLINE_GAP)
        } else {
            0.
        };
        let card = (width - 2. * metric::INLINE_GAP - beside).min(CARD_WIDTH);
        let left = (room - dock_height(&design, card, sides)) / self.terminal.geometry.cell_height;
        // At least a rule above it and a line of keys below it.
        let rows = ask.question().len() + ask.choices.len() + 2;
        let fills = before.as_ref() == Some(&id)
            || ask.outgrows()
            || !ask.choices.is_empty() && rows as f32 > left;
        self.shell.attention.too_long = fills.then_some(id);
        fills
    }

    /// The dock under the terminal in a column `size` points wide and high.
    /// While somebody reads back in the terminal it keeps the room it had: what
    /// comes lies over the terminal, and what goes leaves its place empty.
    pub(crate) fn render_waiting_dock(
        &mut self,
        size: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if design::current().inbox != Inbox::Dock || self.inbox_covers_terminal() {
            self.shell.attention.reads_nothing();
            self.shell.attention.dock_room = 0.;
            return None;
        }
        let (height, panel) = self.dock(size, window, cx).unzip();
        let room = match self.reads_back() {
            true => self.shell.attention.dock_room,
            false => height.unwrap_or_default(),
        };
        self.shell.attention.dock_room = room;
        (room > 0. || panel.is_some()).then(|| {
            div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(room))
                .bg(rgb(color::SURFACE))
                .children(panel)
                .into_any_element()
        })
    }

    /// One question at a time, and the height it takes. That does not depend
    /// on the question, so the terminal keeps its size and the answers their
    /// place from one agent to the next.
    fn dock(
        &mut self,
        (width, room): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(f32, AnyElement)> {
        let mut design = design::current();
        let room = room - self.title_height(room);
        let mut cards = self.listed_cards();
        cards.retain(|card| !self.is_answered_above(card));
        let count = open(&cards);
        let up = self.shell.fit.keyboard_placement != Placement::Hidden;
        // One that is answered in its terminal still waits, but not here.
        let above = cards
            .iter()
            .find(|card| wants_terminal(&card.to, up) && self.shows_agent(card.id()));
        let above = above.map(|card| card.id().clone());
        cards.retain(|card| Some(card.id()) != above.as_ref());
        let facts = design.question_form == QuestionForm::Facts;
        if facts && self.fills_terminal(&cards, above.as_ref(), (width, room), up) {
            // It is read and answered there, in all the room there is.
            self.shell.attention.reads_nothing();
            return None;
        }
        let written = std::mem::replace(&mut self.shell.attention.written_to, above.clone());
        if facts && up && above.is_some() {
            // Its owner writes there: the next question comes after it.
            return None;
        }
        if facts
            && up
            && !cards.is_empty()
            && written.is_some_and(|written| self.shows_agent(&written))
        {
            // It has its words, and the others wait for a tap.
            window.dismiss_virtual_keyboard();
        }
        // Over the software keyboard a list of agents has no room: there each
        // asks for itself.
        let cards = match up {
            true => cards,
            false => self.share(cards),
        };
        let held = cards
            .iter()
            .rfind(|card| matches!(card.phase, Phase::Held(_)));
        let undo = held.and_then(|card| match &card.phase {
            Phase::Held(key) => Some(self.undo(card, key, &design, cx)),
            _ => None,
        });
        // The terminal above and the card below never ask two questions.
        let asks = |card: &CardOf| card.phase == Phase::Open;
        let shown = cards
            .iter()
            .position(|card| asks(card) && card.is_of(|id| self.shows_agent(id)));
        // First what takes a tap, then what takes the keyboard: it comes up
        // once and not between two taps.
        let quick = |card: &CardOf| asks(card) && !(facts && wants_terminal(&card.to, up));
        let next = shown
            .or_else(|| cards.iter().position(quick))
            .or_else(|| cards.iter().position(asks));
        let card = cards.get(next.unwrap_or(0))?;
        let gap = metric::INLINE_GAP;
        let id = card.id().clone();
        let expanded = self.shell.attention.expanded.contains(&id);
        // The count and "Later" stand beside the card where there is room.
        let sides = facts && width >= DOCK_SIDES;
        let beside = if sides { 2. * (SIDE + gap) } else { 0. };
        let width = (width - 2. * gap - beside).min(CARD_WIDTH);
        let tall = dock_height(&design, width, sides);
        // Over the software keyboard it takes one line where else no terminal
        // is left to read. What does not fit there puts the keyboard away.
        let folds = facts && up && room - tall < TERMINAL && !expanded;
        let height = match folds {
            true => folded_height(&design) + if sides { 0. } else { HEAD },
            false => tall,
        };
        if folds {
            design.card = Card::OneLine;
        }
        // A longer question gets as much of the terminal's room as it needs.
        // By itself it covers no line that somebody writes in.
        let writes = facts && (up || self.shell.attention.is_typing(Instant::now()));
        let most = match writes && !expanded {
            true => height,
            false => room.max(height),
        };
        // What is around the card, the row above it with its "Undo".
        let row = match undo {
            _ if sides => gap,
            Some(_) => HEAD.max(design.button_height + 2. * metric::TIGHT_GAP),
            None => HEAD,
        };
        let inside = |height: f32| height - row - gap - metric::LINE;
        let space = Room {
            width,
            closed: inside(most),
            open: inside(room),
            up,
        };
        let look = self.look(card, &design, space, window, cx);
        if look.below == Below::Terminal
            && facts
            && !up
            && self.shows_agent(&id)
            && !card.is_shared()
        {
            // It stands above, and is read and answered there.
            self.shell.attention.too_long = Some(id);
            self.shell.attention.reads_nothing();
            return None;
        }
        if writes && !up && look.below == Below::Rest {
            // It rises again once nobody types.
            self.wake_attention(super::state::TYPING, cx);
        }
        let all_here = card.all().count();
        let all: Vec<AgentIdentity> = card.all().map(|to| to.line.row.identity.clone()).collect();
        let only = std::slice::from_ref(card);
        let cards = self.draw_cards_as(&design, only, (width, Some(look)), cx);
        let later = div()
            .id("attention-later")
            .debug_selector(|| "attention-later".into())
            .role(Role::Button)
            .aria_label(format!("Ask me later about {}", card.title()))
            .h(px(metric::TOUCH))
            .px(px(metric::INSET))
            .when(sides && !folds, |later| later.mt(px(gap)))
            .flex()
            .flex_none()
            .items_center()
            .text_points(text::BASE)
            .text_color(rgb(color::ACCENT))
            .child("Later")
            .children(crate::measure::of_agent(
                crate::measure::places::DOCK_LATER,
                &id,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shell.attention.finger_up();
                for id in &all {
                    this.shell.attention.put_last(id);
                }
                cx.notify();
            }));
        let row = div()
            .flex()
            .flex_none()
            .justify_between()
            .gap(px(gap))
            .when(!sides, |row| row.py(px(metric::TIGHT_GAP)))
            .map(|row| match sides {
                // They stand beside the card and take none of its height.
                true if folds => row.absolute().inset_0().items_center(),
                true => row.items_start().absolute().top_0().left_0().right_0(),
                false => row.items_center(),
            })
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(px(gap))
                    .when(sides, |side| {
                        let top = if folds { 0. } else { gap };
                        side.flex_col().w(px(SIDE)).pt(px(top)).pl(px(gap))
                    })
                    .child(self.waiting_count(count, cx))
                    .children(undo),
            )
            .when(count > all_here, |row| row.child(later));
        let (head, aside) = match sides {
            true => (None, Some(row)),
            false => (Some(row), None),
        };
        // A longer question rises over the terminal; its answers keep their
        // place at the bottom.
        let panel = div()
            .id("attention-dock")
            .debug_selector(|| "attention-dock".into())
            .absolute()
            .bottom_0()
            .left_0()
            .flex()
            .flex_col()
            .w_full()
            .min_h(px(height))
            .max_h(px(most))
            .px(px(gap))
            .pb(px(gap))
            .bg(rgb(color::SURFACE))
            .border_t_1()
            .border_color(rgb(color::RAISED))
            .overflow_hidden()
            .occlude()
            .children(crate::measure::mark(crate::measure::places::DOCK))
            .children(self.shell.attention.flash(None))
            .children(head)
            .child(
                div()
                    .id("attention-dock-card")
                    .when(sides, |card| card.pt(px(gap)))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .children(cards),
            )
            .children(aside)
            .child(view::finger_layer(cx));
        Some((height, panel.into_any_element()))
    }
}

/// The card and the dock of one line around what is in it.
const LINE_FRAME: f32 = 2. * (metric::SEGMENT_INSET + metric::LINE) + metric::LINE;

/// The height of what is in the one line of a dock without room, with answers
/// or without.
pub(super) fn line_height(design: &Design) -> f32 {
    design.button_height.max(metric::TOUCH)
}

/// The height of a dock of one line.
fn folded_height(design: &Design) -> f32 {
    line_height(design) + LINE_FRAME + 2. * metric::INLINE_GAP
}

/// The row above a card that has the count and "Later" in it.
const HEAD: f32 = metric::TOUCH + 2. * metric::TIGHT_GAP;

/// The height of the dock, the same for every question: what it covers of the
/// terminal beyond that is for the longer ones. Its card is `width` wide.
fn dock_height(design: &Design, width: f32, sides: bool) -> f32 {
    let gap = metric::INLINE_GAP;
    let wide = card_room(width) >= super::verbs::WIDE;
    let (words, buttons) = match design.question_form {
        QuestionForm::Facts => (
            super::facts::height(design, wide),
            super::verbs::room(design, wide),
        ),
        QuestionForm::Whole => {
            let lines = match design.question_lines {
                0 => DOCK_LINES,
                lines => lines,
            };
            let line = design.question_size * std::f32::consts::GOLDEN_RATIO;
            let buttons = match design.stacked_buttons {
                _ if super::verbs::placed(design) => super::verbs::height(design),
                true => 3.4 * design.button_height,
                false => design.button_height,
            };
            ((lines as f32 + 2.) * (line + metric::TIGHT_GAP), buttons)
        }
    };
    let head = if sides { gap } else { HEAD };
    head + 2. * metric::ROW_GAP + words + buttons + gap + metric::LINE
}

/// The room for words and answers in a card `width` points wide.
pub(super) fn card_room(width: f32) -> f32 {
    width - 2. * (metric::INSET + metric::LINE)
}

/// Whether only its terminal takes the answer to this question: words, or the
/// answer to one that no card can show whole. Under the software keyboard `up`
/// a terminal is low: a tap on the card makes room first.
fn wants_terminal(to: &Waiting, up: bool) -> bool {
    let facts = design::current().question_form == QuestionForm::Facts;
    let read = to.ask.as_ref();
    read.is_some_and(|ask| match facts && ask.outgrows() {
        true => !up,
        false => ask.choices.is_empty(),
    })
}

/// How many cards still ask for an answer.
pub(super) fn open(cards: &[CardOf]) -> usize {
    cards
        .iter()
        .filter(|card| card.phase == Phase::Open)
        .count()
}

/// Whether nobody has answered this agent yet.
pub(super) fn unanswered(to: &Waiting) -> bool {
    !matches!(to.sent, Some(Sent::Sending | Sent::Delivered))
}
