//! The summary on screen: one page over the window, one row for each agent
//! that waits, failed or finished since it was last shown, by need, and the
//! hosts that cannot be reached.
use super::{
    groups::{self, Line},
    ledger::{Link, News},
    roster::{Member, RosterHost},
    unix_now,
};
use crate::{
    app::Smoke,
    core::tail::Tails,
    shell::{
        HerdrKind, design,
        herdr2_frame::session::split_pane_identity,
        sidebar::{AgentIdentity, model::HostLink},
        sidebar_status::SidebarStatus,
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, KeyDownEvent, Role, Stateful, Window, div, prelude::*, px, rgb,
};

/// The widest the page's column gets.
const COLUMN: f32 = 980.;
/// From here an agent fits on one line; below it takes two.
const WIDE: f32 = 700.;
/// From here questions and results stand side by side, if the design says so.
const SIDE_BY_SIDE: f32 = 1100.;
const HEADER: f32 = 64.;
const NARROW_ROW: f32 = 56.;
const NAME: f32 = 230.;
const PLACE: f32 = 180.;
const HALF_NAME: f32 = 190.;
const HALF_PLACE: f32 = 150.;
const STATUS: f32 = 76.;
const TIME: f32 = 76.;

/// How much of an agent a row tells.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// One line with its state and the time, when any row has one.
    Line { timed: bool },
    /// One line in half the window: the heading alone tells the state.
    Half,
    /// Name and place, the words below them.
    Two,
}

/// A text button on a raised ground.
fn button(id: &'static str, label: &str, ink: u32) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label.to_owned())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(metric::TOUCH))
        .px(px(metric::SIDE))
        .rounded(px(radius::CONTROL))
        .bg(rgb(color::RAISED))
        .text_points(text::NAME)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(ink))
        .child(label.to_owned())
}

fn heading(label: String, ink: u32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_end()
        .h(px(metric::HEADING_ROW + metric::INLINE_GAP))
        .px(px(metric::SIDE))
        .pb(px(metric::TIGHT_GAP))
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(ink))
        .child(label)
}

fn note(words: String) -> Div {
    div()
        .flex_none()
        .px(px(metric::SIDE))
        .py(px(metric::INSET))
        .text_points(text::BASE)
        .text_color(rgb(color::MUTED))
        .child(words)
}

fn dot(ink: u32) -> Div {
    div()
        .flex_none()
        .size(px(metric::DOT))
        .rounded_full()
        .bg(rgb(ink))
}

/// The ring of what is not live: a host, or an agent as it was last known.
pub(in crate::shell) fn ring() -> Div {
    div()
        .flex_none()
        .size(px(metric::DOT))
        .rounded_full()
        .border_2()
        .border_color(rgb(color::MUTED))
}

