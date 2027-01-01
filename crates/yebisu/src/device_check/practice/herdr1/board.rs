//! Workspaces, tabs and panes of a Herdr 1 practice host, and the commands
//! that change them. `Herdr1` runs the programs in the panes.
use super::{
    super::arrange::{Agent, Plan, State},
    tree::{Direction, Node},
};
use serde_json::Value;
use sheprd_client::protocol::{
    AgentStatus, ClientShellAgent, ClientShellPane, ClientShellSnapshot, ClientShellTab,
    ClientShellWorkspace,
};
use std::collections::BTreeMap;

/// The commands that change the board.
pub(super) const COMMANDS: [&str; 18] = [
    // keep-sorted start
    "pane.close",
    "pane.focus",
    "pane.focus_direction",
    "pane.rename",
    "pane.resize",
    "pane.split",
    "pane.swap",
    "pane.zoom",
    "tab.close",
    "tab.create",
    "tab.focus",
    "tab.move",
    "tab.rename",
    "workspace.close",
    "workspace.create",
    "workspace.focus",
    "workspace.rename",
    // keep-sorted end
    "client_shell.surface.set",
];

const CWD: &str = "/practice";

struct Name {
    text: String,
    /// The user chose it.
    own: bool,
}

pub(super) struct Tab {
    id: String,
    name: Name,
    pub(super) root: Node,
    pub(super) focused: String,
    pub(super) zoomed: bool,
}

struct Space {
    id: String,
    name: Name,
    tabs: Vec<Tab>,
    active: usize,
}

/// An agent that runs in a pane.
struct Working {
    agent: Agent,
    state: State,
    /// The board's count of changes when it took this state.
    seq: u64,
}

pub(super) struct Board {
    spaces: Vec<Space>,
    active: usize,
    pane_names: BTreeMap<String, String>,
    agents: Vec<Working>,
    /// How often an agent changed its state.
    changes: u64,
    /// The numbers of the next pane, tab and workspace; none is used twice.
    next: [u32; 3],
}

/// What a command did to the panes.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Changed {
    pub(super) opened: Option<String>,
    pub(super) closed: Vec<String>,
}

/// Why a command did nothing: the daemon's error code.
pub(super) type Refusal = &'static str;

impl Board {
    /// Two workspaces with one tab each: `p1` in front, `p2` behind.
    pub(super) fn new() -> Self {
        let mut board = Self {
            spaces: Vec::new(),
            active: 0,
            pane_names: BTreeMap::new(),
            agents: Vec::new(),
            changes: 0,
            next: [1; 3],
        };
        board.add_space("練習 1");
        board.add_space("練習 2");
        board.active = 0;
        board
    }

    /// The board of `plan`, with the first pane in front.
    pub(super) fn arranged(plan: &Plan) -> Self {
        let tabs = plan.spaces.iter().map(|space| space.tabs.len());
        let panes = plan.spaces.iter().flat_map(|space| &space.tabs);
        let count = |all: usize| u32::try_from(all).unwrap_or(u32::MAX) + 1;
        let next = [
            count(panes.map(|tab| tab.panes.len()).sum()),
            count(tabs.sum()),
            count(plan.spaces.len()),
        ];
        let name = |text: &str, own: bool| Name {
            text: text.to_owned(),
            own,
        };
        let tab = |tab: &super::super::arrange::Tab| Tab {
            id: tab.id.clone(),
            name: name(&tab.name, tab.own),
            root: Node::arranged(&tab.panes),
            focused: tab.panes.first().cloned().unwrap_or_default(),
            zoomed: false,
        };
        let spaces = plan.spaces.iter().zip(1..).map(|(space, number)| Space {
            id: format!("w{number}"),
            name: name(&space.name, space.own),
            tabs: space.tabs.iter().map(tab).collect(),
            active: 0,
        });
        let agents = plan.agents.iter().zip(1..).map(|(agent, seq)| Working {
            agent: agent.clone(),
            state: State::Idle,
            seq,
        });
        Self {
            spaces: spaces.collect(),
            active: 0,
            pane_names: plan.pane_names.clone(),
            changes: plan.agents.len() as u64,
            agents: agents.collect(),
            next,
        }
    }

