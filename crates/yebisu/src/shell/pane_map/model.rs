//! What the maps are made of: the tree (Herdr 2) or the last cell rects
//! (Herdr 1) of each tab, and the status of the terminal in each pane.
use crate::{
    app::Smoke,
    board::snapshot,
    core::{DocRows, SessionInfo, TabInfo},
    shell::{
        HerdrKind,
        herdr2_frame::{CoreStatus, core_status_to_sidebar, session::space_identity},
        sidebar_status::from_agent_status,
    },
    terminal_view::TerminalView,
};
use sheprd_client::protocol::{ClientShellSnapshot, PaneSurfaceFrame};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use yebisu_parity::{
    layout_memory::LayoutMemory,
    map::{MapSource, MapSpec, Mark, TabMap, tab_map},
    pane_tree::Node,
    rect::PaneRect,
};

/// How many tabs of a space its row draws; the others are a number.
pub(crate) const SPACE_MAPS: usize = 3;

/// The layouts Herdr 1 tabs had when they were last on the screen: the
/// daemon sends rects for no other tab.
#[derive(Debug, Default)]
pub(crate) struct Layouts {
    memory: LayoutMemory,
    /// The surface read last, so a frame is read once.
    read: Option<Arc<PaneSurfaceFrame>>,
}

impl Layouts {
    /// Keeps the layout of the tab a coherent frame shows.
    pub(super) fn note(&mut self, snapshot: &ClientShellSnapshot, surface: &Arc<PaneSurfaceFrame>) {
        if self
            .read
            .as_ref()
            .is_some_and(|read| Arc::ptr_eq(read, surface))
        {
            return;
        }
        self.read = Some(surface.clone());
        let Some(tab) = snapshot
            .focused_tab_id
            .as_ref()
            .and_then(|id| snapshot.tabs.iter().find(|tab| &tab.tab_id == id))
        else {
            return;
        };
        let rects = panes_of(snapshot, &tab.tab_id)
            .into_iter()
            .map(|id| {
                let pane = surface.panes.iter().find(|pane| pane.pane_id == id)?;
                let rect = PaneRect {
                    x: pane.rect.x,
                    y: pane.rect.y,
                    cols: pane.rect.width,
                    rows: pane.rect.height,
                };
                Some((id, rect))
            })
            .collect::<Option<Vec<_>>>();
        if let Some(rects) = rects
            && let Err(error) =
                self.memory
                    .remember(&snapshot.boot_id, &tab.tab_id, &rects, tab.zoomed)
        {
            tracing::debug!(%error, tab = %tab.tab_id, "Herdr 1 layout not kept");
        }
    }
}

/// The panes of a Herdr 1 tab in its order.
fn panes_of(snapshot: &ClientShellSnapshot, tab: &str) -> Vec<String> {
    snapshot
        .panes
        .iter()
        .filter(|pane| pane.tab_id == tab)
        .map(|pane| pane.pane_id.clone())
        .collect()
}

/// The status of each terminal of one list by its address.
pub(super) struct Marks(HashMap<String, Mark>);

impl Marks {
    pub(super) fn of(statuses: &[CoreStatus]) -> Self {
        Self(
            statuses
                .iter()
                .map(|entry| {
                    let mark = core_status_to_sidebar(Some(entry)).mark();
                    (entry.address.clone(), mark)
                })
                .collect(),
        )
    }

    pub(super) fn get(&self, address: &str) -> Mark {
        self.0.get(address).copied().unwrap_or(Mark::NoStatus)
    }
}

/// The map of a Herdr 2 tab. `real` is the size a tab is drawn at, in
/// points, for the panes whose size is fixed in points.
pub(super) fn herdr2_map(
    tab: &TabInfo,
    marks: &Marks,
    real: Option<(f32, f32)>,
    spec: MapSpec,
) -> TabMap {
    let mark = |address: &str| marks.get(address);
    match tab.layout().filter(|_| !tab.protected) {
        Some(root) => {
            let source = MapSource::Tree {
                root: &root,
                real,
                focused: tab.focused_pane,
                zoomed: tab.zoomed,
            };
            tab_map(&source, &mark, spec)
        }
        None => tab_map(&MapSource::Unknown { panes: &tab.panes }, &mark, spec),
    }
}

/// The map of a Herdr 1 tab, from the frame on the screen or the last one
/// that showed the tab.
pub(super) fn herdr1_map(
    snapshot: &ClientShellSnapshot,
    layouts: &Layouts,
    tab: &str,
    spec: MapSpec,
) -> TabMap {
    let panes = panes_of(snapshot, tab);
    let mark = |id: &str| {
        snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == id)
            .map_or(Mark::NoStatus, |agent| {
                from_agent_status(agent.agent_status).mark()
            })
    };
    // In its own tab one pane has the focus, whether or not the tab has it.
    let focused = panes
        .iter()
        .position(|id| snapshot.focused_pane_id.as_ref() == Some(id))
        .or_else(|| {
            panes.iter().position(|id| {
                snapshot
                    .panes
                    .iter()
                    .any(|pane| pane.focused && &pane.pane_id == id)
            })
        })
        .unwrap_or(usize::MAX);
    if let [only] = panes.as_slice() {
        let source = MapSource::Tree {
            root: &Node::leaf(only),
            real: None,
            focused: 0,
            zoomed: false,
        };
        return tab_map(&source, &mark, spec);
    }
    let zoomed = snapshot
        .tabs
        .iter()
        .any(|known| known.tab_id == tab && known.zoomed);
    match layouts.memory.recall(&snapshot.boot_id, tab, &panes) {
        Some(rects) => {
            let source = MapSource::Rects {
                panes: &rects,
                focused,
                zoomed,
            };
            tab_map(&source, &mark, spec)
        }
        None => tab_map(&MapSource::Unknown { panes: &panes }, &mark, spec),
    }
}

