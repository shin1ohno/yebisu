//! The sidebar's parts in the order a design wants them: who needs what
//! first, and the hosts folded away.
use super::{
    model::{AgentLine, HostEntry, HostLink},
    view::{AGENTS_HEADING, HOSTS_HEADING, heading, host_dot},
};
use crate::{
    app::Smoke,
    shell::{
        attention::view::{finger_layer, question_of},
        design::{self, HostList},
        digest::marks::Shown,
        sidebar::icons::Icon,
        sidebar_list::{ListHost, ListRow},
        sidebar_status::SidebarStatus,
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::time::Instant;

/// What an agent needs, most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Need {
    Waiting,
    Failed,
    Finished,
    Working,
    Idle,
}

impl Need {
    pub(super) const ALL: [Self; 5] = [
        Self::Waiting,
        Self::Failed,
        Self::Finished,
        Self::Working,
        Self::Idle,
    ];

    pub(super) const fn of(status: SidebarStatus) -> Self {
        match status {
            SidebarStatus::NeedsYou => Self::Waiting,
            SidebarStatus::Error => Self::Failed,
            SidebarStatus::Done => Self::Finished,
            // An agent that reports a state unknown here may be doing
            // anything: it is not called idle.
            SidebarStatus::Working | SidebarStatus::Unknown => Self::Working,
            SidebarStatus::Idle | SidebarStatus::NoStatus => Self::Idle,
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Waiting => "WAITING",
            Self::Failed => "FAILED",
            Self::Finished => "FINISHED",
            Self::Working => "WORKING",
            Self::Idle => "IDLE",
        }
    }

    const fn ink(self) -> u32 {
        match self {
            Self::Waiting => color::YELLOW,
            Self::Failed => color::RED,
            Self::Finished => color::GREEN,
            Self::Working | Self::Idle => color::MUTED,
        }
    }
}

/// `5 hosts`, and what is wrong with them.
pub(super) fn hosts_summary(hosts: &[(String, HostLink)]) -> (String, String) {
    let count = match hosts.len() {
        1 => "1 host".to_owned(),
        count => format!("{count} hosts"),
    };
    let off = hosts
        .iter()
        .filter(|(_, link)| *link != HostLink::Connected);
    let off: Vec<&str> = off.map(|(name, _)| name.as_str()).collect();
    let state = match off.as_slice() {
        [] => "all connected".to_owned(),
        [name] => format!("{name} not connected"),
        names => format!("{} not connected", names.len()),
    };
    (count, state)
}

impl Smoke {
    /// The sections of the list, top to bottom.
    pub(super) fn sidebar_sections(
        &mut self,
        rows: Vec<ListRow>,
        agents: Vec<AgentLine>,
        hosts: &[HostEntry],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let design = design::current();
        let mut agents = agents;
        if design.ask_on_row {
            // Notes what each waiting agent asks, for its row.
            self.waiting_agents();
        }
        if self.sidebar_has_cards() {
            // Their cards stand above.
            agents.retain(|line| line.row.status != SidebarStatus::NeedsYou);
        }
        if design.oldest_first {
            let now = Instant::now();
            agents = self.shell.attention.rows(agents, AgentLine::agent, now);
        }
        let waiting = |host: &str| {
            let of = |line: &&AgentLine| {
                line.row.identity.host == host && line.row.status == SidebarStatus::NeedsYou
            };
            hosts.iter().flat_map(|h| &h.agents).filter(of).count()
        };
        let folded = design.host_list == HostList::Line;
        let mut names = Vec::new();
        for row in &rows {
            if let ListRow::Host(host) = row {
                names.push((host.name.display().to_owned(), host.link()));
            }
        }
        let mut above: Vec<AnyElement> = Vec::new();
        if folded {
            above.push(self.hosts_line(&names, cx));
        } else {
            above.push(heading(HOSTS_HEADING).into_any_element());
        }
        above.extend(crate::qa_ax::mark(
            crate::qa_ax::ids::SIDEBAR_LIST,
            HOSTS_HEADING,
        ));
        // While a filter is set (also with results), the list says so and
        // offers to clear it, in the normal and the compact layout.
        let banner = self.render_filter_banner(cx);
        let open = !folded || self.shell.sidebar.hosts_open || banner.is_some();
        let mut first_forward = true;
        let mut list: Vec<AnyElement> = Vec::new();
        for row in rows.into_iter().filter(|_| open) {
            list.push(match row {
                ListRow::Host(host) if design.host_list != HostList::Full => {
                    let waiting = waiting(host.name.destination());
                    self.slim_host_row(&host, waiting, cx)
                }
                ListRow::Host(host) => self.host_row(&host, cx),
                ListRow::Forward(forward) => {
                    let first = std::mem::take(&mut first_forward);
                    self.forward_row(&forward, first, cx)
                }
                ListRow::Space(space) => self.space_row(&space, cx),
            });
        }
        let query = self.sidebar_filter().to_owned();
        let agents = self.shown_agents(agents, &query);
        let agents = self.agent_sections(&agents, hosts, cx);
        // The filter's line stays on top: it is about the whole list. So does
        // the one line of the hosts, which is there to be seen, not to push
        // the agents down.
        if folded || !design.agents_first {
            let hosts = above.into_iter().chain(banner).chain(list);
            hosts.chain(agents).collect()
        } else {
            let agents = banner.into_iter().chain(agents);
            agents.chain(above).chain(list).collect()
        }
    }

    fn agent_sections(
        &mut self,
        agents: &[Shown],
        hosts: &[HostEntry],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let draw = |this: &mut Self, shown: &Shown, cx: &mut Context<Self>| {
            let line = match shown {
                Shown::Live(line) => line,
                Shown::Lost(member) => return Some(this.lost_row(member, cx)),
            };
            let id = &line.row.identity;
            let host = hosts
                .iter()
                .find(|h| h.host == id.host && h.kind == id.kind);
            host.map(|host| this.agent_row(line, host, cx))
        };
        if agents.is_empty() {
            return out;
        }
        if !design::current().by_need {
            out.push(heading(AGENTS_HEADING).into_any_element());
            out.extend(agents.iter().filter_map(|line| draw(self, line, cx)));
        }
        for need in Need::ALL {
            // An agent of a lost host stays where it was, but is not counted:
            // nobody knows what it needs now.
            let of = |shown: &&Shown| match shown {
                Shown::Live(line) => Need::of(line.row.status) == need,
                Shown::Lost(member) => Need::of(member.line.row.status) == need,
            };
            let all = agents.iter().filter(of);
            let count = all.clone().filter(|a| matches!(a, Shown::Live(_))).count();
            if all.count() == 0 || !design::current().by_need {
                continue;
            }
            let name = format!("sidebar-need-{}", need.title().to_lowercase());
            out.push(
                div()
                    .debug_selector(move || name)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    .h(px(metric::HEADING_ROW))
                    .px(px(metric::SIDE))
                    .text_points(text::SMALL)
                    .font_weight(weight::SEMIBOLD)
                    .text_color(rgb(need.ink()))
                    .child(format!("{} · {count}", need.title()))
                    .into_any_element(),
            );
            out.extend(
                agents
                    .iter()
                    .filter(of)
                    .filter_map(|line| draw(self, line, cx)),
            );
        }
        if design::current().oldest_first {
            // The layer covers the rows but takes no press from them.
            out = vec![
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .w_full()
                    .children(out)
                    .child(finger_layer(cx))
                    .into_any_element(),
            ];
        }
        out
    }

    /// All hosts in one line; a tap opens the list under it.
    fn hosts_line(&self, hosts: &[(String, HostLink)], cx: &mut Context<Self>) -> AnyElement {
        let (count, state) = hosts_summary(hosts);
        let open = self.shell.sidebar.hosts_open;
        let worst = hosts.iter().map(|(_, link)| *link);
        let worst = worst.max_by_key(|link| match link {
            HostLink::Connected => 0,
            HostLink::Connecting => 1,
            HostLink::Offline(_) => 2,
        });
        let arrow = if open { Icon::Down } else { Icon::Right };
        div()
            .id("sidebar-hosts-line")
            .debug_selector(|| "sidebar-hosts-line".into())
            .role(Role::Button)
            .aria_label(format!("{count}, {state}"))
            .aria_expanded(open)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::ROW_GAP))
            .h(px(metric::TOUCH))
            .pl(px(metric::SIDE))
            .pr(px(metric::SIDE + metric::INLINE_GAP))
            .children(worst.map(|link| host_dot(link).draw()))
            .child(div().flex_none().font_weight(weight::SEMIBOLD).child(count))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(state),
            )
            .child(arrow.draw(color::MUTED))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.hosts_open ^= true;
                cx.notify();
            }))
            .into_any_element()
    }

    /// A host in one line: its state in words only when it is not connected,
    /// and how many of its agents wait.
    fn slim_host_row(&self, host: &ListHost, waiting: usize, cx: &mut Context<Self>) -> AnyElement {
        let link = host.link();
        let status = match link {
            HostLink::Connected => None,
            HostLink::Connecting => Some("Connecting…"),
            HostLink::Offline(reason) => Some(reason.label()),
        };
        let trailing = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .text_points(text::SECONDARY)
            .text_color(rgb(color::MUTED))
            .children(status)
            .when(waiting > 0, |row| {
                row.child(
                    div()
                        .font_weight(weight::BOLD)
                        .text_color(rgb(color::YELLOW))
                        .child(format!("{waiting} waiting")),
                )
            });
        self.host_line(host, trailing.into_any_element(), cx)
    }

    /// The question's subject under the name of a waiting agent.
    pub(super) fn row_question(&self, line: &AgentLine) -> Option<gpui::Div> {
        let asks = design::current().ask_on_row && line.row.status == SidebarStatus::NeedsYou;
        let words = asks.then(|| question_of(self, &line.row.identity))?;
        (!words.is_empty()).then(|| {
            div()
                .text_points(text::BASE)
                .text_color(rgb(color::TEXT))
                .line_clamp(2)
                .text_ellipsis()
                .child(words)
        })
    }
}

#[cfg(test)]
#[path = "need_tests.rs"]
mod tests;
