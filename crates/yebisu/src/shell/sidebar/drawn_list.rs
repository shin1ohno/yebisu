//! The Hosts view of the sidebar, built row by row: only the rows in sight
//! are drawn (`list_window`), so a list of hundreds costs what a screen does.
use super::{
    AGENT_ROW_HEIGHT,
    family_rows::{self, FamilyRow},
    model::HostEntry,
    view::AGENTS_HEADING,
};
use crate::{
    app::Smoke,
    shell::{
        herdr2_frame::machine_rows::{bounded, more_height},
        list_window::{ListView, ListWindow},
        rename::{RenameAnchor, RenameObject},
        sidebar_list::ListRow,
        space_groups::indented,
        style::{color, metric, text, weight},
        text_size::{TextPoints as _, line},
    },
};
use gpui::{AnyElement, Context, Pixels, div, prelude::*, px, rgb};

/// The line of a group's name at 100%.
const GROUP_LINE: f32 = 18.;

/// What AGENTS lists.
enum AgentsRow<'a> {
    Group(usize, String),
    Family(FamilyRow, &'a HostEntry),
}

fn group_height() -> Pixels {
    px(metric::TIGHT_GAP) + line(GROUP_LINE)
}

fn agents_heading() -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(metric::HEADING_ROW))
        .px(px(metric::SIDE))
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(color::MUTED))
        .child(AGENTS_HEADING)
        .relative()
        .mt(px(metric::HEADING_GAP))
        .child(div().font_weight(weight::MEDIUM).child("Needs you first"))
        // An inert place the agent-menu QA presses to dismiss a menu.
        .children(crate::qa_ax::mark(
            crate::qa_ax::ids::SIDEBAR_AGENTS_HEADING,
            AGENTS_HEADING,
        ))
        .into_any_element()
}

/// A heading inside AGENTS.
fn group_name(index: usize, name: String) -> AnyElement {
    div()
        .debug_selector(move || format!("sidebar-agent-group-{index}"))
        .flex_none()
        .h(group_height())
        .px(px(metric::SIDE))
        .pt(px(metric::TIGHT_GAP))
        .text_points(text::SMALL)
        .font_weight(weight::MEDIUM)
        .text_color(rgb(color::MUTED))
        .truncate()
        .child(name)
        .into_any_element()
}

impl Smoke {
    /// Hosts, spaces and forwards, then AGENTS, below the HOSTS heading.
    pub(super) fn hosts_and_agents(
        &self,
        view: ListView,
        rows: Vec<ListRow>,
        hosts: &[HostEntry],
        families: Vec<FamilyRow>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = &self.shell.sidebar;
        let rows: Vec<_> = bounded(rows)
            .into_iter()
            .map(|(row, more)| (row.height(state) + more_height(more), row, more))
            .collect();
        let agent_height = state.sidebar_row_height(AGENT_ROW_HEIGHT);
        let agents: Vec<_> = self
            .agents_rows(families, hosts)
            .into_iter()
            .map(|row| match row {
                AgentsRow::Group(..) => (f32::from(group_height()), row),
                AgentsRow::Family(..) => (agent_height, row),
            })
            .collect();
        let heading = if agents.is_empty() {
            0.
        } else {
            metric::HEADING_GAP + metric::HEADING_ROW
        };
        let length = metric::HEADING_ROW
            + rows.iter().map(|(height, ..)| height).sum::<f32>()
            + heading
            + agents.iter().map(|(height, _)| height).sum::<f32>();

        let mut drawn = ListWindow::new(view, length);
        drawn.past(metric::HEADING_ROW);
        let maps = self.space_maps();
        // The members a group still has below its row.
        let mut inside = 0;
        let mut first_forward = true;
        for (height, row, more) in rows {
            match row {
                ListRow::Host(host) => drawn.row(height, false, || self.host_row(&host, cx)),
                ListRow::Forward(forward) => {
                    let first = std::mem::take(&mut first_forward);
                    drawn.row(height, first, || self.forward_row(&forward, first, cx));
                }
                ListRow::Space(space) => {
                    let nested = inside > 0;
                    inside -= usize::from(nested);
                    // The row whose name is edited holds the field's place.
                    let object = RenameObject::Space(space.entry.id.clone());
                    let editing = self.shell.rename.editing(RenameAnchor::SpaceRow, &object);
                    if space.entry.current && !editing && !drawn.sees(height) {
                        // Where the row is, for `keep_space_in_view`.
                        drawn.row(height, true, || {
                            let probe = Self::current_space_probe(space.row_id(), cx);
                            let place = div().relative().flex_none().w_full().h(px(height));
                            place.child(probe).into_any_element()
                        });
                        continue;
                    }
                    let key = (space.host.clone(), space.kind, space.entry.id.clone());
                    drawn.row(height, editing, || {
                        indented(nested, self.space_row(&space, maps.get(&key), cx))
                    });
                }
                ListRow::Group(group) => {
                    inside = group.shown;
                    let object = RenameObject::Group(group.id);
                    let editing = self.shell.rename.editing(RenameAnchor::GroupRow, &object);
                    drawn.row(height, editing, || self.group_row(&group, cx));
                }
                ListRow::Machine(row) => {
                    drawn.row(height, false, || self.machine_row(&row, more, cx));
                }
            }
        }
        if heading > 0. {
            drawn.row(heading, true, agents_heading);
        }
        for (height, row) in agents {
            match row {
                AgentsRow::Group(index, name) => {
                    drawn.row(height, false, || group_name(index, name));
                }
                AgentsRow::Family(family, host) => {
                    let object = RenameObject::Pane(family.line.row.identity.pane.clone());
                    let editing = self.shell.rename.editing(RenameAnchor::AgentRow, &object);
                    drawn.row(height, editing, || self.family_row(&family, host, cx));
                }
            }
        }
        drawn.finish()
    }

    /// AGENTS under its groups, from the top.
    fn agents_rows<'a>(
        &self,
        families: Vec<FamilyRow>,
        hosts: &'a [HostEntry],
    ) -> Vec<AgentsRow<'a>> {
        let mut out = Vec::with_capacity(families.len());
        let by = self.shell.sidebar.agent_groups;
        let name = |host: &str| self.setup.host_name(host);
        let groups = family_rows::grouped(families, by, hosts, name);
        for (index, (name, rows)) in groups.into_iter().enumerate() {
            // One agent under its own name needs no heading.
            let alone = rows.len() == 1 && rows.first().map(|row| &row.line.shown) == name.as_ref();
            if let Some(name) = name.filter(|_| !alone) {
                out.push(AgentsRow::Group(index, name));
            }
            out.extend(rows.into_iter().filter_map(|family| {
                let id = &family.line.row.identity;
                let host = hosts
                    .iter()
                    .find(|h| h.host == id.host && h.kind == id.kind)?;
                Some(AgentsRow::Family(family, host))
            }));
        }
        out
    }
}
