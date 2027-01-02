//! The state as the JSON of CONTRACT.md.
use crate::{
    Play,
    keys::{SURFACE, number},
    play::{LINK, Space, Tab},
};
use serde_json::{Value, json};
use yebisu_parity::{
    demo::{self, AgentState, Record, Span, Tone},
    family::{self, Member},
    gesture::{Millis, Side},
    inbox::{self, Action, Group, News, Row},
    jump::{self, Entry},
    key_rows::{Item, Zone, view},
    map::{Drawn, MapSource, MapSpec, Mark, tab_map},
};

/// The lines of a pane that the page draws.
const LINES: usize = 60;

fn word(mark: Mark) -> &'static str {
    match mark {
        Mark::NeedsYou => "needs",
        Mark::Error => "error",
        Mark::Working => "working",
        Mark::Done => "done",
        Mark::Idle => "idle",
        Mark::Unknown | Mark::NoStatus => "none",
    }
}

fn span(span: &Span) -> Value {
    let color = match span.tone {
        Tone::Plain | Tone::Dim | Tone::Strong => None,
        Tone::Accent => Some("#88c0d0"),
        Tone::Good => Some("#a3be8c"),
        Tone::Warn => Some("#ebcb8b"),
        Tone::Bad => Some("#e08088"),
    };
    json!({"t": span.text, "c": color, "b": span.tone == Tone::Strong, "d": span.tone == Tone::Dim, "r": false})
}

impl Play {
    /// The mark of a terminal: its state, and done only while unread.
    fn mark(&self, address: &str) -> Mark {
        let Some(status) = self.agent(address).and_then(|r| r.status.as_ref()) else {
            return Mark::NoStatus;
        };
        match status.state {
            AgentState::Blocked => Mark::NeedsYou,
            AgentState::Error => Mark::Error,
            AgentState::Working => Mark::Working,
            AgentState::Done | AgentState::Idle => {
                let mut rows = self.sections().into_iter().flat_map(|(_, rows)| rows);
                let unread = rows.any(|row| row.key.pane == address && row.unread);
                if unread { Mark::Done } else { Mark::Idle }
            }
        }
    }

    fn map(&self, tab: &Tab) -> Value {
        let panes = tab.tree.terminals();
        let focused = panes.iter().position(|pane| *pane == self.pane);
        let source = MapSource::Tree {
            root: &tab.tree,
            real: None,
            focused: focused.unwrap_or(usize::MAX),
            zoomed: false,
        };
        let spec = MapSpec {
            width: 100.,
            height: 100.,
            gap: 5.,
            least: 8.,
        };
        let map = tab_map(&source, &|id| self.mark(id), spec);
        let Drawn::Panes(drawn) = map.drawn else {
            return json!({"panes": [], "count": panes.len()});
        };
        let drawn: Vec<Value> = drawn
            .iter()
            .map(|pane| {
                json!({"x": pane.x, "y": pane.y, "w": pane.w, "h": pane.h, "mark": word(pane.mark),
                    "focused": focused.is_some() && pane.focused})
            })
            .collect();
        json!({"panes": drawn, "count": panes.len()})
    }

    fn row(&self, row: &Row, depth: usize, helpers: usize) -> Value {
        let id = &row.key.pane;
        let now = Millis(self.now);
        let open = self.rows.open_row().filter(|(open, _)| *open == id);
        let lead = match inbox::action(inbox::Side::Leading, row) {
            Action::MarkRead => "Mark read",
            Action::Unpin => "Unpin",
            Action::Pin | Action::SendEsc => "Pin",
        };
        let kind = self
            .agent(id)
            .and_then(|r| r.status.as_ref())
            .map(|s| s.app.clone());
        json!({"id": id, "title": row.title, "place": row.place, "detail": row.detail, "mark": word(self.mark(id)),
            "unread": row.unread, "pinned": row.pinned, "progress": row.progress, "depth": depth, "helpers": helpers,
            "offset": self.rows.offset(id, now), "open": open.map(|(_, side)| if side == Side::Leading { "leading" } else { "trailing" }),
            "lead": lead, "esc": self.esc_sent.contains_key(id).then_some("sent"), "current": *id == self.pane, "kind": kind})
    }

