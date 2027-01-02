//! Back and Forward through the tabs shown before, in every space and on
//! every host (herdr-app #1653): ⌘[ and ⌘], the palette, and a mouse's side
//! buttons. A tab is remembered when it is drawn, however it got there.
//! A new visit forgets what was ahead; a tab that is gone is passed over.
use crate::{
    actions::current_core_session,
    app::Smoke,
    board::snapshot,
    core::{Command as CoreCommand, DocRows, SessionInfo, SessionTarget},
    shell::HerdrKind,
    terminal_view::TerminalView,
};
use gpui::{Context, MouseButton, NavigationDirection};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

/// The most tabs remembered.
const MOST: usize = 100;
/// How long the way to a tab may take. Until then what is drawn between is
/// no visit: another host first shows the tab it was left on.
const ON_THE_WAY: Duration = Duration::from_secs(5);
const NONE: &str = "No other tab to go to";

/// One shown tab.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    host: String,
    kind: HerdrKind,
    /// Herdr 1's boot, whose ids these are; Herdr 2's session.
    scope: String,
    /// The space; `None` for the tabs only the iPad has.
    space: Option<String>,
    tab: String,
}

/// A shown tab and the pane that was in use there (Herdr 2).
#[derive(Clone, Debug)]
struct Visit {
    place: Place,
    pane: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct TabHistory {
    visits: Vec<Visit>,
    at: usize,
    /// Going to this visit since then.
    going: Option<(usize, Instant)>,
}

impl TabHistory {
    /// `shown` is drawn, in a space whose tabs are now `tabs`.
    fn note(&mut self, shown: Visit, tabs: &[String]) {
        let space = shown.place.clone();
        self.forget(|place| {
            let there = Place {
                tab: place.tab.clone(),
                ..space.clone()
            };
            *place != there || tabs.contains(&place.tab)
        });
        if let Some((to, since)) = self.going {
            let there = self.visits.get(to);
            if there.is_some_and(|visit| visit.place == shown.place) {
                self.at = to;
                self.going = None;
            } else if since.elapsed() < ON_THE_WAY {
                return;
            } else {
                self.going = None;
            }
        }
        if let Some(now) = self.visits.get_mut(self.at)
            && now.place == shown.place
        {
            now.pane = shown.pane;
            return;
        }
        self.visits.truncate(self.at + 1);
        if self.visits.len() == MOST {
            self.visits.remove(0);
        }
        self.visits.push(shown);
        self.at = self.visits.len() - 1;
    }

    /// Keeps the places `known` accepts, and one of two that meet.
    fn forget(&mut self, known: impl Fn(&Place) -> bool) {
        let mut kept = Vec::<Visit>::with_capacity(self.visits.len());
        // The visit that stands for each old one: itself, or the one before.
        let mut stand = Vec::with_capacity(self.visits.len());
        for visit in self.visits.drain(..) {
            let twin = kept.last().is_some_and(|last| last.place == visit.place);
            if known(&visit.place) && !twin {
                kept.push(visit);
            }
            stand.push(kept.len().saturating_sub(1));
        }
        let now = |index: usize| stand.get(index).copied().unwrap_or(0);
        self.at = now(self.at);
        self.going = self.going.map(|(to, since)| (now(to), since));
        self.visits = kept;
    }

    /// The nearest visit that way whose tab is `there`.
    fn next(&self, back: bool, there: impl Fn(&Place) -> bool) -> Option<usize> {
        let from = self.going.map_or(self.at, |(to, _)| to);
        let fits = |index: &usize| there(&self.visits[*index].place);
        if back {
            (0..from.min(self.visits.len())).rev().find(fits)
        } else {
            (from + 1..self.visits.len()).find(fits)
        }
    }
}

/// What a view shows: its tab, and the ids of its space's tabs.
fn shown(terminal: &TerminalView) -> Option<(Visit, Vec<String>)> {
    if !terminal.open || !terminal.live.connected {
        return None;
    }
    let place = |scope: &str, space: Option<String>, tab: String| Place {
        host: terminal.reconnect.target.clone(),
        kind: terminal.herdr_kind(),
        scope: scope.to_owned(),
        space,
        tab,
    };
    if terminal.core_mode {
        let session = current_core_session(terminal)?;
        let tab = session.tabs.iter().find(|tab| tab.active)?;
        let space = session.doc.as_ref().and_then(|doc| doc.selected.clone());
        let visit = Visit {
            place: place(&session.name, space, tab.id.clone()),
            pane: tab.panes.get(tab.focused_pane).cloned(),
        };
        let tabs = session.tabs.into_iter().map(|tab| tab.id);
        return Some((visit, tabs.collect()));
    }
    let shown = snapshot(&terminal.live)?;
    let space = shown.focused_workspace_id.clone()?;
    let tabs = shown.tabs.iter().filter(|tab| tab.workspace_id == space);
    let tabs = tabs.map(|tab| tab.tab_id.clone()).collect::<Vec<_>>();
    let tab = shown.focused_tab_id.clone()?;
    let visit = Visit {
        place: place(&shown.boot_id, Some(space), tab.clone()),
        pane: None,
    };
    tabs.contains(&tab).then_some((visit, tabs))
}

/// The panes of `place` in `session`, those that run when that is known.
fn panes(place: &Place, session: &SessionInfo, terminal: &TerminalView) -> Vec<String> {
    let of = |tabs: &[crate::core::TabInfo]| {
        let tab = tabs.iter().find(|tab| tab.id == place.tab);
        tab.map(|tab| tab.panes.clone()).unwrap_or_default()
    };
    let Some(doc) = &session.doc else {
        return of(&session.tabs);
    };
    let Some(space) = &place.space else {
        // An iPad-only tab's id is its first terminal's address.
        let mut local = doc.local.iter();
        let tab = local.find(|tab| tab.contains(&place.tab));
        return tab.cloned().unwrap_or_default();
    };
    let DocRows::Readable(spaces) = &doc.state else {
        return Vec::new();
    };
    let space = spaces.iter().find(|known| known.id == *space);
    let mut panes = space.map(|space| of(&space.tabs)).unwrap_or_default();
    // The document keeps a tab whose terminals have ended.
    if let Some(live) = terminal.core.as_ref().and_then(|core| core.statuses()) {
        panes.retain(|pane| live.iter().any(|status| status.address == *pane));
    }
    panes
}

/// The way to a remembered tab.
enum Way {
    Herdr1 {
        generation: u64,
    },
    /// Among the drawn tabs, which keeps its own pane in use.
    Drawn,
    /// On the connection there is, in the pane there.
    Here(String),
    /// In another session of the host.
    Session {
        pane: String,
        core_id: Option<String>,
    },
}

impl Smoke {
    /// Notes the tab that is drawn; called with every frame.
    pub(crate) fn note_shown_tab(&mut self) {
        if let Some((visit, tabs)) = shown(&self.terminal) {
            self.shell.tab_history.note(visit, &tabs);
        }
        self.terminal.visits = [true, false].map(|back| self.visit_that_way(back).is_some());
    }

