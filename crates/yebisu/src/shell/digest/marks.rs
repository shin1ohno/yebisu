//! What the lists, the bars and the terminal show of the digest: the control
//! that opens it, "New" on unseen results, agents of a lost host in their
//! place, the next agent of a walk, and the notice over an old picture.
use super::{groups, page::ring, roster::Member, unix_now};
use crate::{
    app::Smoke,
    shell::{
        design::{self, Digest},
        filter,
        sidebar::{AGENT_ROW_HEIGHT, AgentIdentity, agent_icon, model::AgentLine},
        sidebar_status::SidebarStatus,
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Div, Role, Styled as _, div, prelude::*, px, rgb, svg};

const ICON: f32 = 20.;
const BADGE: f32 = 16.;
/// The bar of the walk, as high as "3 waiting · Next" (`attention::view`).
const BAR: f32 = 52.;
/// A rail button (`rail::ITEM_BASE_HEIGHT`, `rail_badges::BUTTON_WIDTH`).
const RAIL_BUTTON: f32 = 56.;
/// Terminal rows that a 44 pt notice covers at the usual text sizes.
const NOTICE_ROWS: usize = 3;

/// A line of AGENTS: live, or as its lost host listed it last.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell) enum Shown {
    Live(AgentLine),
    Lost(Member),
}

/// The live `lines` with the lost agents of `members` in the places the
/// order of AGENTS gives them.
fn merge(lines: Vec<AgentLine>, members: &[Member], query: &str) -> Vec<Shown> {
    let mut lines = lines;
    let mut shown = Vec::new();
    for member in members {
        if member.lost.is_some() {
            let text = format!("{} {}", member.line.row.name, member.id().host);
            if filter::matches(query, &text) {
                shown.push(Shown::Lost(member.clone()));
            }
        } else if let Some(at) = lines
            .iter()
            .position(|line| line.row.identity == *member.id())
        {
            shown.push(Shown::Live(lines.remove(at)));
        }
    }
    shown.extend(lines.into_iter().map(Shown::Live));
    shown
}

/// "was Needs you": the state a lost agent had, never read as current.
fn past(status: SidebarStatus) -> String {
    format!("was {}", status.label())
}

/// Whether the last rows, which the notice would cover, are empty in a
/// screen of these cells.
fn ends_early<'a>(width: usize, symbols: impl DoubleEndedIterator<Item = &'a str>) -> bool {
    let mut last = symbols.rev().take(NOTICE_ROWS * width);
    last.all(|symbol| symbol.trim().is_empty())
}

/// A tray with something in it.
fn tray(ink: u32) -> gpui::Svg {
    const SHAPE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="white" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round"><path d="M3 11.5 5.2 4.5h9.6L17 11.5V16H3zM3 11.5h4l1.2 2h3.6l1.2-2h4M7.5 7.5h5"/></svg>"#;
    svg()
        .data(SHAPE.as_bytes())
        .size(px(ICON))
        .flex_none()
        .text_color(rgb(ink))
}