    /// Gives the agent of `pane` a state and returns the one before. A pane
    /// without an agent gets one.
    pub(super) fn set_agent(&mut self, pane: &str, state: State) -> Result<Option<State>, Refusal> {
        self.holding(pane)?;
        self.changes += 1;
        let seq = self.changes;
        let known = self.agents.iter_mut().find(|one| one.agent.pane == pane);
        if let Some(one) = known {
            one.seq = seq;
            return Ok(Some(std::mem::replace(&mut one.state, state)));
        }
        let agent = super::acts::another(pane, self.agents.len());
        self.agents.push(Working { agent, state, seq });
        Ok(None)
    }

    pub(super) fn agent_name(&self, pane: &str) -> Option<String> {
        let agent = self.agents.iter().find(|one| one.agent.pane == pane)?;
        Some(agent.agent.kind.to_owned())
    }

    /// The workspace and the tab of a pane.
    pub(super) fn place_of(&self, pane: &str) -> Option<(String, String)> {
        let (space, tab) = self.holding(pane).ok()?;
        let space = &self.spaces[space];
        Some((space.id.clone(), space.tabs[tab].id.clone()))
    }

    /// Moves the focus to the pane after this one, from the last to the first.
    pub(super) fn focus_next(&mut self) {
        let panes = self.panes();
        let at = panes.iter().position(|pane| Some(*pane) == self.focused());
        let next = at.and_then(|at| panes.get((at + 1) % panes.len()));
        if let Some(next) = next.map(|pane| (*pane).to_owned()) {
            // It is one of the board's own.
            let _ = self.focus_pane(&next);
        }
    }