    fn visit_that_way(&self, back: bool) -> Option<usize> {
        let history = &self.shell.tab_history;
        history.next(back, |place| self.way_to(place, None).is_some())
    }

    /// `None` when the tab is gone or its host is not connected.
    fn way_to(&self, place: &Place, pane: Option<&String>) -> Option<Way> {
        let view = self.terminal_for(&place.host, place.kind)?;
        if !view.live.connected {
            return None;
        }
        if place.kind == HerdrKind::Herdr1 {
            let shown = snapshot(&view.live).filter(|shown| shown.boot_id == place.scope)?;
            let mut tabs = shown.tabs.iter();
            return tabs
                .any(|tab| tab.tab_id == place.tab)
                .then_some(Way::Herdr1 {
                    generation: view.link.generation,
                });
        }
        let core = view.core.as_ref()?;
        let sessions = core.sessions(view.live.input_epoch);
        let session = sessions.iter().find(|row| row.name == place.scope)?;
        let selected = session.doc.as_ref().and_then(|doc| doc.selected.as_ref());
        if session.name == core.name() && selected == place.space.as_ref() {
            let mut tabs = session.tabs.iter();
            return tabs.any(|tab| tab.id == place.tab).then_some(Way::Drawn);
        }
        let panes = panes(place, session, view);
        let pane = pane.filter(|pane| panes.contains(pane)).or(panes.first())?;
        if session.name == core.name() {
            return Some(Way::Here(pane.clone()));
        }
        session.confirmed.then(|| Way::Session {
            pane: pane.clone(),
            core_id: session.core_id.clone(),
        })
    }

    /// Back or Forward: shows the tab shown before, or after, this one.
    pub(crate) fn visit_tab(&mut self, back: bool, cx: &mut Context<Self>) -> crate::Result<()> {
        if self.input_modal() || self.new_space_open() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        let none = || crate::Error::Ssh(NONE.into());
        let index = self.visit_that_way(back).ok_or_else(none)?;
        let visit = self.shell.tab_history.visits[index].clone();
        let way = self.way_to(&visit.place, visit.pane.as_ref());
        let Place {
            host,
            kind,
            scope,
            tab,
            ..
        } = visit.place;
        self.actions.palette.retire();
        let result = match way.ok_or_else(none)? {
            Way::Herdr1 { generation } => {
                self.select_host_kind(&host, kind);
                self.input_transition(|this| this.focus_any_tab(&host, &tab, &scope, generation))
            }
            way @ (Way::Drawn | Way::Here(_)) => {
                self.select_host_kind(&host, kind);
                self.shell.sidebar.reveal_host(&host);
                self.try_core_command(match way {
                    Way::Here(pane) => CoreCommand::FocusAddress(pane),
                    _ => CoreCommand::SelectTab(tab),
                })
            }
            Way::Session { pane, core_id } => self.connect_core_target(
                SessionTarget {
                    host,
                    name: scope,
                    focus: Some(pane),
                    expected_core_id: core_id,
                    initial_doc_selection: None,
                },
                cx,
            ),
        };
        if result.is_ok() {
            self.shell.tab_history.going = Some((index, Instant::now()));
        }
        cx.notify();
        result
    }

    /// A press of a mouse's side button, wherever the pointer is. True when
    /// `button` is one: nothing under the pointer gets it.
    pub(crate) fn side_button(&mut self, button: MouseButton, cx: &mut Context<Self>) -> bool {
        let MouseButton::Navigate(direction) = button else {
            return false;
        };
        let command = match direction {
            NavigationDirection::Back => Command::Back,
            NavigationDirection::Forward => Command::Forward,
        };
        if self.terminal.open
            && let Err(error) = self.run_command(command, cx)
        {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "tab_history_tests.rs"]
mod tests;