impl Smoke {
    /// Opens the summary; its badge counts what is in it.
    pub(in crate::shell) fn digest_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if design::current().digest == Digest::Off {
            return None;
        }
        let state = &self.shell.digest;
        let count = state.count();
        let waits = state
            .news()
            .any(|(_, news)| news == super::ledger::News::Waits);
        let label = match count {
            0 => "Since you last looked, nothing new".to_owned(),
            n => format!("Since you last looked, {n} new"),
        };
        let ink = if waits { color::YELLOW } else { color::ACCENT };
        Some(
            div()
                .id("digest-show")
                .debug_selector(|| "digest-show".into())
                .role(Role::Button)
                .aria_label(label)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(metric::TOUCH))
                .rounded(px(radius::CONTROL))
                // The tray gives way to its badge.
                .when(count > 0, |button| button.pt(px(8.)).pr(px(8.)))
                .child(tray(if count > 0 { ink } else { color::MUTED }))
                .when(count > 0, |button| {
                    button.child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .right(px(2.))
                            .h(px(BADGE))
                            .min_w(px(BADGE))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(BADGE / 2.))
                            .bg(rgb(ink))
                            .text_points(text::SMALL)
                            .font_weight(weight::BOLD)
                            .text_color(rgb(color::BACKGROUND))
                            .child(count.to_string()),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.owner_acts();
                    this.open_digest(window, cx);
                }))
                .into_any_element(),
        )
    }

    /// "New" on an agent that finished or failed since it was last shown.
    pub(in crate::shell) fn new_mark(&self, id: &AgentIdentity) -> Option<Div> {
        (design::current().new_marks && self.shell.digest.ledger.is_new(id)).then(|| {
            div()
                .flex_none()
                .px(px(metric::TIGHT_GAP))
                .rounded(px(radius::BADGE))
                .bg(rgb(color::ACCENT))
                .text_points(text::SMALL)
                .font_weight(weight::BOLD)
                .text_color(rgb(color::BACKGROUND))
                .child("New")
        })
    }

    /// The same on a rail item, which has no room for a word beside the name.
    pub(in crate::shell) fn mark_rail_item(
        &self,
        id: Option<&AgentIdentity>,
        item: AnyElement,
    ) -> AnyElement {
        match id.and_then(|id| self.new_mark(id)) {
            Some(mark) => div()
                .relative()
                .flex_none()
                .child(item)
                // Clear of the dot in the item's middle.
                .child(mark.absolute().top(px(3.)).left_0().px(px(2.)))
                .into_any_element(),
            None => item,
        }
    }

    /// AGENTS with the agents of lost hosts in their places.
    pub(in crate::shell) fn shown_agents(&self, lines: Vec<AgentLine>, query: &str) -> Vec<Shown> {
        if !design::current().keep_lost {
            return lines.into_iter().map(Shown::Live).collect();
        }
        merge(lines, &self.shell.digest.roster.members, query)
    }

    /// An agent as its lost host listed it last. A tap dials the host and
    /// opens the agent there.
    pub(in crate::shell) fn lost_row(&self, member: &Member, cx: &mut Context<Self>) -> AnyElement {
        let id = member.id();
        let place = member.line.place(&self.setup.host_name(&id.host));
        let known = member.lost.map(|at| groups::clock(at, unix_now()));
        let known = known.unwrap_or_default();
        let was = past(member.line.row.status);
        let name = format!("sidebar-lost-{}-{}", id.host, id.pane.escape_default());
        let (selector, icon) = (name.clone(), name.clone());
        let target = member.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!(
                "{}, {was}, {place}, not live since {known}. Reconnect",
                member.line.shown
            ))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::ROW_GAP))
            .px(px(metric::SIDE))
            .h(px(self.shell.sidebar.sidebar_row_height(AGENT_ROW_HEIGHT)))
            .text_color(rgb(color::MUTED))
            .child(ring())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(px(text::AGENT_LINE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap(px(agent_icon::AGENTS.gap))
                            .child(member.line.row.icon.draw(&icon, agent_icon::AGENTS))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(member.line.shown.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(crate::shell::text_size::drawn(text::SECONDARY))
                                    .child(was),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .gap(px(metric::INLINE_GAP))
                            .text_size(crate::shell::text_size::drawn(text::SECONDARY))
                            .child(div().flex_1().min_w_0().truncate().child(place))
                            .child(div().flex_none().child(known)),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.dismiss_virtual_keyboard();
                if let Err(error) = this.open_member(&target, cx) {
                    this.terminal.live.status = error.to_string();
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// The agents of lost hosts at the end of the rail.
    pub(in crate::shell) fn lost_rail_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !design::current().keep_lost {
            return Vec::new();
        }
        let members = &self.shell.digest.roster.members;
        let lost = members.iter().filter(|member| member.lost.is_some());
        lost.map(|member| {
            let id = member.id();
            let name = format!("rail-lost-{}-{}", id.host, id.pane.escape_default());
            let selector = name.clone();
            let known = member.lost.map(|at| groups::clock(at, unix_now()));
            let known = known.unwrap_or_default();
            let target = member.clone();
            div()
                .id(gpui::ElementId::Name(name.into()))
                .debug_selector(move || selector.clone())
                .role(Role::Button)
                .aria_label(format!(
                    "{}, {}, not live since {known}. Reconnect",
                    member.line.shown,
                    past(member.line.row.status)
                ))
                .flex()
                .flex_none()
                .flex_col()
                .items_center()
                .justify_center()
                .size(px(RAIL_BUTTON))
                .gap(px(metric::SEGMENT_INSET))
                .text_points(text::SMALL)
                .text_color(rgb(color::MUTED))
                .child(ring())
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .truncate()
                        .child(member.line.shown.clone()),
                )
                .child(known)
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.dismiss_virtual_keyboard();
                    if let Err(error) = this.open_member(&target, cx) {
                        this.terminal.live.status = error.to_string();
                    }
                    cx.notify();
                }))
                .into_any_element()
        })
        .collect()
    }

    /// "6 left · Next: api tests": the summary one agent after another.
    pub(in crate::shell) fn render_digest_next(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !design::current().digest_walk {
            return None;
        }
        let (line, left) = self.next_of_walk()?;
        let status = line.news.status();
        let label = format!("{left} left");
        let spoken = format!("{label}. Next: {}, {}", line.name, status.label());
        let target = line.id.clone();
        let list = div()
            .id("digest-show")
            .debug_selector(|| "digest-show".into())
            .role(Role::Button)
            .aria_label("Since you last looked")
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .px(px(metric::SIDE))
            .text_color(rgb(color::ACCENT))
            .child("List")
            .on_click(cx.listener(|this, _, window, cx| {
                this.owner_acts();
                this.open_digest(window, cx);
            }));
        let next = div()
            .id("digest-next")
            .debug_selector(|| "digest-next".into())
            .role(Role::Button)
            .aria_label(spoken)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h_full()
            .gap(px(metric::ROW_GAP))
            .pl(px(metric::SIDE))
            .pr(px(metric::SIDE))
            .child(div().flex_none().text_color(rgb(color::MUTED)).child(label))
            .child(
                div()
                    .flex_none()
                    .size(px(metric::DOT))
                    .rounded_full()
                    .bg(rgb(status.dot_color())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(weight::SEMIBOLD)
                    .child(line.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(weight::BOLD)
                    .text_color(rgb(color::ACCENT))
                    .child("Next ›"),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_from_digest(&target, window, cx);
            }));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(BAR))
                .bg(rgb(color::RAISED))
                .text_points(text::NAME)
                .child(list)
                .child(
                    div()
                        .flex_none()
                        .w(px(metric::LINE))
                        .h(px(ICON))
                        .bg(rgb(color::SEPARATOR)),
                )
                .child(next)
                .into_any_element(),
        )
    }

    /// Over a terminal whose link was lost: since when its picture is old,
    /// and one tap to dial again.
    pub(in crate::shell) fn render_stale_notice(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let terminal = &self.terminal;
        if !design::current().stale_notice
            || terminal.live.connected
            || !(terminal.retains_frame() || terminal.coherent_frame().is_some())
        {
            return None;
        }
        let link = (terminal.reconnect.target.clone(), terminal.herdr_kind());
        let since = self.shell.digest.ledger.live.get(&link);
        let since = since.map_or_else(
            || "Not live".to_owned(),
            |at| format!("Not live since {}", groups::clock(*at, unix_now())),
        );
        // Over the oldest lines, or over the empty end of a short screen.
        let picture = self.shell.digest.picture.as_ref();
        let below = picture.is_some_and(|(_, (_, surface))| {
            let cells = surface.frame.cells.iter();
            let symbols = cells.map(|cell| cell.symbol.as_ref());
            ends_early(surface.frame.width.into(), symbols)
        });
        let dials = self.chrome_state().connecting;
        let act = if dials { "Connecting…" } else { "Reconnect" };
        Some(
            div()
                .id("stale-reconnect")
                .debug_selector(|| "stale-reconnect".into())
                .role(Role::Button)
                .aria_label(format!("{since}. {act}"))
                .absolute()
                .map(|bar| if below { bar.bottom_0() } else { bar.top_0() })
                .left_0()
                .right_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(metric::ROW_GAP))
                .h(px(metric::TOUCH))
                .px(px(metric::SIDE))
                .bg(rgb(color::RAISED))
                .border_y_1()
                .border_color(rgb(color::SEPARATOR))
                .text_points(text::NAME)
                .child(ring())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(weight::SEMIBOLD)
                        .text_color(rgb(color::YELLOW))
                        .child(since),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(weight::SEMIBOLD)
                        .text_color(rgb(if dials { color::MUTED } else { color::ACCENT }))
                        .child(act),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reconnect_from_chrome(cx);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod checks;
