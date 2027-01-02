//! The screen's state and what each event does to it.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use yebisu_parity::{
    demo::{AgentState, DemoHerd, Record, Start},
    gesture::{
        ActionSpec, LayoutDirection, Millis, PageSwipe, PageTurn, Phase, Recognized, Recognizer,
        RowActions, RowEffect, RowSwipe, Side,
    },
    inbox::{
        self, Action, AgentKey, Banner, Batch, Blocker, Effect, EscGuard, Herdr, Inbox,
        PINNED_LABEL, Report, Row, SEEN_LABEL, Word,
    },
    jump::Recents,
    key_rows::{KeyRows, Mods},
    pane_tree::{Axis, Child, Extent, Node},
};

/// The one connection of the demo.
pub(crate) const LINK: &str = "demo";
const BANNER_MS: u64 = 6_000;
const ESC_SHOWN_MS: u64 = 1_600;
/// How wide a row's swipe buttons are, in points.
const SWIPE: f32 = 92.;

/// One tab of the shared document.
pub(crate) struct Tab {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) tree: Node,
}

/// One space of the shared document.
pub(crate) struct Space {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) tabs: Vec<Tab>,
}

/// The demo's screen.
pub struct Play {
    pub(crate) now: u64,
    pub(crate) herd: DemoHerd,
    pub(crate) inbox: Inbox,
    esc: EscGuard,
    /// When each agent was last sent an Esc.
    pub(crate) esc_sent: BTreeMap<String, u64>,
    pub(crate) hosts: bool,
    pub(crate) tab: String,
    pub(crate) pane: String,
    pub(crate) map_open: bool,
    recognizer: Recognizer,
    pub(crate) rows: RowSwipe<String, Action>,
    header: PageSwipe,
    pub(crate) keys: KeyRows,
    pub(crate) latch: Mods,
    pub(crate) key_editor: bool,
    pub(crate) compose: crate::sheet::Sheet,
    pub(crate) query: Option<String>,
    pub(crate) recents: Recents,
    pub(crate) banner: Option<(Banner, u64)>,
    pub(crate) wire: VecDeque<(String, String)>,
    pub(crate) notice: String,
    last: String,
}

