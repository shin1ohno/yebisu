//! Helper agents drawn under the agent that started them, with a button that
//! folds them away. The rules are in `yebisu_parity::family`; this file gives
//! it the hosts' terminals and draws what it arranged. A helper is the same
//! row as any agent, so its tap, menu and swipes are the same.
use super::{
    AgentIdentity, AgentRow, SidebarState,
    agent_icon::AgentIcon,
    grouping,
    icons::Icon,
    model::{AgentLine, HostEntry},
};
use crate::{
    app::Smoke,
    hosts::HostName,
    settings::agent_groups::AgentGroups,
    shell::{
        HerdrKind, filter,
        herdr2_frame::session::split_pane_identity,
        sidebar_status::SidebarStatus,
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::collections::{BTreeSet, HashMap};
use yebisu_parity::family::{Member, arrange};

/// Each level is drawn this much further in, up to `LEVELS` of them.
const STEP: f32 = metric::SIDE;
const LEVELS: usize = 3;

/// One row of AGENTS as drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FamilyRow {
    pub(crate) line: AgentLine,
    /// 0 for a row of its own, 1 for a helper of that row, and so on.
    pub(crate) depth: usize,
    /// The last helper of its parent.
    pub(crate) last: bool,
    /// How many helpers are below it, folded away or not.
    pub(crate) helpers: usize,
    pub(crate) folded: bool,
    /// The most urgent status among them.
    pub(crate) helper_status: Option<SidebarStatus>,
}

/// AGENTS for a query: `lines` are all agents in the sidebar's order. A
/// parent stays while one of its helpers matches, and a query shows helpers
/// that are folded away.
pub(super) fn families(
    hosts: &[HostEntry],
    lines: Vec<AgentLine>,
    (query, host_text): (&str, &dyn Fn(&str) -> String),
    state: &SidebarState,
) -> Vec<FamilyRow> {
    let known: HashMap<_, _> = hosts
        .iter()
        .flat_map(|host| {
            let own = |pane| (host.host.as_str(), host.kind, pane);
            host.terminals
                .iter()
                .map(move |terminal| (own(terminal.pane.as_str()), terminal))
        })
        .collect();
    let agents = lines.len();
    let mut lines = lines;
    // A plain shell has a row only under the agent that started it.
    for host in hosts {
        for terminal in &host.terminals {
            if terminal.status == SidebarStatus::NoStatus && terminal.parent.is_some() {
                let identity = AgentIdentity {
                    host: host.host.clone(),
                    kind: host.kind,
                    pane: terminal.pane.clone(),
                };
                lines.push(AgentLine {
                    shown: terminal.label().to_owned(),
                    space: terminal.space.clone(),
                    space_id: None,
                    tab_name: None,
                    notes: Default::default(),
                    row: AgentRow {
                        name: terminal.label().to_owned(),
                        tab: terminal.tab,
                        status: terminal.status,
                        received: 0,
                        icon: AgentIcon::from_app(Some(&terminal.program)),
                        identity,
                    },
                });
            }
        }
    }
    let mut scopes = HashMap::new();
    let members: Vec<Member> = lines
        .iter()
        .map(|line| {
            let id = &line.row.identity;
            let session = match id.kind {
                HerdrKind::Herdr1 => "",
                HerdrKind::Herdr2 => split_pane_identity(&id.pane).0,
            };
            let next = scopes.len();
            let scope = *scopes
                .entry((id.host.as_str(), id.kind, session))
                .or_insert(next);
            let terminal = known.get(&(id.host.as_str(), id.kind, id.pane.as_str()));
            Member {
                scope,
                address: id.pane.clone(),
                parent: terminal.and_then(|terminal| terminal.parent.clone()),
                mark: line.row.status.mark(),
            }
        })
        .collect();
    let words = || filter::words(hosts, host_text);
    let kept = kept(&lines, &members, words, query);
    let order: Vec<usize> = (0..agents)
        .filter(|index| kept.as_ref().is_none_or(|kept| kept.contains(index)))
        .collect();
    let boot = |id: &AgentIdentity| {
        hosts
            .iter()
            .find(|host| host.host == id.host && host.kind == id.kind)
            .map_or("", |host| host.boot.as_str())
    };
    let pinned = |index: usize| {
        let id = &lines[index].row.identity;
        state.is_agent_pinned(id, boot(id))
    };
    let folded = |index: usize| kept.is_none() && state.folded.contains(&lines[index].row.identity);
    arrange(&order, &members, &pinned, &folded)
        .into_iter()
        .filter(|row| kept.as_ref().is_none_or(|kept| kept.contains(&row.index)))
        .map(|row| FamilyRow {
            line: lines[row.index].clone(),
            depth: row.depth,
            last: row.last.last().copied().unwrap_or(true),
            helpers: row.helpers,
            folded: row.folded,
            helper_status: row.helper_mark.map(SidebarStatus::of),
        })
        .collect()
}

/// AGENTS under the headings of Settings › Sidebar: a helper stays under the
/// agent that started it, whatever heading its own row would have.
pub(super) fn grouped(
    rows: Vec<FamilyRow>,
    by: AgentGroups,
    hosts: &[HostEntry],
    name: impl Fn(&str) -> HostName,
) -> Vec<(Option<String>, Vec<FamilyRow>)> {
    let mut families = HashMap::<AgentIdentity, Vec<FamilyRow>>::new();
    let mut tops = Vec::new();
    for row in rows {
        if row.depth == 0 || tops.is_empty() {
            tops.push(row.line.clone());
        }
        if let Some(top) = tops.last() {
            let family = families.entry(top.row.identity.clone()).or_default();
            family.push(row);
        }
    }
    grouping::group(tops, by, hosts, name)
        .into_iter()
        .map(|(heading, tops)| {
            let rows = tops
                .iter()
                .filter_map(|top| families.remove(&top.row.identity))
                .flatten()
                .collect();
            (heading, rows)
        })
        .collect()
}

/// The lines a query leaves and every parent of one; `None` without a query.
fn kept<'a>(
    lines: &[AgentLine],
    members: &[Member],
    words: impl FnOnce() -> filter::Words<'a>,
    query: &str,
) -> Option<BTreeSet<usize>> {
    if query.trim().is_empty() {
        return None;
    }
    let mut kept = BTreeSet::new();
    let words = words();
    for (index, line) in lines.iter().enumerate() {
        if filter::matches_line(line, &words, query) {
            kept.insert(index);
            kept.extend(yebisu_parity::family::ancestors(members, index));
        }
    }
    Some(kept)
}

