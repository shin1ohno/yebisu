//! The line above the terminal: whose terminal it is, one tap back, who
//! comes next, and how many wait, with the list of them.
use super::{AdvanceState, Step};
use crate::{
    app::Smoke,
    shell::{
        attention::{Waiting, view::waited},
        design::{self, Inbox},
        sidebar_status::SidebarStatus,
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, Role, SharedString, Stateful, div, prelude::*, px, rgb,
};
use std::time::{Duration, Instant};

pub(crate) const HEIGHT: f32 = 48.;
/// The two lines of the title, as those of an AGENTS row.
const LINE: f32 = text::AGENT_LINE;
const LIST_WIDTH: f32 = 420.;
const ROW: f32 = 68.;
const COUNT_WIDTH: f32 = 96.;
/// A narrower title gives its words' room to the agent's name.
const WIDE: f32 = 480.;

/// What the title says, for one frame.
struct Words {
    name: String,
    detail: String,
    status: SidebarStatus,
    look: Look,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    /// Another agent opens in a moment.
    Leaving,
    /// This one opened by itself just now.
    Arrived,
}

impl AdvanceState {
    /// Rows that moved under a finger open nothing for a moment.
    fn draws_rows(&mut self, now: Instant) {
        let ids = self.everyone.iter().map(|to| to.line.row.identity.clone());
        let ids: Vec<_> = ids.collect();
        if self.rows.0 != ids && !ids.starts_with(&self.rows.0) {
            self.rows.1 = Some(now);
        }
        self.rows.0 = ids;
    }

    fn rows_guarded(&self, now: Instant) -> bool {
        let guard = Duration::from_millis(design::current().guard_ms);
        let moved = self.rows.1;
        moved.is_some_and(|at| now.saturating_duration_since(at) < guard)
    }
}

fn button(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    use crate::measure::places::{TITLE, TITLE_BACK, TITLE_NEXT};
    let told = match id {
        "agent-back" => TITLE_BACK,
        "pane-next" => TITLE_NEXT,
        _ => TITLE,
    };
    div()
        .id(id)
        .children(crate::measure::mark(told))
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h_full()
        .min_w(px(metric::TOUCH))
}

fn pill(words: impl Into<SharedString>, fill: u32, ink: u32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(metric::INSET))
        .rounded(px(radius::CONTROL))
        .bg(rgb(fill))
        .text_color(rgb(ink))
        .text_points(text::BASE)
        .font_weight(weight::BOLD)
        .whitespace_nowrap()
        .child(words.into())
}

impl Smoke {
    fn title_words(&self, now: Instant) -> Words {
        let state = &self.shell.advance;
        let place = |line: &crate::shell::sidebar::model::AgentLine| {
            line.place(&self.setup.host_name(&line.row.identity.host))
        };
        if let Step::Leaving { next, .. } = &state.step {
            return Words {
                name: format!("Next: {}", next.line.shown),
                detail: match state.shown_name() {
                    Some(name) => format!("{} · {name} answered", place(&next.line)),
                    None => place(&next.line),
                },
                status: SidebarStatus::NeedsYou,
                look: Look::Leaving,
            };
        }
        let coming = state.coming.as_ref();
        if let Some(line) = coming.or(state.line.as_ref()) {
            let arrived = coming.is_none() && state.marked(now);
            let mut detail = place(line);
            if coming.is_some() {
                detail.push_str(" · opening");
            } else if arrived && state.dropped > 0 {
                detail.push_str(" · keys typed during the change were dropped");
            }
            return Words {
                name: line.shown.clone(),
                detail,
                status: line.row.status,
                look: if arrived { Look::Arrived } else { Look::Plain },
            };
        }
        let host = &self.terminal.reconnect.target;
        Words {
            name: "No agent here".into(),
            detail: if host.is_empty() {
                String::new()
            } else {
                self.setup.host_name(host).to_string()
            },
            status: SidebarStatus::NoStatus,
            look: Look::Plain,
        }
    }

    /// The height of the title where the terminal and it have `room`. Over the
    /// software keyboard a dock and a few lines of the terminal come first.
    pub(crate) fn title_height(&self, room: f32) -> f32 {
        let design = design::current();
        if design.inbox == Inbox::Dock && self.reads_back() {
            // Another height would take the terminal back to its last row.
            return self.shell.attention.title_room;
        }
        let waiting = &self.shell.advance.everyone;
        let spares = || design.inbox != Inbox::Dock || self.dock_spares(room, HEIGHT, waiting);
        match design.has_title() && spares() {
            true => HEIGHT,
            false => 0.,
        }
    }