/// The maps a space row draws, and how many of its tabs they leave out.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpaceMaps {
    pub(crate) maps: Vec<TabMap>,
    pub(crate) more: usize,
}

impl SpaceMaps {
    fn new(tabs: usize, map: impl FnMut(usize) -> TabMap) -> Self {
        Self {
            maps: (0..tabs.min(SPACE_MAPS)).map(map).collect(),
            more: tabs.saturating_sub(SPACE_MAPS),
        }
    }
}

/// The maps of every space row by its host, kind and id.
pub(crate) type HostMaps = BTreeMap<(String, HerdrKind, String), SpaceMaps>;

fn session_maps(session: &SessionInfo, marks: &Marks, add: &mut impl FnMut(String, SpaceMaps)) {
    let maps = |tabs: &[TabInfo]| {
        SpaceMaps::new(tabs.len(), |index| {
            herdr2_map(&tabs[index], marks, None, MapSpec::MINI)
        })
    };
    match &session.doc {
        None => add(session.name.clone(), maps(&session.tabs)),
        Some(doc) => {
            if let DocRows::Readable(spaces) = &doc.state {
                for space in spaces {
                    add(space_identity(&space.id), maps(&space.tabs));
                }
            }
            // The iPad-only tabs keep their panes but not how they were
            // split, unless they are the ones drawn.
            let own = if doc.selected.is_none() {
                maps(&session.tabs)
            } else {
                SpaceMaps::new(doc.local.len(), |index| {
                    let panes = &doc.local[index];
                    let mark = |address: &str| marks.get(address);
                    tab_map(&MapSource::Unknown { panes }, &mark, MapSpec::MINI)
                })
            };
            add(session.name.clone(), own);
        }
    }
}

impl Smoke {
    /// Keeps the layout the Herdr 1 terminal on the screen shows now.
    pub(super) fn note_layout(&mut self) {
        if self.terminal.core_mode {
            return;
        }
        if let Some((snapshot, surface)) = self.terminal.coherent_frame() {
            self.shell.pane_map.layouts.note(&snapshot, &surface);
        }
    }

    /// The map of each tab of `row_tabs`, in its order.
    pub(in crate::shell) fn tab_maps(&self) -> Vec<TabMap> {
        self.tab_maps_at(MapSpec::MINI)
    }

    pub(super) fn tab_maps_at(&self, spec: MapSpec) -> Vec<TabMap> {
        if self.terminal.core_mode {
            let marks = marks(&self.terminal);
            let real = self.drawn_points();
            return self
                .core_tabs()
                .iter()
                .map(|tab| herdr2_map(tab, &marks, real, spec))
                .collect();
        }
        let Some(snapshot) = snapshot(&self.terminal.live) else {
            return Vec::new();
        };
        snapshot
            .tabs
            .iter()
            .filter(|tab| Some(&tab.workspace_id) == snapshot.focused_workspace_id.as_ref())
            .map(|tab| herdr1_map(snapshot, &self.shell.pane_map.layouts, &tab.tab_id, spec))
            .collect()
    }

    /// The size of the frame on the screen, in points.
    pub(super) fn drawn_points(&self) -> Option<(f32, f32)> {
        let column = self.shell.single_pane.mailbox().latest()?;
        let frame = &self.terminal.live.surface.as_ref()?.frame;
        Some((
            f32::from(frame.width) * column.cell_width,
            f32::from(frame.height) * column.cell_height,
        ))
    }

    /// The maps of every space of every connected host.
    pub(in crate::shell) fn space_maps(&self) -> HostMaps {
        let mut maps = HostMaps::new();
        for view in self.board.terminals(&self.terminal) {
            let host = &view.reconnect.target;
            if host.is_empty() || !view.live.connected {
                continue;
            }
            if view.core_mode {
                let Some(core) = &view.core else {
                    continue;
                };
                for session in core.sessions(view.live.input_epoch) {
                    let marks = if session.name == core.name() {
                        marks(view)
                    } else {
                        Marks::of(&session.statuses)
                    };
                    session_maps(&session, &marks, &mut |space, drawn| {
                        maps.insert((host.clone(), HerdrKind::Herdr2, space), drawn);
                    });
                }
            } else if let Some(snapshot) = snapshot(&view.live) {
                for space in &snapshot.workspaces {
                    let tabs = snapshot
                        .tabs
                        .iter()
                        .filter(|tab| tab.workspace_id == space.workspace_id)
                        .collect::<Vec<_>>();
                    let layouts = &self.shell.pane_map.layouts;
                    let drawn = SpaceMaps::new(tabs.len(), |index| {
                        herdr1_map(snapshot, layouts, &tabs[index].tab_id, MapSpec::MINI)
                    });
                    let key = (host.clone(), HerdrKind::Herdr1, space.workspace_id.clone());
                    maps.insert(key, drawn);
                }
            }
        }
        maps
    }
}

/// The status of each terminal of the session a view shows.
pub(super) fn marks(view: &TerminalView) -> Marks {
    let statuses = view
        .core
        .as_ref()
        .and_then(crate::core::Session::statuses)
        .unwrap_or_default();
    Marks::of(&statuses)
}