    /// The groups, with helpers below the agent that started them.
    fn inbox(&self) -> Value {
        let rows: Vec<Row> = self
            .sections()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .collect();
        let members: Vec<Member> = rows
            .iter()
            .map(|row| Member {
                scope: 0,
                address: row.key.pane.clone(),
                parent: self.agent(&row.key.pane).and_then(|r| r.parent.clone()),
                mark: self.mark(&row.key.pane),
            })
            .collect();
        let order: Vec<usize> = (0..rows.len()).collect();
        let pinned = |index: usize| rows.get(index).is_some_and(|row| row.pinned);
        let arranged = family::arrange(&order, &members, &pinned, &|_| false);
        let mut sections: Vec<(Group, Vec<Value>)> =
            [Group::NeedsYou, Group::Done, Group::Working, Group::Idle]
                .map(|group| (group, Vec::new()))
                .into();
        let mut at = 3;
        for place in &arranged {
            let Some(row) = rows.get(place.index) else {
                continue;
            };
            if place.depth == 0 {
                at = match place.group {
                    Mark::NeedsYou | Mark::Error => 0,
                    Mark::Done => 1,
                    Mark::Working => 2,
                    Mark::Idle | Mark::Unknown | Mark::NoStatus => 3,
                };
            }
            if let Some((_, list)) = sections.get_mut(at) {
                list.push(self.row(row, place.depth, place.helpers));
            }
        }
        let shown = sections.into_iter().filter(|(_, rows)| !rows.is_empty());
        shown
            .map(|(group, rows)| json!({"title": group.label(), "rows": rows}))
            .collect()
    }

    fn hosts(&self, spaces: &[Space]) -> Value {
        let machine = |space: &Space| {
            let first = space
                .tabs
                .first()
                .and_then(|t| t.tree.terminals().first().map(|a| (*a).to_owned()));
            let record = first.and_then(|a| self.herd.terminal(&a).ok());
            record.map_or(demo::MACHINE, Record::machine).to_owned()
        };
        let hosts = [demo::MACHINE, demo::OTHER_MACHINE].map(|name| {
            let spaces: Vec<Value> = spaces
                .iter()
                .filter(|space| machine(space) == name)
                .map(|space| {
                    let tabs: Vec<Value> = space.tabs.iter().map(|tab| self.tab(tab)).collect();
                    let ids = space.tabs.iter().flat_map(|tab| tab.tree.terminals());
                    let mark = Mark::most_urgent(ids.map(|id| self.mark(id)));
                    let unit = if tabs.len() == 1 { "tab" } else { "tabs" };
                    let detail = format!("{} {unit} · {}", tabs.len(), space.folder);
                    json!({"id": space.id, "name": space.name, "detail": detail, "needs": mark == Mark::NeedsYou,
                        "current": space.tabs.iter().any(|tab| tab.id == self.tab), "tabs": tabs})
                })
                .collect();
            json!({"id": name, "name": name, "detail": "demo, no network", "spaces": spaces})
        });
        Value::from(hosts.to_vec())
    }

    fn tab(&self, tab: &Tab) -> Value {
        json!({"id": tab.id, "name": tab.name, "current": tab.id == self.tab, "map": self.map(tab)})
    }

    fn name_of(&self, address: &str) -> String {
        let Ok(record) = self.herd.terminal(address) else {
            return address.into();
        };
        let title = record
            .status
            .as_ref()
            .map(|s| format!("{} · {}", s.app, s.title));
        title.unwrap_or_else(|| record.argv.first().cloned().unwrap_or_default())
    }

    fn panes_json(&self, tab: Option<&Tab>) -> Value {
        let Some(tab) = tab else {
            return json!([]);
        };
        let source = MapSource::Tree {
            root: &tab.tree,
            real: None,
            focused: 0,
            zoomed: false,
        };
        let spec = MapSpec {
            width: 100.,
            height: 100.,
            gap: 0.,
            least: 0.,
        };
        let Drawn::Panes(panes) = tab_map(&source, &|id| self.mark(id), spec).drawn else {
            return json!([]);
        };
        panes
            .iter()
            .map(|pane| {
                let (mut lines, mut cursor) = (Vec::new(), Value::Null);
                if let Ok(screen) = self.herd.screen(&pane.id) {
                    let skip = screen.lines.len().saturating_sub(LINES);
                    lines = screen.lines.iter().skip(skip)
                        .map(|line| line.iter().map(span).collect::<Value>()).collect();
                    cursor = json!([screen.row.saturating_sub(skip), screen.column]);
                }
                json!({"id": pane.id, "x": pane.x, "y": pane.y, "w": pane.w, "h": pane.h, "name": self.name_of(&pane.id),
                    "mark": word(pane.mark), "focused": pane.id == self.pane, "lines": lines, "cursor": cursor})
            })
            .collect()
    }

    fn keys_json(&self) -> Value {
        let mut keys = Vec::new();
        let mut push = |button: &yebisu_parity::key_rows::Button| {
            keys.push(json!({"id": button.id, "label": button.label, "name": button.accessibility_label, "on": button.selected}));
        };
        for item in view(&self.keys, SURFACE, self.latch).items() {
            match item {
                Item::Key(button) => push(button),
                Item::Arrows(arrows) => arrows.iter().for_each(&mut push),
                Item::More => {}
            }
        }
        Value::from(keys)
    }