    /// The title over the terminal column, `width` wide, which has `room` for
    /// it and the terminal.
    pub(crate) fn render_pane_title(
        &mut self,
        (width, room): (f32, f32),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let design = design::current();
        self.shell.attention.title_room = self.title_height(room);
        if self.shell.attention.title_room <= 0. {
            return None;
        }
        let words = self.title_words(Instant::now());
        let live = self.live_agents();
        self.shell.advance.highlighted = words.look == Look::Arrived;
        let state = &self.shell.advance;
        let back = state.history.last(|id| live.contains(id)).is_some();
        let count = state.others.len() + usize::from(state.waits);
        let (ink, soft, fill) = match words.look {
            Look::Plain => (color::TEXT, color::MUTED, None),
            Look::Leaving => (color::TEXT, color::TEXT, Some(Hsla::from(tint::SELECTED))),
            Look::Arrived => {
                let fill = Hsla::from(rgb(color::ACCENT));
                (color::BACKGROUND, color::BACKGROUND, Some(fill))
            }
        };
        let status = words.status;
        let word = match words.look {
            Look::Plain if status != SidebarStatus::NoStatus => Some(status.label()),
            Look::Arrived => Some("Shown now"),
            _ => None,
        };
        let wide = width >= WIDE;
        let word_ink = match words.look {
            Look::Plain => status.label_color(),
            _ => soft,
        };
        let state_word = |size: f32| {
            word.map(|word| {
                div()
                    .flex_none()
                    .text_points(size)
                    .font_weight(status.label_weight())
                    .text_color(rgb(word_ink))
                    .child(word)
            })
        };
        let spoken = [words.name.as_str(), word.unwrap_or_default(), &words.detail].join(" ");
        let names = button("pane-title", format!("{spoken}. {count} waiting"))
            .flex_1()
            .min_w_0()
            .justify_start()
            .gap(px(metric::ROW_GAP))
            .child(
                div()
                    .flex_none()
                    .size(px(metric::DOT))
                    .rounded_full()
                    .bg(rgb(if words.look == Look::Arrived {
                        color::BACKGROUND
                    } else {
                        status.dot_color()
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .gap(px(metric::INLINE_GAP))
                            .line_height(px(LINE + 2.))
                            .text_points(text::SHEET_TITLE)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(weight::BOLD)
                                    .text_color(rgb(ink))
                                    .child(words.name),
                            )
                            .children(wide.then(|| state_word(text::SECONDARY)).flatten()),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .gap(px(metric::TIGHT_GAP))
                            .line_height(px(LINE))
                            .text_points(text::SECONDARY)
                            .text_color(rgb(soft))
                            .children((!wide).then(|| state_word(text::SECONDARY)).flatten())
                            .child(div().min_w_0().truncate().child(words.detail)),
                    ),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.advance.list ^= true;
                cx.notify();
            }));
        let bar = div()
            .id("pane-title-bar")
            .flex()
            .flex_none()
            .w_full()
            .h(px(HEIGHT))
            .items_center()
            .border_b_1()
            .border_color(rgb(color::RAISED))
            .bg(rgb(color::BACKGROUND))
            .when_some(fill, |bar, fill| bar.bg(fill))
            .when(design.agent_back, |bar| {
                bar.child(
                    button("agent-back", "Back to the agent shown before")
                        .text_points(22.)
                        .text_color(rgb(if back { ink } else { color::DISABLED }))
                        .child("‹")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.go_back(window, cx) {
                                this.say("No agent was shown before".into());
                            }
                            cx.notify();
                        })),
                )
            })
            .when(!design.agent_back, |bar| bar.pl(px(metric::SIDE)))
            .child(names);
        let bar = match words.look {
            Look::Leaving => bar.child(
                button("advance-stay", "Stay with this agent")
                    .px(px(metric::INLINE_GAP))
                    .child(pill("Stay", color::RAISED, color::TEXT))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.advance.stay();
                        cx.notify();
                    })),
            ),
            _ => bar
                // The dock says it, where the questions are.
                .when((count > 0 || wide) && design.inbox != Inbox::Dock, |bar| {
                    let (words, fill, ink) = match count {
                        0 => ("None waiting".to_owned(), color::BACKGROUND, soft),
                        _ if wide => (format!("{count} waiting"), color::YELLOW, color::BACKGROUND),
                        _ => (count.to_string(), color::YELLOW, color::BACKGROUND),
                    };
                    bar.child(
                        button("waiting-count", format!("{count} waiting, show them"))
                            .when(wide, |button| button.min_w(px(COUNT_WIDTH)))
                            .px(px(metric::TIGHT_GAP))
                            .child(pill(words, fill, ink))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shell.advance.list ^= true;
                                cx.notify();
                            })),
                    )
                })
                .when(design.title_next && !state.others.is_empty(), |bar| {
                    bar.child(
                        button("pane-next", "Next waiting agent")
                            .pr(px(metric::INLINE_GAP))
                            .child(pill(
                                if wide { "Next ›" } else { "Next" },
                                color::ACCENT,
                                color::BACKGROUND,
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(id) = this.waiting_beside(true) {
                                    this.go_to(&id, window, cx);
                                }
                            })),
                    )
                }),
        };
        Some(bar.into_any_element())
    }

    /// The agents that wait, over the terminal, once the title was tapped.
    pub(crate) fn render_waiting_list(
        &mut self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !design::current().has_title() || !self.shell.advance.list {
            return None;
        }
        self.shell.advance.draws_rows(Instant::now());
        let state = &self.shell.advance;
        let rows: Vec<_> = state
            .everyone
            .iter()
            .map(|to| self.waiting_row(to, cx))
            .collect();
        let empty = rows.is_empty().then(|| {
            div()
                .p(px(metric::SIDE))
                .text_color(rgb(color::MUTED))
                .child("No agent waits for you")
        });
        let close = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.shell.advance.list = false;
            cx.notify();
        });
        Some(
            div()
                .id("waiting-list-close")
                .debug_selector(|| "waiting-list-close".into())
                .role(Role::Button)
                .aria_label("Close the list")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::Rgba::from(tint::POPOVER_SCRIM))
                .on_click(close)
                .child(
                    div()
                        .id("waiting-list")
                        .debug_selector(|| "waiting-list".into())
                        .role(Role::List)
                        .absolute()
                        .top(px(metric::TIGHT_GAP))
                        .right(px(metric::INLINE_GAP))
                        .w(px(LIST_WIDTH.min(width - 2. * metric::INLINE_GAP).max(0.)))
                        .max_h(gpui::relative(0.9))
                        .overflow_y_scroll()
                        .rounded(px(radius::POPOVER))
                        .shadow(vec![shadow::POPOVER.box_shadow()])
                        .bg(rgb(color::RAISED))
                        .py(px(metric::MENU_PADDING))
                        .children(empty)
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    fn waiting_row(&self, to: &Waiting, cx: &Context<Self>) -> AnyElement {
        let id = to.line.row.identity.clone();
        let here = self.shell.advance.line.as_ref();
        let here = here.is_some_and(|line| line.row.identity == id);
        let name = format!("waiting-row-{}-{}", id.host, id.pane.escape_default());
        let selector = name.clone();
        let place = to.line.place(&self.setup.host_name(&id.host));
        let asks = match &to.ask {
            Some(ask) => ask.lines.last().cloned().unwrap_or_default(),
            None => to.report.clone(),
        };
        let when = if here {
            "Shown".into()
        } else {
            waited(to.since)
        };
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::ListItem)
            .aria_label(format!("{}, {asks}, {place}", to.line.shown))
            .flex()
            .flex_col()
            .justify_center()
            .min_h(px(ROW))
            .px(px(metric::SIDE))
            .when(here, |row| row.bg(Hsla::from(tint::CURRENT_ROW)))
            .child(
                div()
                    .flex()
                    .gap(px(metric::INLINE_GAP))
                    .text_points(text::NAME)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(weight::BOLD)
                            .child(to.line.shown.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(when),
                    ),
            )
            .when(!asks.is_empty(), |row| {
                row.child(div().truncate().text_points(text::BASE).child(asks))
            })
            .child(
                div()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(place),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if !this.shell.advance.rows_guarded(Instant::now()) {
                    this.shell.advance.list = false;
                    if !here {
                        this.go_to(&id, window, cx);
                    }
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