fn plural(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

impl Smoke {
    /// The words of an agent: its report's, what its terminal asks, or the
    /// last ones on its screen.
    pub(in crate::shell) fn words_of(&self, member: &Member, tails: &Tails) -> String {
        let id = member.id();
        if !member.said.is_empty() || member.lost.is_some() || id.kind == HerdrKind::Herdr1 {
            return member.said.clone();
        }
        let core = self
            .terminal_for(&id.host, id.kind)
            .and_then(|view| view.core.as_ref());
        let (session, address) = split_pane_identity(&id.pane);
        let Some(core) = core.filter(|core| core.name() == session) else {
            return String::new();
        };
        if let Some(line) = core.ask(address).and_then(|ask| ask.lines.last().cloned()) {
            return line;
        }
        let state = &self.shell.digest;
        // A new state of the agent asks for new words.
        let mark = state.ledger.get(id).map_or(0, |entry| {
            u64::from(entry.sight.status.rank()) ^ (entry.since.unwrap_or(0) << 8)
        });
        core.tail(tails, member.generation, address, mark)
            .unwrap_or_default()
    }

    /// The page, over everything between `top` and `bottom` of its parent.
    pub(in crate::shell) fn render_digest(
        &mut self,
        (top, bottom): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.shell.digest.page.as_ref()?;
        let (focus, scroll) = (page.focus.clone(), page.scroll.clone());
        let (selected, notice) = (page.selected.clone(), page.notice.clone());
        let state = &self.shell.digest;
        let lines = groups::lines(&state.roster, &state.ledger, &page.order);
        let results = lines.iter().any(|line| line.news != News::Waits);
        let asked = lines.iter().any(|line| line.news == News::Waits);
        let width = f32::from(window.viewport_size().width);
        // Two columns only when there is something for each.
        let halves = design::current().digest_columns
            && width >= SIDE_BY_SIDE
            && asked
            && (results || !state.down.is_empty());
        let width = if halves { width } else { width.min(COLUMN) };
        let wide = width >= WIDE;
        let shape = match (halves, wide) {
            (true, _) => Shape::Half,
            (false, true) => Shape::Line {
                timed: lines.iter().any(|line| line.since.is_some()),
            },
            (false, false) => Shape::Two,
        };
        let mut list = div()
            .id("digest-list")
            .debug_selector(|| "digest-list".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .pb(px(metric::SIDE))
            .overflow_y_scroll()
            .track_scroll(&scroll);
        let half = || div().flex().flex_col().flex_1().min_w_0();
        let (mut asks, mut rest) = (half(), half());
        for news in News::ALL {
            let group: Vec<&Line> = lines.iter().filter(|line| line.news == news).collect();
            if group.is_empty() {
                continue;
            }
            let ink = match news {
                News::Waits => color::YELLOW,
                News::Failed => color::RED,
                News::Finished => color::GREEN,
            };
            let label = format!("{} · {}", news.heading(), group.len());
            let mut rows = div()
                .flex()
                .flex_none()
                .flex_col()
                .child(heading(label, ink));
            for line in group {
                let chosen = selected.as_ref() == Some(&line.id);
                rows = rows.child(self.digest_row(line, shape, chosen, cx));
            }
            if news == News::Waits {
                asks = asks.child(rows);
            } else {
                rest = rest.child(rows);
            }
        }
        let rest = self.digest_hosts(rest, lines.is_empty(), cx);
        list = if halves {
            list.child(div().flex().flex_none().w_full().child(asks).child(rest))
        } else {
            list.child(asks.flex_none()).child(rest.flex_none())
        };
        let list = list.child(self.shell.indicators.digest.thumb());
        let seen = |cx: &mut Context<Self>| {
            button("digest-seen", "Mark all seen", color::ACCENT)
                .on_click(cx.listener(|this, _, window, cx| this.mark_all_seen(window, cx)))
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(HEADER))
            .pl(px(metric::SIDE))
            .pr(px(metric::INLINE_GAP))
            .gap(px(metric::GAP))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_points(text::PAGE_TITLE)
                            .font_weight(weight::SEMIBOLD)
                            .child("Since you last looked"),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_points(text::BASE)
                            .text_color(rgb(color::MUTED))
                            .debug_selector(|| "digest-summary".into())
                            .child(self.digest_summary(&lines)),
                    ),
            )
            .when(wide && results, |header| header.child(seen(cx)))
            .child(
                button("digest-close", "Close", color::TEXT)
                    .on_click(cx.listener(|this, _, window, cx| this.close_digest(window, cx))),
            );
        let column = div()
            .flex()
            .flex_col()
            .size_full()
            .max_w(px(width))
            .child(header)
            .children(notice.map(|why| note(why).text_color(rgb(color::RED))))
            .child(list)
            .when(!wide && results, |column| {
                column.child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_col()
                        .p(px(metric::INLINE_GAP))
                        .border_t_1()
                        .border_color(rgb(color::RAISED))
                        .child(seen(cx)),
                )
            });
        Some(
            div()
                .id("digest")
                .debug_selector(|| "digest".into())
                .role(Role::Dialog)
                .aria_label("What happened since you last looked")
                .track_focus(&focus)
                .on_key_down(cx.listener(Self::digest_key))
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(top))
                .pb(px(bottom))
                .bg(rgb(color::BACKGROUND))
                .text_color(rgb(color::TEXT))
                .child(column)
                .into_any_element(),
        )
    }

    /// "Thu 23:12 · 9 h ago · 3 waiting · 1 failed · 12 finished".
    fn digest_summary(&self, lines: &[Line]) -> String {
        let state = &self.shell.digest;
        let now = unix_now();
        let mut parts = Vec::new();
        if let Some(since) = state.since {
            parts.push(groups::clock(since, now));
            parts.push(groups::ago(since, now));
        }
        for news in News::ALL {
            let count = lines.iter().filter(|line| line.news == news).count();
            if count > 0 {
                parts.push(format!("{count} {}", news.verb()));
            }
        }
        match state.down.len() {
            0 => {}
            down => parts.push(format!("{} not reachable", plural(down, "host"))),
        }
        if parts.is_empty() {
            return "Nothing new".into();
        }
        parts.join(" · ")
    }

    fn digest_row(
        &self,
        line: &Line,
        shape: Shape,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = line.news.status();
        let host = self.setup.host_name(&line.id.host).to_string();
        let place = match &line.space {
            Some(space) => format!("{space} · {host}"),
            None => host,
        };
        let state = &self.shell.digest;
        let said = state
            .roster
            .member(&line.id)
            .map_or_else(String::new, |member| self.words_of(member, &state.tails));
        let time = line.since.map(|at| groups::clock(at, unix_now()));
        let name = |div: Div| {
            div.truncate()
                .text_points(text::NAME)
                .font_weight(weight::SEMIBOLD)
                .child(line.name.clone())
        };
        let quiet = |div: Div| {
            div.truncate()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
        };
        let word = div()
            .flex_none()
            .text_points(text::SECONDARY)
            .font_weight(status.label_weight())
            .text_color(rgb(match line.news {
                News::Finished => color::GREEN,
                _ => status.label_color(),
            }))
            .child(status.label());
        let words = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_points(text::BASE)
            .text_color(rgb(color::TEXT))
            .child(said.clone());
        let id = format!(
            "digest-open-{}-{}",
            line.id.host,
            line.id.pane.escape_default()
        );
        let selector = id.clone();
        let spoken = format!("{}, {}, {place}: {said}", line.name, status.label());
        let target = line.id.clone();
        let row = div()
            .id(gpui::ElementId::Name(id.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(spoken)
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .px(px(metric::SIDE))
            .gap(px(metric::ROW_GAP))
            .rounded(px(radius::CONTROL))
            .when(chosen, |row| row.bg(Hsla::from(tint::SELECTED)))
            .child(dot(status.dot_color()));
        let row = match shape {
            Shape::Line { timed } => row
                .h(px(metric::TOUCH))
                .child(name(div().flex_none().w(px(NAME))))
                .child(word.w(px(STATUS)))
                .child(words)
                .child(quiet(div().flex_none().max_w(px(PLACE))).child(place))
                .when(timed, |row| {
                    let column = quiet(div().flex_none().w(px(TIME)));
                    row.child(column.text_right().children(time))
                }),
            Shape::Half => row
                .h(px(metric::TOUCH))
                .child(name(div().flex_none().w(px(HALF_NAME))))
                .child(words)
                .child(quiet(div().flex_none().max_w(px(HALF_PLACE))).child(place)),
            Shape::Two => row.h(px(NARROW_ROW)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(metric::SEGMENT_INSET))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(metric::INLINE_GAP))
                            .child(name(div().flex_1().min_w_0()))
                            .child(quiet(div().flex_none().max_w(px(PLACE * 0.75))).child(place))
                            .child(word),
                    )
                    .child(div().flex().child(words)),
            ),
        };
        row.on_click(cx.listener(move |this, _, window, cx| {
            this.open_from_digest(&target, window, cx);
        }))
        .into_any_element()
    }

    /// The hosts that cannot be reached, those still dialing, and how many
    /// agents work on.
    fn digest_hosts(&self, mut list: Div, quiet: bool, cx: &mut Context<Self>) -> Div {
        let state = &self.shell.digest;
        if !state.down.is_empty() {
            let label = format!("NOT REACHABLE · {}", state.down.len());
            list = list.child(heading(label, color::MUTED));
            // In the order of the saved hosts, as everywhere.
            let hosts = state.roster.hosts.iter().map(RosterHost::key);
            for link in hosts.filter(|link| state.down.contains(link)) {
                list = list.child(self.digest_host(&link, cx));
            }
        }
        let live = state.roster.members.iter().filter(|m| m.lost.is_none());
        let working = live
            .filter(|m| m.line.row.status == SidebarStatus::Working)
            .count();
        let mut notes = Vec::new();
        if quiet {
            notes.push("No agent waits, failed or finished.".to_owned());
        }
        if working > 0 {
            notes.push(format!("{} still working", plural(working, "agent")));
        }
        let dialing: Vec<String> = state
            .roster
            .hosts
            .iter()
            .filter(|host| !host.live && !state.down.contains(&host.key()))
            .map(|host| self.setup.host_name(&host.host).to_string())
            .collect();
        if !dialing.is_empty() {
            notes.push(format!("Connecting to {}…", dialing.join(", ")));
        }
        list.children(notes.into_iter().map(note))
    }

    fn digest_host(&self, link: &Link, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.shell.digest;
        let (host, kind) = link;
        let shown = self.setup.host_name(host).to_string();
        let members: Vec<&Member> = state
            .roster
            .members
            .iter()
            .filter(|member| super::roster::belongs(member, link))
            .collect();
        let now = unix_now();
        let since = state.ledger.live.get(link).map_or_else(
            || "not live yet".to_owned(),
            |at| format!("not live since {}", groups::clock(*at, now)),
        );
        let connecting = state.roster.hosts.iter().find(|h| h.key() == *link);
        let (why, dials) = match connecting.map(|host| host.link) {
            Some(HostLink::Offline(reason)) => (reason.label(), false),
            _ => ("Connecting…", true),
        };
        let detail = match members.len() {
            0 => why.to_owned(),
            _ => format!("{} · {why}", groups::last_known(&members)),
        };
        let id = format!("digest-reconnect-{host}");
        let selector = id.clone();
        let (target, kind) = (host.clone(), *kind);
        div()
            .id(gpui::ElementId::Name(id.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Reconnect {shown}, {since}. {detail}"))
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(NARROW_ROW))
            .px(px(metric::SIDE))
            .gap(px(metric::ROW_GAP))
            .child(ring())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_points(text::NAME)
                            .font_weight(weight::SEMIBOLD)
                            .child(format!("{shown} · {since}")),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(detail),
                    ),
            )
            .when(!dials, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_points(text::NAME)
                        .font_weight(weight::SEMIBOLD)
                        .text_color(rgb(color::ACCENT))
                        .child("Reconnect"),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.reconnect_link(&target, kind, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// Dials a lost host again, whichever host is shown.
    pub(in crate::shell) fn reconnect_link(
        &mut self,
        host: &str,
        kind: HerdrKind,
        cx: &mut Context<Self>,
    ) {
        let shown = self.terminal.reconnect.target == host && self.terminal.herdr_kind() == kind;
        if shown {
            self.reconnect_from_chrome(cx);
            return;
        }
        self.reset_redials();
        match kind {
            HerdrKind::Herdr1 => self.start_herdr1_connection(host.to_owned(), cx),
            HerdrKind::Herdr2 => self.redial_ended_hidden_cores(cx),
        }
    }

    /// Escape closes, the arrows choose, Return opens.
    fn digest_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.prevent_default();
        let key = event.keystroke.key.as_str();
        if event.is_held && key != "up" && key != "down" {
            return;
        }
        let state = &mut self.shell.digest;
        let Some(page) = &mut state.page else {
            return;
        };
        let rows: &[AgentIdentity] = &page.drawn;
        let at = page
            .selected
            .as_ref()
            .and_then(|id| rows.iter().position(|row| row == id));
        match key {
            "escape" => {
                self.actions.consumed.insert("escape".into());
                self.close_digest(window, cx);
            }
            "enter" => {
                self.actions.consumed.insert("enter".into());
                if let Some(id) = rows.get(at.unwrap_or(0)).cloned() {
                    self.open_from_digest(&id, window, cx);
                }
            }
            "down" | "up" if !rows.is_empty() => {
                let next = match (at, key) {
                    (None, _) => 0,
                    (Some(at), "down") => (at + 1).min(rows.len() - 1),
                    (Some(at), _) => at.saturating_sub(1),
                };
                page.selected = rows.get(next).cloned();
                cx.notify();
            }
            _ => {}
        }
    }
}