    fn editor_json(&self) -> Value {
        if !self.key_editor {
            return Value::Null;
        }
        let entry = |entry: &yebisu_parity::key_rows::Entry| {
            let button = self.keys.button(*entry, self.latch);
            let (label, name) = button.map_or_else(
                || {
                    let arrows = number(*entry) == crate::keys::ARROWS;
                    if arrows {
                        ("矢印".into(), "Arrow keys".into())
                    } else {
                        ("⋯".into(), "More keys".into())
                    }
                },
                |b| (b.label.to_string(), b.accessibility_label.to_string()),
            );
            json!({"id": number(*entry), "label": if label.is_empty() { name.clone() } else { label }, "name": name})
        };
        let keys: Vec<Value> = self
            .keys
            .entries(SURFACE, Zone::Keys)
            .iter()
            .map(entry)
            .collect();
        let available: Vec<Value> = self.keys.available(SURFACE).iter().map(entry).collect();
        json!({"keys": keys, "available": available, "full": Self::keys_full(&self.keys)})
    }

    fn compose_json(&self) -> Value {
        let Some(sheet) = &self.compose.open else {
            return Value::Null;
        };
        let view = sheet.view();
        let photos: Vec<Value> = view
            .photos
            .iter()
            .map(
                |photo| json!({"id": photo.id.0.to_string(), "name": photo.name, "state": "ready"}),
            )
            .collect();
        let why = view
            .failure
            .map(|f| f.to_string())
            .or_else(|| view.notice.map(ToString::to_string));
        json!({"text": view.text, "attachments": photos, "return_on": view.press_return, "can_send": view.can_send,
            "why": why.unwrap_or_default()})
    }

    fn search_json(&self, spaces: &[Space]) -> Value {
        let Some(query) = &self.query else {
            return Value::Null;
        };
        let places = spaces
            .iter()
            .flat_map(|s| s.tabs.iter().map(move |t| (s, t)));
        let places: Vec<(&Space, &Tab, &str)> = places
            .flat_map(|(s, t)| t.tree.terminals().into_iter().map(move |id| (s, t, id)))
            .collect();
        let at = |address: &str| {
            places
                .iter()
                .position(|(_, _, id)| *id == address)
                .map(|i| i as u64)
        };
        let entries: Vec<Entry> = places
            .iter()
            .enumerate()
            .filter_map(|(index, (space, tab, id))| {
                let record = self.herd.terminal(id).ok()?;
                let status = record.status.as_ref();
                Some(Entry {
                    key: index as u64,
                    name: record.name.clone().unwrap_or_default(),
                    title: status.map(|s| s.title.clone()).unwrap_or_default(),
                    program: record.argv.first().cloned().unwrap_or_default(),
                    folder: record.cwd.clone(),
                    space: space.name.clone(),
                    tab: tab.name.clone(),
                    host: record.machine().to_owned(),
                    address: (*id).to_owned(),
                    mark: self.mark(id),
                    parent: record.parent.as_deref().and_then(at),
                    last_used_ms: self.recents.last_used(LINK, "default", id),
                })
            })
            .collect();
        let hits: Vec<Value> = jump::search(&entries, query, 30)
            .iter()
            .filter_map(|hit| {
                let entry = entries.iter().find(|entry| entry.key == hit.key)?;
                let title = if entry.title.is_empty() { &entry.program } else { &entry.title };
                let detail = format!("{} · {} · {}", entry.space, entry.tab, entry.folder);
                Some(json!({"key": entry.address, "title": title, "detail": detail, "depth": hit.depth, "mark": word(entry.mark)}))
            })
            .collect();
        json!({"query": query, "hits": hits})
    }

    /// The whole screen.
    pub fn view(&self) -> Value {
        let spaces = self.spaces();
        let space = spaces
            .iter()
            .find(|s| s.tabs.iter().any(|t| t.id == self.tab));
        let tab = space.and_then(|s| s.tabs.iter().find(|t| t.id == self.tab));
        let panes = tab.map_or_else(Vec::new, |t| t.tree.terminals());
        let tabs: Vec<Value> =
            space.map_or_else(Vec::new, |s| s.tabs.iter().map(|t| self.tab(t)).collect());
        let banner = self.banner.as_ref().map(|(banner, _)| {
            json!({"id": banner.key.pane, "title": banner.title, "detail": banner.place,
                "mark": if banner.news == News::Done { "done" } else { "needs" }})
        });
        let wire: Vec<Value> = self
            .wire
            .iter()
            .map(|(to, shown)| json!({"to": to, "shown": shown}))
            .collect();
        json!({
            "tab": if self.hosts { "hosts" } else { "inbox" }, "unread": self.inbox.unread(),
            "sections": self.inbox(), "hosts": self.hosts(&spaces),
            "header": {"host": "demo", "space": space.map(|s| s.name.as_str()), "tabs": tabs, "shift": 0,
                "pane_index": panes.iter().position(|p| *p == self.pane).map_or(0, |at| at + 1), "pane_count": panes.len()},
            "panes": self.panes_json(tab), "map_open": self.map_open, "keys": self.keys_json(),
            "key_editor": self.editor_json(), "compose": self.compose_json(), "search": self.search_json(&spaces),
            "banner": banner, "wire": wire, "notice": self.notice,
        })
    }
}