impl SidebarState {
    /// Folds the helpers of an agent away, or shows them again.
    pub(crate) fn toggle_family(&mut self, id: &AgentIdentity) {
        if !self.folded.remove(id) {
            self.folded.insert(id.clone());
        }
    }
}

/// What the fold button says: its helpers, and what one of them waits for.
fn fold_label(row: &FamilyRow) -> String {
    let count = match row.helpers {
        1 => "1 helper".to_owned(),
        count => format!("{count} helpers"),
    };
    let verb = if row.folded { "Show" } else { "Hide" };
    let urgent = row
        .helper_status
        .and_then(|status| status.mark().spoken())
        .map(|words| format!(", at least one {words}"))
        .unwrap_or_default();
    format!("{verb} {count} of {}{urgent}", row.line.shown)
}

impl Smoke {
    /// An AGENTS row at its level, with the button that folds its helpers.
    pub(super) fn family_row(
        &self,
        row: &FamilyRow,
        host: &HostEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mark = self.agents_row_mark(&row.line.row.identity);
        let agent = self.agent_row(&row.line, host, mark, cx);
        if row.depth == 0 && row.helpers == 0 {
            return agent;
        }
        let id = row.line.row.identity.clone();
        let indent = row.depth.min(LEVELS) as f32 * STEP;
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .pl(px(indent))
            .when(row.depth > 0, |line| line.child(branch(indent, row.last)))
            .child(div().flex_1().min_w_0().child(agent))
            .when(row.helpers > 0, |line| line.child(self.fold(row, id, cx)))
            .into_any_element()
    }

    fn fold(&self, row: &FamilyRow, id: AgentIdentity, cx: &mut Context<Self>) -> AnyElement {
        let name = format!("sidebar-fold-{}-{}", id.host, id.pane.escape_default());
        let selector = name.clone();
        let ink = match row.helper_status {
            Some(status) if row.folded => status.dot_color(),
            _ => color::MUTED,
        };
        let arrow = if row.folded { Icon::Right } else { Icon::Down };
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(fold_label(row))
            .aria_expanded(!row.folded)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(metric::SEGMENT_INSET))
            .min_w(px(metric::TOUCH))
            .h(px(metric::TOUCH))
            .pr(px(metric::INLINE_GAP))
            .text_points(text::SMALL)
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(ink))
            .child(arrow.draw(ink))
            .when(row.folded, |button| button.child(row.helpers.to_string()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shell.sidebar.toggle_family(&id);
                this.save_recents(cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

/// The line from a parent down to its helper.
fn branch(indent: f32, last: bool) -> AnyElement {
    let elbow = div()
        .absolute()
        .left(px(indent))
        .top_0()
        .h_1_2()
        .w(px(metric::INLINE_GAP))
        .border_l_1()
        .border_b_1()
        .border_color(rgb(color::SLATE));
    div()
        .absolute()
        .inset_0()
        .child(elbow)
        .when(!last, |lines| {
            lines.child(
                div()
                    .absolute()
                    .left(px(indent))
                    .top_0()
                    .h_full()
                    .w(px(metric::LINE))
                    .bg(rgb(color::SLATE)),
            )
        })
        .into_any_element()
}

#[cfg(test)]
#[path = "family_rows_tests.rs"]
mod tests;
