//! One search for agents, spaces and hosts, drawn by GPUI at every width.
//!
//! It is a mode of the command palette: the palette's session owns the text
//! field, its composition and the hand-over of the keys (`palette/`), this
//! module says what is found and what opens. It keeps nothing: closed, it
//! leaves no filter on any list.
use super::{
    HerdrKind, design,
    digest::{
        groups, page,
        roster::{Member, RosterSpace},
        unix_now,
    },
    herdr2_frame::sidebar::CoreRow,
    sidebar::{AgentIdentity, model::HostLink, view::SidebarTap},
    sidebar_status::SidebarStatus,
};
use crate::app::Smoke;
use gpui::{Context, Window};
use rank::Text;
use std::borrow::Cow;

pub(crate) mod line;
pub(crate) mod rank;
pub(crate) mod view;

/// Rows drawn at most; more words narrow the rest down.
const ROWS: usize = 60;
/// Agents shown before that an empty search offers first after the waiting.
const RECENT: usize = 3;

/// What a row stands for, the same from frame to frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Agent(AgentIdentity),
    Space {
        host: String,
        kind: HerdrKind,
        id: String,
    },
    Host(String),
}

impl Key {
    /// The row's selector.
    fn name(&self) -> String {
        match self {
            Self::Agent(id) => format!("finder-row-{}-{}", id.host, id.pane.escape_default()),
            Self::Space { host, id, .. } => {
                format!("finder-space-{host}-{}", id.escape_default())
            }
            Self::Host(host) => format!("finder-host-{host}"),
        }
    }
}

/// The finder's part of a palette session.
#[derive(Debug, Default)]
pub(crate) struct Picker {
    /// The row Return opens; the first until an arrow key chose another.
    pub(crate) selected: Option<Key>,
}

/// One row before it is ranked.
#[derive(Clone, Debug)]
struct Found {
    key: Key,
    title: String,
    place: String,
    texts: Vec<Text>,
    what: What,
}

#[derive(Clone, Debug)]
enum What {
    Agent(Box<Member>),
    Space(Box<RosterSpace>),
    Host(HostLink),
}

impl rank::Row for Found {
    fn texts(&self) -> Cow<'_, [Text]> {
        Cow::Borrowed(&self.texts)
    }
    fn waits(&self) -> bool {
        matches!(&self.what, What::Agent(member)
            if member.lost.is_none() && member.line.row.status == SidebarStatus::NeedsYou)
    }
}

impl Smoke {
    /// Every row the finder knows, in the order an empty search shows them.
    fn finder_rows(&self) -> Vec<Found> {
        let state = &self.shell.digest;
        let shown = |host: &str| self.setup.host_name(host).to_string();
        let mut members: Vec<&Member> = state.roster.members.iter().collect();
        // The agents shown before come first, but not the one shown now.
        let recent: Vec<&AgentIdentity> = state
            .recent
            .iter()
            .filter(|id| !self.shows_agent(id))
            .take(RECENT)
            .collect();
        members.sort_by_key(|member| {
            let at = recent.iter().position(|id| *id == member.id());
            at.unwrap_or(usize::MAX)
        });
        let mut rows: Vec<Found> = members
            .into_iter()
            .map(|member| {
                let host = shown(&member.id().host);
                let place = member.line.place(&self.setup.host_name(&member.id().host));
                let space = member.line.space.as_deref().unwrap_or_default();
                Found {
                    key: Key::Agent(member.id().clone()),
                    title: member.line.shown.clone(),
                    place,
                    texts: vec![
                        Text::title(&member.line.shown),
                        Text::place(&format!("{space} {host}")),
                        Text::folder(&member.folder),
                    ],
                    what: What::Agent(Box::new(member.clone())),
                }
            })
            .collect();
        rows.extend(state.roster.spaces.iter().map(|space| {
            let host = shown(&space.host);
            Found {
                key: Key::Space {
                    host: space.host.clone(),
                    kind: space.kind,
                    id: space.id.clone(),
                },
                title: space.name.clone(),
                texts: vec![
                    Text::title(&space.name),
                    Text::place(&host),
                    Text::folder(&space.folder),
                ],
                place: host,
                what: What::Space(Box::new(space.clone())),
            }
        }));
        let mut hosts: Vec<(&str, HostLink)> = Vec::new();
        for host in &state.roster.hosts {
            match hosts.iter_mut().find(|(name, _)| *name == host.host) {
                Some((_, link)) if host.link == HostLink::Connected => *link = host.link,
                Some(_) => {}
                None => hosts.push((&host.host, host.link)),
            }
        }
        rows.extend(hosts.into_iter().map(|(host, link)| {
            let title = shown(host);
            Found {
                key: Key::Host(host.to_owned()),
                texts: vec![Text::title(&title), Text::folder(host)],
                title,
                place: String::new(),
                what: What::Host(link),
            }
        }));
        rows
    }