/// The demo's key for a terminal.
pub(crate) fn key(address: &str) -> AgentKey {
    AgentKey {
        host: LINK.into(),
        herdr: Herdr::Two,
        pane: address.into(),
    }
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn tree(value: &Value) -> Option<Node> {
    let id = text(value, "id").to_owned();
    let axis = match text(value, "type") {
        "block" => {
            let terminal = text(value.get("content")?, "terminal").to_owned();
            return (!terminal.is_empty()).then_some(Node::Terminal { id, terminal });
        }
        "row" => Axis::Row,
        "column" => Axis::Column,
        _ => return None,
    };
    let mut children: Vec<Child> = value
        .get("children")?
        .as_array()?
        .iter()
        .filter_map(|child| {
            let weight = child.pointer("/size/weight").and_then(Value::as_f64);
            Some(Child {
                extent: Extent::Weight(weight.unwrap_or(1.)),
                node: tree(child)?,
            })
        })
        .collect();
    if children.len() == 1 {
        return children.pop().map(|child| child.node);
    }
    (!children.is_empty()).then_some(Node::Split { id, axis, children })
}

/// Shows bytes as a person reads them: `ESC`, `^C`, `CR`.
fn shown(bytes: &[u8]) -> String {
    let mut out = String::new();
    for c in String::from_utf8_lossy(bytes).chars().take(160) {
        match c {
            '\u{1b}' => out.push_str("ESC "),
            '\r' => out.push_str(" CR"),
            '\n' => out.push('⏎'),
            '\t' => out.push_str("TAB"),
            '\u{7f}' => out.push_str("DEL"),
            c if c.is_control() => {
                out.push('^');
                out.push(char::from((c as u8) | 0x40));
            }
            c => out.push(c),
        }
    }
    out
}

impl Play {
    /// A fresh demo at `now`.
    pub fn new(now: u64) -> Self {
        let mut play = Self {
            now,
            herd: DemoHerd::new(now),
            inbox: Inbox::default(),
            esc: EscGuard::default(),
            esc_sent: BTreeMap::new(),
            hosts: false,
            tab: String::new(),
            pane: String::new(),
            map_open: false,
            recognizer: Recognizer::default(),
            rows: RowSwipe::default(),
            header: PageSwipe::default(),
            keys: KeyRows::default(),
            latch: Mods::NONE,
            key_editor: false,
            compose: crate::sheet::Sheet::default(),
            query: None,
            recents: Recents::default(),
            banner: None,
            wire: VecDeque::new(),
            notice: String::new(),
            last: String::new(),
        };
        play.open("t1");
        play.tick(now);
        play
    }

    /// Lets time pass; true when the view changed.
    pub fn tick(&mut self, now: u64) -> bool {
        self.now = self.now.max(now);
        self.herd.advance(self.now);
        self.observe();
        self.send_escapes();
        self.compose_step();
        if self
            .banner
            .as_ref()
            .is_some_and(|(_, until)| *until <= self.now)
        {
            self.banner = None;
        }
        let now = self.now;
        self.esc_sent
            .retain(|_, at| now.saturating_sub(*at) < ESC_SHOWN_MS);
        let view = self.view().to_string();
        let changed = view != self.last;
        self.last = view;
        changed
    }

    /// Takes one event of CONTRACT.md; an unknown one does nothing.
    pub fn event(&mut self, event: &Value, now: u64) {
        self.now = self.now.max(now);
        self.notice.clear();
        match text(event, "e") {
            "tap" => self.tap(text(event, "id")),
            "pointer" => self.pointer(event),
            "type" => {
                let typed = text(event, "text").to_owned();
                self.type_text(&typed);
            }
            "press" => self.press_named(text(event, "key")),
            "query" => self.query = self.query.is_some().then(|| text(event, "text").into()),
            _ => self.compose_event(event),
        }
        self.tick(now);
    }

    /// The spaces of the shared document.
    pub(crate) fn spaces(&self) -> Vec<Space> {
        let (document, _) = self.herd.document(yebisu_parity::demo::DOCUMENT);
        let list = |value: &Value, name: &str| {
            let items = value.get(name).and_then(Value::as_array);
            items.cloned().unwrap_or_default()
        };
        list(document, "spaces")
            .iter()
            .map(|space| Space {
                id: text(space, "id").into(),
                name: text(space, "name").into(),
                folder: text(space, "folder").into(),
                tabs: list(space, "tabs")
                    .iter()
                    .filter_map(|tab| {
                        Some(Tab {
                            id: text(tab, "id").into(),
                            name: text(tab, "name").into(),
                            tree: tree(tab.get("root")?)?,
                        })
                    })
                    .collect(),
            })
            .collect()
    }

    /// The panes of the tab on screen, in pane order.
    pub(crate) fn panes(&self) -> Vec<String> {
        let spaces = self.spaces();
        let tab = spaces
            .iter()
            .flat_map(|s| &s.tabs)
            .find(|t| t.id == self.tab);
        tab.map_or_else(Vec::new, |tab| {
            tab.tree
                .terminals()
                .iter()
                .map(|t| (*t).to_owned())
                .collect()
        })
    }

    /// Opens the tab that shows `address` and gives it the focus.
    pub(crate) fn open(&mut self, address: &str) {
        let spaces = self.spaces();
        let mut tabs = spaces.iter().flat_map(|space| &space.tabs);
        let Some(tab) = tabs.find(|tab| tab.tree.terminals().contains(&address)) else {
            return;
        };
        self.tab = tab.id.clone();
        self.pane = address.into();
        self.map_open = false;
        self.query = None;
        let now = self.now;
        let _ = self.recents.note(LINK, "default", address, now);
    }

    fn open_tab(&mut self, wanted: impl Fn(&Space, &Tab) -> bool) {
        let spaces = self.spaces();
        let mut tabs = spaces
            .iter()
            .flat_map(|s| s.tabs.iter().map(move |t| (s, t)));
        if let Some((_, tab)) = tabs.find(|(space, tab)| wanted(space, tab))
            && let Some(first) = tab.tree.terminals().first()
        {
            self.open(first);
        }
    }

    /// Sends bytes to a terminal and shows them in the log.
    pub(crate) fn send(&mut self, address: &str, bytes: &[u8]) -> bool {
        let sent = self.herd.input(address, bytes).is_ok();
        if sent {
            self.log(address, shown(bytes));
        }
        sent
    }

    pub(crate) fn log(&mut self, address: &str, line: String) {
        self.wire.push_back((address.into(), line));
        while self.wire.len() > 8 {
            self.wire.pop_front();
        }
    }

    fn type_text(&mut self, typed: &str) {
        let pane = self.pane.clone();
        let latch = std::mem::replace(&mut self.latch, Mods::NONE);
        let mut chars = typed.chars();
        match (chars.next(), chars.next()) {
            (Some(one), None) if latch != Mods::NONE => self.chord(&one.to_string(), latch),
            (Some(_), _) => {
                let clean = yebisu_parity::compose::clean(typed);
                self.send(&pane, clean.as_bytes());
            }
            _ => {}
        }
    }

    pub(crate) fn agent(&self, address: &str) -> Option<&Record> {
        self.herd
            .terminal(address)
            .ok()
            .filter(|r| r.status.is_some())
    }

    fn observe(&mut self) {
        let place: BTreeMap<String, String> = self
            .spaces()
            .iter()
            .flat_map(|space| space.tabs.iter().map(move |tab| (space, tab)))
            .flat_map(|(space, tab)| {
                let place = format!("{} · {}", space.name, tab.name);
                let ids = tab.tree.terminals();
                let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
                ids.into_iter().map(move |id| (id, place.clone()))
            })
            .collect();
        let reports = self
            .herd
            .terminals()
            .filter(|record| record.live())
            .filter_map(|record| {
                let status = record.status.as_ref()?;
                let word = match status.state {
                    AgentState::Blocked => Word::Blocked,
                    AgentState::Done => Word::Done,
                    AgentState::Error => Word::Error,
                    AgentState::Idle => Word::Idle,
                    AgentState::Working => Word::Working,
                };
                let mut report = Report::new(key(&record.address), word);
                report.turn = Some(record.turn);
                report.seen_turn =
                    inbox::seen_turn(record.labels.get(SEEN_LABEL).map(String::as_str));
                report.title.clone_from(&status.title);
                report.place = place.get(&record.address).cloned().unwrap_or_default();
                report.blocker = (word == Word::Blocked).then_some(Blocker::Permission);
                report.message = (!status.msg.is_empty()).then(|| status.msg.clone());
                report.progress = status.progress;
                Some(report)
            })
            .collect();
        let batch = Batch {
            host: LINK.into(),
            herdr: Herdr::Two,
            epoch: LINK.into(),
            now_ms: self.now,
            complete: true,
            reports,
        };
        let viewed: BTreeSet<AgentKey> = self.panes().iter().map(|pane| key(pane)).collect();
        let mut effects = self.inbox.observe(batch, &viewed);
        effects.extend(self.inbox.viewed(&viewed));
        self.run(effects);
    }

    fn run(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Banner(banner) => {
                    self.banner = Some((banner, self.now.saturating_add(BANNER_MS)));
                }
                Effect::WriteSeen { key, turn } => {
                    let label = BTreeMap::from([(SEEN_LABEL.to_owned(), turn.to_string())]);
                    let _ = self.herd.label(&key.pane, &label);
                }
                Effect::Save => {}
            }
        }
    }

    /// Every inbox row, pinned ones by the shared label.
    pub(crate) fn sections(&self) -> Vec<(inbox::Group, Vec<Row>)> {
        let pin = |key: &AgentKey| {
            let record = self.herd.terminal(&key.pane).ok()?;
            inbox::is_pinned(record.labels.get(PINNED_LABEL).map(String::as_str)).then_some(0)
        };
        self.inbox.sections(&pin, &|_| 0)
    }

    fn find_row(&self, address: &str) -> Option<Row> {
        let mut rows = self.sections().into_iter().flat_map(|(_, rows)| rows);
        rows.find(|row| row.key.pane == address)
    }

    /// What the two swipes of a row do now.
    fn actions(row: &Row) -> RowActions<Action> {
        let spec = |side| {
            vec![ActionSpec {
                id: inbox::action(side, row),
                width: SWIPE,
                destructive: false,
                full_swipe: true,
            }]
        };
        RowActions {
            leading: spec(inbox::Side::Leading),
            trailing: spec(inbox::Side::Trailing),
        }
    }

    fn act(&mut self, address: &str, action: Action) {
        let key = key(address);
        match action {
            Action::MarkRead => {
                let effects = self.inbox.mark_read(&key);
                self.run(effects);
            }
            Action::Pin | Action::Unpin => {
                let value = if action == Action::Pin { "1" } else { "" };
                let label = BTreeMap::from([(PINNED_LABEL.to_owned(), value.to_owned())]);
                let _ = self.herd.label(address, &label);
            }
            Action::SendEsc => {
                if self.esc.ask(&key, LINK, self.now).is_ok() {
                    self.send_escapes();
                }
            }
        }
        self.rows.close_all(Millis(self.now));
    }

    fn send_escapes(&mut self) {
        for request in self.esc.take(self.now).due {
            if self.send(&request.key.pane, b"\x1b") {
                self.esc_sent.insert(request.key.pane, self.now);
            }
        }
    }

    fn pointer(&mut self, event: &Value) {
        let number = |name: &str| event.get(name).and_then(Value::as_f64).unwrap_or(0.) as f32;
        let phase = match text(event, "phase") {
            "start" => Phase::Started,
            "move" => Phase::Moved,
            "end" => Phase::Ended,
            _ => Phase::Cancelled,
        };
        let at = Millis(self.now);
        let step = self
            .recognizer
            .pointer(0, phase, number("x"), number("y"), at);
        let on = text(event, "on");
        let ltr = LayoutDirection::LeftToRight;
        let Some(address) = on.strip_prefix("row:") else {
            if let Recognized::Step(step) = step {
                let turn = self.header.step(self.panes().len(), ltr, step);
                self.turn_pane(turn);
            }
            return;
        };
        let Some(row) = self.find_row(address) else {
            return;
        };
        match step {
            Recognized::Tap { x, .. } => self.tap_row(address, x, number("width")),
            Recognized::Step(step) => {
                let (row_key, width) = (address.to_owned(), number("width"));
                let actions = Self::actions(&row);
                if let RowEffect::Commit { row, action } =
                    self.rows.step(&row_key, &actions, width, ltr, step)
                {
                    self.act(&row, action);
                }
            }
            Recognized::LongPress { .. } | Recognized::None => {}
        }
    }

    /// A tap opens the agent; on an open row it runs the button or closes.
    fn tap_row(&mut self, address: &str, x: f32, width: f32) {
        let open = self.rows.open_row().map(|(row, side)| (row.clone(), side));
        let Some((open, side)) = open else {
            return self.open(address);
        };
        let on_button = match side {
            Side::Leading => x < SWIPE,
            Side::Trailing => x > width - SWIPE,
        };
        if open == address
            && on_button
            && let Some(row) = self.find_row(address)
        {
            let shown = Self::actions(&row);
            if let Some(spec) = shown.shown(side).first() {
                return self.act(address, spec.id);
            }
        }
        self.rows.close_all(Millis(self.now));
    }

    fn turn_pane(&mut self, turn: Option<PageTurn>) {
        let panes = self.panes();
        let Some(at) = panes.iter().position(|pane| *pane == self.pane) else {
            return;
        };
        let next = match turn {
            Some(PageTurn::Next) => (at + 1) % panes.len(),
            Some(PageTurn::Previous) => (at + panes.len() - 1) % panes.len(),
            None => return,
        };
        if let Some(pane) = panes.get(next) {
            self.pane.clone_from(pane);
        }
    }

    fn tap(&mut self, id: &str) {
        let (what, rest) = id.split_once(':').unwrap_or((id, ""));
        match what {
            "row" => self.open(rest),
            "read" => self.act(rest, Action::MarkRead),
            "esc" => self.act(rest, Action::SendEsc),
            "pin" => {
                if let Some(row) = self.find_row(rest) {
                    self.act(
                        rest,
                        if row.pinned {
                            Action::Unpin
                        } else {
                            Action::Pin
                        },
                    );
                }
            }
            "tab" => self.open_tab(|_, tab| tab.id == rest),
            "space" => self.open_tab(|space, _| space.id == rest),
            "sidebar" => self.hosts = rest == "hosts",
            "map" => self.map_open = !self.map_open,
            "pane" => {
                if self.panes().iter().any(|pane| pane == rest) {
                    self.pane = rest.into();
                    self.map_open = false;
                }
            }
            "key" => self.press_key(rest),
            "keys" => self.edit_keys(rest),
            "search" => self.query = (rest == "open").then(String::new),
            "hit" => self.open(rest),
            "banner" => {
                if let Some((banner, _)) = self.banner.take() {
                    self.open(&banner.key.pane);
                }
            }
            "new-terminal" => self.new_tab(),
            "reset" => *self = Self::new(self.now),
            _ => self.compose_tap(id),
        }
    }

    /// A new tab with a shell in the space on screen, as the official app's +.
    fn new_tab(&mut self) {
        let name = yebisu_parity::demo::DOCUMENT;
        let (document, version) = self.herd.document(name);
        let mut document = document.clone();
        let on = self.herd.terminal(&self.pane).ok().map(Record::machine);
        let on = on
            .filter(|m| *m != yebisu_parity::demo::MACHINE)
            .map(str::to_owned);
        let Some(space) = self
            .spaces()
            .into_iter()
            .find(|s| s.tabs.iter().any(|t| t.id == self.tab))
        else {
            return;
        };
        let id = format!("tbweb{:027x}", self.now);
        let start = Start {
            cwd: Some(space.folder),
            keep: true,
            labels: BTreeMap::from([
                ("herdr.space".to_owned(), space.id.clone()),
                ("herdr.tab".to_owned(), id.clone()),
                (SEEN_LABEL.to_owned(), "0".to_owned()),
            ]),
            on,
            ..Start::default()
        };
        let address = match self.herd.run(start) {
            Ok(address) => address,
            Err(error) => {
                self.notice = error.to_string();
                return;
            }
        };
        let tab = json!({"id": id, "name": "shell", "root": {"id": id, "type": "row", "children": [
            {"id": format!("p-{address}"), "type": "block", "content": {"terminal": address}}]}});
        let spaces = document.get_mut("spaces").and_then(Value::as_array_mut);
        let found = spaces.and_then(|all| all.iter_mut().find(|s| text(s, "id") == space.id));
        if let Some(tabs) = found
            .and_then(|s| s.get_mut("tabs"))
            .and_then(Value::as_array_mut)
        {
            tabs.push(tab);
        }
        if self.herd.set_document(name, document, version).is_ok() {
            self.open(&address);
        }
    }
}
