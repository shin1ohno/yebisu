//! The spaces, tabs, panes and agents a gesture starts with. Both Herdrs build
//! the same plan in their own terms, so a gesture names `p3` or `t2` on either.
//!
//! The space in front gets the tabs, and its first tab the panes; every other
//! space and tab has one pane. Panes are numbered in that order: those of the
//! first tab, then one for each further tab, then one for each further space.
use super::{Error, marks};
use yebisu_check::catalog::Act;

/// More than this no plan of the device checks asks for, and an iPad shows no
/// more at once.
const SPACES: u8 = 6;
const TABS: u8 = 9;
const PANES: u8 = 4;
const AGENTS: u8 = 12;
/// What a pane keeps (`screen::HISTORY`).
pub(super) const LINES: u32 = super::screen::HISTORY as u32;
/// The names from this one on are longer than a sidebar is wide.
const LONG_FROM: usize = 3;

/// Kinds the app has an icon for, in turn, and how they write themselves.
const KINDS: [(&str, &str); 4] = [
    ("claude", "Claude"),
    ("codex", "Codex"),
    ("gemini", "Gemini"),
    ("opencode", "OpenCode"),
];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) spaces: Vec<Space>,
    /// The panes with an agent, in order.
    pub(super) agents: Vec<Agent>,
    /// Numbered lines above the prompt of every pane in front.
    pub(super) lines: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Space {
    pub(super) name: String,
    pub(super) tabs: Vec<Tab>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tab {
    /// `t1`, which is also its name.
    pub(super) id: String,
    pub(super) panes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Agent {
    pub(super) pane: String,
    pub(super) name: String,
    pub(super) kind: &'static str,
    pub(super) kind_shown: &'static str,
}

impl Plan {
    /// What `act` asks for, or why no host can start like that.
    pub(super) fn of(act: &Act) -> Option<Result<Self, Error>> {
        let Act::Arrange {
            spaces,
            tabs,
            panes,
            agents,
            lines,
            ..
        } = act
        else {
            return None;
        };
        let (spaces, tabs, panes, agents, lines) = (*spaces, *tabs, *panes, *agents, *lines);
        let refuse = |what| Some(Err(Error::Arrangement(what)));
        if !(1..=SPACES).contains(&spaces) {
            return refuse("1 to 6 spaces");
        }
        if !(1..=TABS).contains(&tabs) {
            return refuse("1 to 9 tabs");
        }
        if !(1..=PANES).contains(&panes) {
            return refuse("1 to 4 panes");
        }
        if agents > AGENTS || agents + 2 > spaces + tabs + panes {
            return refuse("at most 12 agents, and one in each pane");
        }
        if lines > LINES {
            return refuse("at most 12000 lines");
        }
        Some(Ok(Self::new(spaces, tabs, panes, agents, lines)))
    }

    fn new(spaces: u8, tabs: u8, panes: u8, agents: u8, lines: u32) -> Self {
        let (mut pane, mut tab) = (0, 0);
        let mut next_tab = |panes: u8| {
            tab += 1;
            Tab {
                id: format!("t{tab}"),
                panes: (0..panes)
                    .map(|_| {
                        pane += 1;
                        format!("p{pane}")
                    })
                    .collect(),
            }
        };
        let spaces: Vec<Space> = (1..=usize::from(spaces))
            .map(|number| Space {
                name: if number < LONG_FROM {
                    format!("練習 {number}")
                } else {
                    format!("練習 {number} 端まで入りきらない長い名前のスペース")
                },
                tabs: if number == 1 {
                    (1..=tabs)
                        .map(|tab| next_tab(if tab == 1 { panes } else { 1 }))
                        .collect()
                } else {
                    vec![next_tab(1)]
                },
            })
            .collect();
        let agents = spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| &tab.panes)
            .zip(1..=usize::from(agents))
            .map(|(pane, number)| Agent::new(pane, number))
            .collect();
        Self {
            spaces,
            agents,
            lines,
        }
    }

    /// What the shell of each pane prints before its prompt.
    pub(super) fn greetings(&self, host: &str) -> Vec<(String, Greeting)> {
        let tabs = self.spaces.iter().flat_map(|space| &space.tabs);
        tabs.enumerate()
            .flat_map(|(index, tab)| tab.panes.iter().map(move |pane| (index == 0, tab, pane)))
            .map(|(front, tab, pane)| {
                let mark = |id: &str| marks::line(&format!("{host}/{id}"));
                let greeting = Greeting {
                    lines: if front { self.lines } else { 0 },
                    marks: format!("{} {}", mark(&tab.id), mark(pane)),
                };
                (pane.clone(), greeting)
            })
            .collect()
    }
}

impl Agent {
    /// An agent the session starts in `pane` of a host that has `number - 1`.
    pub(super) fn new(pane: &str, number: usize) -> Self {
        let (kind, kind_shown) = KINDS[number.saturating_sub(1) % KINDS.len()];
        Self {
            pane: pane.to_owned(),
            name: if number < LONG_FROM {
                format!("作業 {number}")
            } else {
                format!("作業 {number} 端まで入りきらない長い名前のエージェント")
            },
            kind,
            kind_shown,
        }
    }
}

/// Numbered lines and the marker words of the tab and the pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Greeting {
    pub(super) lines: u32,
    pub(super) marks: String,
}

/// What an agent reports, in the words of both Herdrs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Idle,
    Working,
    Blocked,
    Done,
}

impl State {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "idle" => Self::Idle,
            "working" => Self::Working,
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            _ => return None,
        })
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
        }
    }
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