    /// The rows for `query`, best first.
    fn finder_results(&self, query: &str) -> Vec<Found> {
        let mut rows: Vec<Option<Found>> = self.finder_rows().into_iter().map(Some).collect();
        let order = {
            let known: Vec<Found> = rows.iter().flatten().cloned().collect();
            rank::order(&known, query)
        };
        let best = order.into_iter().take(ROWS);
        best.filter_map(|index| rows.get_mut(index)?.take())
            .collect()
    }

    pub(crate) fn finder_open(&self) -> bool {
        let session = self.actions.palette.session.as_ref();
        session.is_some_and(|session| session.finder.is_some())
    }

    pub(in crate::shell) fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.owner_acts();
        self.close_compact_panel();
        if let Err(error) = self.open_finder_session(window, cx) {
            self.terminal.live.status = error.to_string();
        }
        if let Some(session) = &self.actions.palette.session {
            self.shell.indicators.finder.share(&session.scroll);
        }
        cx.notify();
    }

    fn finder_query(&self, cx: &Context<Self>) -> Option<String> {
        let session = self.actions.palette.session.as_ref()?;
        session.finder.as_ref()?;
        Some(session.field.read(cx).query()?.to_owned())
    }

    fn picker(&mut self) -> Option<&mut Picker> {
        self.actions.palette.session.as_mut()?.finder.as_mut()
    }

    /// Before each frame: a chosen row that is gone gives way to the first.
    pub(crate) fn reconcile_finder(&mut self, cx: &mut Context<Self>) {
        let Some(query) = self.finder_query(cx) else {
            return;
        };
        let rows = self.finder_results(&query);
        if let Some(picker) = self.picker()
            && let Some(chosen) = &picker.selected
            && !rows.iter().any(|row| row.key == *chosen)
        {
            picker.selected = None;
        }
    }

    /// The words changed: Return opens the best row again.
    pub(crate) fn finder_changed(&mut self) {
        self.owner_acts();
        if let Some(session) = self.actions.palette.session.as_mut() {
            session.scroll.scroll_to_item(0);
            session.notice = None;
            if let Some(picker) = session.finder.as_mut() {
                picker.selected = None;
            }
        }
    }

    pub(crate) fn finder_navigate(&mut self, backward: bool, cx: &mut Context<Self>) {
        let Some(query) = self.finder_query(cx) else {
            return;
        };
        let rows = self.finder_results(&query);
        let Some(session) = self.actions.palette.session.as_mut() else {
            return;
        };
        let Some(picker) = session.finder.as_mut().filter(|_| !rows.is_empty()) else {
            return;
        };
        let chosen = picker.selected.as_ref();
        let at = chosen.and_then(|key| rows.iter().position(|row| row.key == *key));
        let at = at.unwrap_or(0);
        let next = if backward {
            at.checked_sub(1).unwrap_or(rows.len() - 1)
        } else {
            (at + 1) % rows.len()
        };
        picker.selected = rows.get(next).map(|row| row.key.clone());
        session.scroll.scroll_to_item(next);
    }

    /// Return: the chosen row, or the first.
    pub(crate) fn finder_activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.finder_query(cx) else {
            return;
        };
        let chosen = self.picker().and_then(|picker| picker.selected.clone());
        let rows = self.finder_results(&query);
        let row = rows
            .iter()
            .find(|row| Some(&row.key) == chosen.as_ref())
            .or_else(|| rows.first());
        if let Some(key) = row.map(|row| row.key.clone()) {
            self.actions.consumed.insert("enter".into());
            self.finder_go(&key, window, cx);
        }
    }

    /// Opens a row and closes the finder; a refusal keeps it with the reason.
    fn finder_go(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.owner_acts();
        let row = self.finder_rows().into_iter().find(|row| row.key == *key);
        let opened = match row.map(|row| row.what) {
            Some(What::Agent(member)) => self.open_member(&member, cx),
            Some(What::Space(space)) => self.open_roster_space(&space, cx),
            Some(What::Host(link)) => {
                let Key::Host(host) = key else { return };
                self.select_host(host);
                if matches!(link, HostLink::Offline(_)) {
                    self.start_host_connection(host.clone(), cx);
                }
                Ok(())
            }
            None => Err(crate::Error::Ssh("It is no longer there".into())),
        };
        match opened {
            Ok(()) => {
                // The retired field hands the keys to the terminal now shown.
                let owner = self.palette_owner();
                if let Some(session) = self.actions.palette.session.as_mut() {
                    session.owner = owner;
                }
                self.close_palette_for(window, cx, "finder");
                self.terminal.restore_keys = true;
            }
            Err(error) => {
                if let Some(session) = self.actions.palette.session.as_mut() {
                    session.notice = Some(error.to_string());
                }
            }
        }
        cx.notify();
    }

    fn open_roster_space(
        &mut self,
        space: &RosterSpace,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        match space.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Space {
                host: space.host.clone(),
                id: space.id.clone(),
                boot: space.boot.clone(),
                generation: space.generation,
            }),
            HerdrKind::Herdr2 => self.open_herdr2_row(
                &space.host,
                &space.boot,
                space.generation,
                CoreRow::Space(space.id.clone()),
                cx,
            ),
        }
    }
}