    /// What of a tab or a workspace needs the user most.
    fn status<'a>(&self, panes: impl Iterator<Item = &'a str>) -> AgentStatus {
        let panes: Vec<&str> = panes.collect();
        let states = (self.agents.iter())
            .filter(|one| panes.contains(&one.agent.pane.as_str()))
            .map(|one| one.state);
        let urgency = |state: &State| match state {
            State::Blocked => 3,
            State::Done => 2,
            State::Working => 1,
            State::Idle => 0,
        };
        states
            .max_by_key(urgency)
            .map_or(AgentStatus::Unknown, status)
    }

    fn number(&mut self, kind: usize) -> u32 {
        let number = self.next[kind];
        self.next[kind] += 1;
        number
    }

    fn new_tab(&mut self) -> Tab {
        let pane = format!("p{}", self.number(0));
        let number = self.number(1);
        Tab {
            id: format!("t{number}"),
            name: Name {
                text: format!("t{number}"),
                own: false,
            },
            root: Node::Pane(pane.clone()),
            focused: pane,
            zoomed: false,
        }
    }

    fn add_space(&mut self, name: &str) -> String {
        let tab = self.new_tab();
        let pane = tab.focused.clone();
        let number = self.number(2);
        self.spaces.push(Space {
            id: format!("w{number}"),
            name: Name {
                text: name.to_owned(),
                own: false,
            },
            tabs: vec![tab],
            active: 0,
        });
        pane
    }

    /// The tab in front; `None` once every workspace is closed.
    pub(super) fn tab(&self) -> Option<&Tab> {
        let space = self.spaces.get(self.active)?;
        space.tabs.get(space.active)
    }

    pub(super) fn focused(&self) -> Option<&str> {
        self.tab().map(|tab| tab.focused.as_str())
    }

    pub(super) fn panes(&self) -> Vec<&str> {
        let tabs = self.spaces.iter().flat_map(|space| &space.tabs);
        tabs.flat_map(|tab| tab.root.panes()).collect()
    }

    /// The workspace and tab, by position, for which `is` holds.
    fn find(&self, is: impl Fn(&Tab) -> bool) -> Option<(usize, usize)> {
        self.spaces.iter().enumerate().find_map(|(index, space)| {
            let tab = space.tabs.iter().position(&is)?;
            Some((index, tab))
        })
    }

    fn holding(&self, pane: &str) -> Result<(usize, usize), Refusal> {
        self.find(|tab| tab.root.panes().contains(&pane))
            .ok_or("pane_not_found")
    }

    fn show(&mut self, (space, tab): (usize, usize)) {
        self.active = space;
        self.spaces[space].active = tab;
    }

    pub(super) fn focus_pane(&mut self, pane: &str) -> Result<(), Refusal> {
        let place = self.holding(pane)?;
        self.show(place);
        let tab = &mut self.spaces[place.0].tabs[place.1];
        if tab.focused != pane {
            pane.clone_into(&mut tab.focused);
            // Herdr shows a pane that gets the focus, so a zoom ends.
            tab.zoomed = false;
        }
        Ok(())
    }

    /// Runs one of `COMMANDS`.
    pub(super) fn apply(&mut self, method: &str, params: &Value) -> Result<Changed, Refusal> {
        let text = |key: &str| params[key].as_str().unwrap_or_default();
        let direction = || Direction::parse(text("direction")).ok_or("invalid_params");
        let mut changed = Changed::default();
        match method {
            "client_shell.surface.set" => {}
            "workspace.create" => {
                let name = format!("練習 {}", self.next[2]);
                changed.opened = Some(self.add_space(&name));
                if params["focus"] != false {
                    self.active = self.spaces.len() - 1;
                }
            }
            "workspace.focus" => self.active = self.space(text("workspace_id"))?,
            "workspace.rename" => {
                let space = self.space(text("workspace_id"))?;
                let number = space + 1;
                rename(&mut self.spaces[space].name, text("label"), || {
                    format!("練習 {number}")
                });
            }
            "workspace.close" => {
                let space = self.space(text("workspace_id"))?;
                changed.closed = self.remove_space(space);
            }
            "tab.create" => {
                let space = self.space(text("workspace_id"))?;
                let tab = self.new_tab();
                changed.opened = Some(tab.focused.clone());
                let tabs = &mut self.spaces[space].tabs;
                tabs.push(tab);
                let last = tabs.len() - 1;
                if params["focus"] != false {
                    self.show((space, last));
                }
            }
            "tab.focus" => {
                let place = self.tab_place(text("tab_id"))?;
                self.show(place);
            }
            "tab.rename" => {
                let (space, tab) = self.tab_place(text("tab_id"))?;
                let tab = &mut self.spaces[space].tabs[tab];
                let id = tab.id.clone();
                rename(&mut tab.name, text("label"), || id);
            }
            "tab.move" => {
                let (space, from) = self.tab_place(text("tab_id"))?;
                let space = &mut self.spaces[space];
                // The index counts the moving tab still in its place.
                let to = params["insert_index"].as_u64().ok_or("invalid_params")?;
                let to = usize::try_from(to).unwrap_or(usize::MAX);
                let to = to.min(space.tabs.len());
                let to = if to > from { to - 1 } else { to };
                let shown = space.tabs[space.active].id.clone();
                let tab = space.tabs.remove(from);
                space.tabs.insert(to, tab);
                let shown = space.tabs.iter().position(|tab| tab.id == shown);
                space.active = shown.unwrap_or(0);
            }
            "tab.close" => {
                let place = self.tab_place(text("tab_id"))?;
                changed.closed = self.remove_tab(place);
            }
            "pane.focus" => self.focus_pane(text("pane_id"))?,
            "pane.focus_direction" => {
                let (space, tab) = self.holding(text("pane_id"))?;
                let root = &self.spaces[space].tabs[tab].root;
                // At the edge the focus stays, as Herdr's does.
                if let Some(next) = root.neighbour(text("pane_id"), direction()?) {
                    self.focus_pane(&next)?;
                }
            }
            "pane.split" => {
                let target = text("target_pane_id");
                let place = self.holding(target)?;
                let down = direction()? == Direction::Down;
                let new = format!("p{}", self.number(0));
                let tab = &mut self.spaces[place.0].tabs[place.1];
                tab.root.split(target, &new, down);
                tab.zoomed = false;
                if params["focus"] != false {
                    self.focus_pane(&new)?;
                }
                changed.opened = Some(new);
            }
            "pane.zoom" => {
                let (space, tab) = self.holding(text("pane_id"))?;
                let tab = &mut self.spaces[space].tabs[tab];
                tab.zoomed = match text("mode") {
                    "on" => true,
                    "off" => false,
                    _ => !tab.zoomed,
                };
                if tab.zoomed {
                    text("pane_id").clone_into(&mut tab.focused);
                }
            }
            "pane.close" => changed.closed = self.close_pane(text("pane_id"))?,
            "pane.rename" => {
                self.holding(text("pane_id"))?;
                let (pane, label) = (text("pane_id").to_owned(), text("label"));
                if label.is_empty() {
                    self.pane_names.remove(&pane);
                } else {
                    self.pane_names.insert(pane, label.to_owned());
                }
            }
            "pane.resize" => {
                let (space, tab) = self.holding(text("pane_id"))?;
                let root = &mut self.spaces[space].tabs[tab].root;
                root.resize(text("pane_id"), direction()?);
            }
            "pane.swap" => {
                let (space, tab) = self.holding(text("pane_id"))?;
                let root = &mut self.spaces[space].tabs[tab].root;
                if let Some(other) = root.neighbour(text("pane_id"), direction()?) {
                    root.swap(text("pane_id"), &other);
                }
            }
            _ => return Err("method_not_found"),
        }
        Ok(changed)
    }

    fn space(&self, id: &str) -> Result<usize, Refusal> {
        let found = self.spaces.iter().position(|space| space.id == id);
        found.ok_or("workspace_not_found")
    }

    fn tab_place(&self, id: &str) -> Result<(usize, usize), Refusal> {
        self.find(|tab| tab.id == id).ok_or("tab_not_found")
    }

    /// Closes a pane; the last one of a tab takes the tab with it, and the
    /// last tab its workspace. Returns every pane that went.
    pub(super) fn close_pane(&mut self, pane: &str) -> Result<Vec<String>, Refusal> {
        let place = self.holding(pane)?;
        let tab = &mut self.spaces[place.0].tabs[place.1];
        let panes = tab.root.panes();
        let at = panes.iter().position(|id| *id == pane).unwrap_or(0);
        let Some(next) = panes.get(if at == 0 { 1 } else { at - 1 }) else {
            return Ok(self.remove_tab(place));
        };
        let next = (*next).to_owned();
        let root = std::mem::replace(&mut tab.root, Node::Pane(next.clone()));
        tab.root = root.without(pane).unwrap_or(Node::Pane(next.clone()));
        tab.zoomed = false;
        if tab.focused == pane {
            tab.focused = next;
        }
        Ok(self.forget(vec![pane]))
    }

    fn remove_tab(&mut self, (space, tab): (usize, usize)) -> Vec<String> {
        let own = &mut self.spaces[space];
        if own.tabs.len() == 1 {
            return self.remove_space(space);
        }
        let gone = own.tabs.remove(tab);
        if own.active > tab || own.active == own.tabs.len() {
            own.active -= 1;
        }
        self.forget(gone.root.panes())
    }

    fn remove_space(&mut self, space: usize) -> Vec<String> {
        let gone = self.spaces.remove(space);
        if self.active > space || self.active == self.spaces.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.forget(gone.tabs.iter().flat_map(|tab| tab.root.panes()).collect())
    }

    fn forget(&mut self, panes: Vec<&str>) -> Vec<String> {
        for pane in &panes {
            self.pane_names.remove(*pane);
            self.agents.retain(|one| one.agent.pane != *pane);
        }
        panes.into_iter().map(str::to_owned).collect()
    }

    pub(super) fn snapshot(&self, boot: &str, revision: u64) -> ClientShellSnapshot {
        let mut snapshot = ClientShellSnapshot {
            boot_id: boot.to_owned(),
            revision,
            config_diagnostic: None,
            product_announcement: None,
            update_available: None,
            update_install_command: String::new(),
            server_keybindings_toml: None,
            latest_release_notes_available: false,
            integration_updates_available: false,
            worktree_directory: CWD.to_owned(),
            release_notes: None,
            focused_workspace_id: None,
            focused_tab_id: None,
            focused_pane_id: self.focused().map(str::to_owned),
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: String::new(),
            agent_view_label: None,
            agent_order: Vec::new(),
            workspaces: Vec::new(),
            tabs: Vec::new(),
            panes: Vec::new(),
            agents: Vec::new(),
            commands: Vec::new(),
        };
        for (index, space) in self.spaces.iter().enumerate() {
            let front = index == self.active;
            if front {
                snapshot.focused_workspace_id = Some(space.id.clone());
            }
            snapshot.workspaces.push(ClientShellWorkspace {
                workspace_id: space.id.clone(),
                active_tab_id: space.tabs[space.active].id.clone(),
                new_workspace_cwd: CWD.to_owned(),
                number: index + 1,
                label: space.name.text.clone(),
                custom_label: space.name.own,
                branch: None,
                git_ahead_behind: None,
                tokens: Vec::new(),
                worktree: None,
                focused: front,
                agent_status: self.status(space.tabs.iter().flat_map(|tab| tab.root.panes())),
            });
            for (number, tab) in space.tabs.iter().enumerate() {
                let front = front && number == space.active;
                if front {
                    snapshot.focused_tab_id = Some(tab.id.clone());
                }
                snapshot.tabs.push(ClientShellTab {
                    tab_id: tab.id.clone(),
                    workspace_id: space.id.clone(),
                    number: number + 1,
                    label: tab.name.text.clone(),
                    custom_label: tab.name.own,
                    zoomed: tab.zoomed,
                    focused: front,
                    agent_status: self.status(tab.root.panes().into_iter()),
                });
                for pane in tab.root.panes() {
                    snapshot.panes.push(ClientShellPane {
                        pane_id: pane.to_owned(),
                        workspace_id: space.id.clone(),
                        tab_id: tab.id.clone(),
                        label: self.pane_names.get(pane).cloned(),
                        cwd: Some(CWD.to_owned()),
                        foreground_cwd: Some(CWD.to_owned()),
                        focused: front && tab.focused == pane,
                        right_click_passthrough: false,
                    });
                    let working = self.agents.iter().find(|one| one.agent.pane == pane);
                    snapshot.agents.extend(working.map(|one| ClientShellAgent {
                        pane_id: pane.to_owned(),
                        workspace_id: space.id.clone(),
                        tab_id: tab.id.clone(),
                        name: Some(one.agent.name.clone()),
                        display_agent: Some(one.agent.kind_shown.to_owned()),
                        agent: Some(one.agent.kind.to_owned()),
                        title: None,
                        terminal_title: None,
                        terminal_title_stripped: None,
                        agent_status: status(one.state),
                        state_change_seq: one.seq,
                        state_labels: match one.state {
                            State::Blocked => {
                                vec![("blocked".to_owned(), "返事を待っています".to_owned())]
                            }
                            _ => Vec::new(),
                        },
                        tokens: Vec::new(),
                        focused: front && tab.focused == pane,
                    }));
                }
            }
        }
        snapshot.agent_order = (snapshot.agents.iter())
            .map(|agent| agent.pane_id.clone())
            .collect();
        snapshot
    }
}

impl Tab {
    pub(super) fn holds(&self, pane: &str) -> bool {
        self.root.panes().contains(&pane)
    }
}

fn status(state: State) -> AgentStatus {
    match state {
        State::Idle => AgentStatus::Idle,
        State::Working => AgentStatus::Working,
        State::Blocked => AgentStatus::Blocked,
        State::Done => AgentStatus::Done,
    }
}

/// An empty label gives the automatic name back.
fn rename(name: &mut Name, label: &str, automatic: impl FnOnce() -> String) {
    *name = Name {
        own: !label.is_empty(),
        text: if label.is_empty() {
            automatic()
        } else {
            label.to_owned()
        },
    };
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
