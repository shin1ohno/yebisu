//! A Herdr 1 daemon: workspaces, tabs and panes on the host, drawn there and
//! sent as cells over the endpoint protocol.
use super::{
    Shared,
    arrange::{Greeting, State},
    chord,
    decode::Decoder,
    host::{Daemon, Link, LinkId, Slow},
    orders::{Orders, image, size},
    pane::Pane,
};
use serde_json::{Map, Value, json};
use sheprd_client::{
    protocol::{
        ClientClipboardImageTarget, ClientMessage, ClientMouseKind, ClientPaneInputEvent,
        ClientSurfaceSize, MAX_CLIPBOARD_IMAGE_FRAME_SIZE, MAX_FRAME_SIZE, ServerMessage,
        decode_payload, encode_message,
        endpoint::{
            BLOB_CODEC_V1, ENDPOINT_HELLO_KIND, ENDPOINT_PROTOCOL_GENERATION,
            ENDPOINT_SNAPSHOT_KIND, ENDPOINT_WELCOME_KIND, EndpointClientHello,
            EndpointServerWelcome, INPUT_CODEC_V1, SNAPSHOT_CODEC_V1, SURFACE_CODEC_V1,
        },
    },
    scrollback::{CopySearchParams, SearchDirection},
};
use std::{
    collections::BTreeMap,
    io::{self, BufReader, Read},
    os::unix::net::UnixStream,
    time::Instant,
};
use yebisu_check::{
    catalog::{Act, FaultKind},
    event::{Received, Spot},
};

mod acts;
mod board;
mod frame;
mod tree;
use board::{Board, COMMANDS, Refusal};
use frame::{Picture, Sent};

/// What the app asks about a pane without changing the board.
const READS: [&str; 3] = ["pane.copy_search", "pane.link.resolve", "pane.scroll"];
/// Matches a search returns around the current one.
const MATCHES: usize = 256;

/// What a connection carries: a message, or bytes that are none.
pub(super) enum Mail {
    Message(Box<ClientMessage>),
    Unreadable(Vec<u8>),
}

/// One connection.
struct Seat {
    link: Link,
    /// Set by the hello.
    size: Option<ClientSurfaceSize>,
    /// The app wants frames.
    active: bool,
    /// The app says that the user looks at it; it does until it says not.
    focused: bool,
    sent: Sent,
    /// What the app was last told about key reports.
    report_all: bool,
    /// A write failed; the reader's end follows.
    broken: bool,
    /// The host hung up before the hello (`hang_up`).
    dropped: bool,
}

struct Command {
    link: LinkId,
    task: Task,
}

enum Task {
    Request(Value),
    /// The command is done; only its reply still has to go out.
    Reply {
        request: Value,
        result: Result<Value, Refusal>,
    },
}

/// What the app does by itself when a host comes to the front or leaves it. No
/// fault is meant for it.
const SURFACE: &str = "client_shell.surface.set";

pub(super) struct Herdr1 {
    orders: Orders<Command>,
    seats: Vec<Seat>,
    board: Board,
    panes: BTreeMap<String, Pane>,
    popup: Option<(&'static str, Pane)>,
    boot: u32,
    revision: u64,
    size: ClientSurfaceSize,
    /// Something may look different since the last frames.
    dirty: bool,
    /// What is wrong with the answer to the next command.
    fault: Option<FaultKind>,
    shared: Shared,
}

impl Herdr1 {
    pub(super) fn new(host: &'static str, shared: Shared) -> Self {
        let mut daemon = Self {
            orders: Orders::new(host),
            seats: Vec::new(),
            board: Board::new(),
            panes: BTreeMap::new(),
            popup: None,
            boot: 1,
            revision: 1,
            size: ClientSurfaceSize { cols: 80, rows: 24 },
            dirty: false,
            fault: None,
            shared,
        };
        daemon.start_programs();
        daemon
    }

    fn start_programs(&mut self) {
        let ids: Vec<String> = self.board.panes().into_iter().map(str::to_owned).collect();
        self.panes.clear();
        for id in ids {
            self.open_pane(id, &Greeting::default());
        }
    }

    fn open_pane(&mut self, id: String, greeting: &Greeting) {
        let name = format!("{}/{id}", self.orders.host);
        let pane = Pane::new(&name, self.size.cols, self.size.rows, greeting);
        self.panes.insert(id, pane);
    }

    fn boot_id(&self) -> String {
        format!("{}-boot-{}", self.orders.host, self.boot)
    }

    fn send(seat: &mut Seat, message: &ServerMessage) {
        let written = encode_message(message, MAX_FRAME_SIZE)
            .map_err(|error| io::Error::other(error.to_string()))
            .and_then(|bytes| seat.link.write(&bytes));
        if !seat.broken && written.is_err() {
            seat.broken = true;
            // The reader ends with the socket, and `gone` takes the seat.
            seat.link.close();
        }
    }

    fn control(seat: &mut Seat, kind: &str, data: String) {
        let kind = kind.to_owned();
        Self::send(seat, &ServerMessage::EndpointControl { kind, data });
    }

    fn hello(&mut self, link: LinkId, data: &str) {
        let hello: Option<EndpointClientHello> = serde_json::from_str(data).ok();
        let screen = hello.as_ref().map(|hello| hello.surface_size);
        let mut args = screen.map_or_else(Map::new, |screen| size(screen.cols, screen.rows));
        args.insert("link".to_owned(), link.into());
        self.orders.asked("attach", None, args);
        let incompatible = self.orders.incompatible;
        let welcome = EndpointServerWelcome {
            // A daemon answers a hello it cannot serve with its own generation.
            generation: ENDPOINT_PROTOCOL_GENERATION + u32::from(incompatible),
            server_version: if incompatible {
                "99.0.0".to_owned()
            } else {
                sheprd_client::MIN_HERDR_VERSION.to_owned()
            },
            snapshot_codec: SNAPSHOT_CODEC_V1.to_owned(),
            surface_codec: SURFACE_CODEC_V1.to_owned(),
            input_codec: INPUT_CODEC_V1.to_owned(),
            blob_codec: BLOB_CODEC_V1.to_owned(),
            methods: COMMANDS
                .iter()
                .chain(&READS)
                .map(|m| (*m).to_owned())
                .collect(),
            capabilities: [
                "surface_interest",
                "presentation_effects_fence",
                "health_check",
            ]
            .map(str::to_owned)
            .to_vec(),
            error: None,
        };
        let snapshot = self.snapshot();
        let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) else {
            return;
        };
        let (Some(hello), Ok(welcome), Ok(snapshot)) = (
            hello,
            serde_json::to_string(&welcome),
            serde_json::to_string(&snapshot),
        ) else {
            return seat.link.close();
        };
        Self::control(seat, ENDPOINT_WELCOME_KIND, welcome);
        if seat.dropped {
            return self.seats.retain(|seat| seat.link.id != link);
        }
        if incompatible {
            return;
        }
        self.orders.did("sent snapshot");
        Self::control(seat, ENDPOINT_SNAPSHOT_KIND, snapshot);
        seat.active = hello.surface_active;
        seat.size = Some(hello.surface_size);
        self.size = hello.surface_size;
        self.dirty = true;
    }

    /// Gives the visible programs their sizes, then sends every viewer what
    /// changed for it.
    fn refresh(&mut self) {
        self.dirty = false;
        let tab = self.board.tab();
        if let Some(tab) = tab {
            let areas = frame::areas(&tab.root, &tab.focused, tab.zoomed, self.size);
            for (id, area) in &areas {
                if let Some(pane) = self.panes.get_mut(*id) {
                    let inner = frame::inner(*area, areas.len() > 1, pane.screen.alternate());
                    pane.fit(inner.width, inner.height);
                }
            }
        }
        if let Some((_, pane)) = &mut self.popup {
            let size = frame::popup_size(self.size);
            pane.fit(size.cols, size.rows);
        }
        self.tell_blocks();
        let tab = self.board.tab();
        let boot = self.boot_id();
        let popup = self.popup.as_ref().map(|(id, pane)| (*id, pane));
        let reporting = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.screen.reports_keys());
        self.shared
            .set_reports(reporting.map(|(id, _)| id.clone()).collect());
        let report_all = popup
            .map(|(_, pane)| pane)
            .or_else(|| self.panes.get(self.board.focused()?))
            .is_some_and(|pane| pane.screen.reports_keys());
        for seat in self.seats.iter_mut().filter(|seat| !seat.broken) {
            let Some(size) = seat.size.filter(|_| seat.active) else {
                continue;
            };
            let areas = tab.map_or_else(Vec::new, |tab| {
                frame::areas(&tab.root, &tab.focused, tab.zoomed, size)
            });
            let focused = self.board.focused();
            let picture = Picture::new(&areas, focused, &self.panes, popup, size);
            if let Some(message) = seat.sent.message(&boot, self.revision, picture) {
                Self::send(seat, &message);
            }
            if seat.report_all != report_all {
                seat.report_all = report_all;
                let enabled = report_all;
                Self::send(
                    seat,
                    &ServerMessage::ClientShellKeyboardReportAll { enabled },
                );
            }
        }
    }

    /// Says where the texts to be selected lie on the painted grid. A popup's
    /// place is the app's, so a text in one has none.
    fn tell_blocks(&mut self) {
        let Some(tab) = self.board.tab() else {
            return;
        };
        let areas = frame::areas(&tab.root, &tab.focused, tab.zoomed, self.size);
        for (id, area) in &areas {
            let Some(pane) = self.panes.get_mut(*id) else {
                continue;
            };
            let inner = frame::inner(*area, areas.len() > 1, pane.screen.alternate());
            if let Some((row, column, columns)) = pane.moved_block() {
                let text = pane.block_text();
                self.orders.block(Spot {
                    pane: (*id).to_owned(),
                    row: inner.y + row,
                    column: inner.x + column,
                    columns,
                    text,
                });
            }
        }
    }

    fn snapshot(&self) -> sheprd_client::protocol::ClientShellSnapshot {
        let mut snapshot = self.board.snapshot(&self.boot_id(), self.revision);
        // A daemon tells its keys also when its config names none.
        let keys = self.shared.profile();
        snapshot.server_keybindings_toml = Some(keys.unwrap_or_else(|| "[keys]\n".to_owned()));
        snapshot
    }

    /// Whether anybody hears what the host tells its viewers.
    fn has_viewer(&self) -> bool {
        self.seats.iter().any(|seat| seat.size.is_some())
    }

    /// Tells every viewer about the board, without a frame.
    fn announce(&mut self) {
        self.revision += 1;
        if self.has_viewer()
            && let Ok(snapshot) = serde_json::to_string(&self.snapshot())
        {
            self.orders.did("sent snapshot");
            for seat in self.seats.iter_mut().filter(|seat| seat.size.is_some()) {
                Self::control(seat, ENDPOINT_SNAPSHOT_KIND, snapshot.clone());
            }
        }
        self.dirty = true;
    }

    /// Tells every viewer about the board, then shows it.
    fn publish(&mut self) {
        self.announce();
        self.refresh();
    }

    /// The program that gets input for `pane`, a popup's name included.
    fn program(&mut self, pane: &str) -> Option<&mut Pane> {
        match &mut self.popup {
            Some((id, popup)) if *id == pane => Some(popup),
            _ => self.panes.get_mut(pane),
        }
    }

    /// Whether the connection still stands. What arrives after its end was
    /// sent before: it is recorded, and nothing comes of it.
    fn connected(&self, link: LinkId) -> bool {
        let mut seats = self.seats.iter();
        seats.any(|seat| seat.link.id == link && !seat.dropped)
    }

    /// Records what reached `pane`, whether or not the pane still exists: a
    /// late delivery must show. Only a live connection's input runs.
    fn input(&mut self, link: LinkId, pane: &str, what: Received, bytes: Option<&[u8]>) {
        self.orders.received(link, pane, what.clone(), bytes);
        if self.connected(link)
            && let Some(program) = self.program(pane)
        {
            program.input(&what, bytes);
            self.dirty = true;
        }
    }

    fn events(&mut self, link: LinkId, pane: &str, events: &[ClientPaneInputEvent]) {
        for event in events {
            let reads_mouse = self.program(pane).is_some_and(|pane| pane.screen.mouse());
            if let ClientPaneInputEvent::Mouse { kind, lines, .. } = event
                && let ClientMouseKind::ScrollUp | ClientMouseKind::ScrollDown = kind
                && !reads_mouse
            {
                // The daemon scrolls its own view; the program gets nothing.
                let lines = i32::from((*lines).max(1));
                let up = matches!(kind, ClientMouseKind::ScrollUp);
                let lines = if up { lines } else { -lines };
                let args = Map::from_iter([("lines".to_owned(), lines.into())]);
                self.orders.asked("pane.wheel", Some(pane.to_owned()), args);
                self.orders.scrolled(pane, lines.into());
                if let Some(program) = self.program(pane) {
                    program.screen.scroll(lines);
                    self.dirty = true;
                }
                continue;
            }
            for what in chord::semantic(event) {
                self.input(link, pane, what, None);
            }
        }
    }

    /// Takes a request of the app in its turn. `fault snapshot_first` is the
    /// one thing that happens before its turn: the board changes at once, and
    /// only the reply waits for the delay.
    fn take(&mut self, link: LinkId, request: Value) {
        let method = request["method"].as_str().unwrap_or_default();
        let early = self.fault == Some(FaultKind::SnapshotFirst)
            && is_command(method)
            && self.orders.idle()
            && !self.orders.refusing();
        let task = if early {
            self.fault = None;
            self.orders.did("fault snapshot_first");
            let result = self.command(link, method, &request["params"]);
            self.refresh();
            Task::Reply { request, result }
        } else {
            Task::Request(request)
        };
        self.orders.queue(Command { link, task });
    }

    /// Answers one request of the app.
    fn answer(&mut self, Command { link, task }: Command) {
        let request = match task {
            Task::Reply { request, result } => return self.reply(link, &request, result),
            Task::Request(request) => request,
        };
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        let command = is_command(method);
        if command && self.orders.refuses() {
            return self.reply(link, &request, Err("refused"));
        }
        match self.fault.filter(|_| command) {
            Some(FaultKind::AckOnly) => {
                self.fault = None;
                self.orders.did("fault ack_only");
                return self.reply(link, &request, Ok(json!({"type": "ok"})));
            }
            Some(FaultKind::Burst) => return self.burst(link, &request),
            _ => {}
        }
        let result = if command || method == SURFACE {
            self.command(link, method, params)
        } else {
            self.read_pane(method, params)
        };
        if self.dirty {
            self.refresh();
        }
        self.reply(link, &request, result);
    }

    /// The snapshot of a command, its reply, and the next snapshot with its
    /// surface in one write: the focus goes on to the pane after the one the
    /// command left it on.
    fn burst(&mut self, link: LinkId, request: &Value) {
        self.fault = None;
        self.orders.did("fault burst");
        for seat in &mut self.seats {
            seat.link.hold();
        }
        let method = request["method"].as_str().unwrap_or_default();
        let result = self.command(link, method, &request["params"]);
        let done = result.is_ok();
        self.reply(link, request, result);
        if done {
            self.board.focus_next();
            self.publish();
        }
        for seat in &mut self.seats {
            if seat.link.release().is_err() && !seat.broken {
                seat.broken = true;
                seat.link.close();
            }
        }
    }

    fn reply(&mut self, link: LinkId, request: &Value, result: Result<Value, Refusal>) {
        let method = request["method"].as_str().unwrap_or_default();
        let id = &request["id"];
        let (did, body) = match result {
            Ok(result) => ("answered", json!({"id": id, "result": result})),
            Err(code) => {
                let message = match code {
                    "refused" => "the practice host refused this command",
                    code => code,
                };
                let error = json!({"code": code, "message": message});
                ("refused", json!({"id": id, "error": error}))
            }
        };
        self.orders.did(&format!("{did} {method}"));
        let message = ServerMessage::ClientShellEndpointResponseChunk {
            boot_id: self.boot_id(),
            request_id: id.as_str().unwrap_or_default().to_owned(),
            final_chunk: true,
            data: body.to_string().into_bytes(),
        };
        if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
            Self::send(seat, &message);
        }
    }

    /// Changes the board and tells the viewers; the frames are for the caller.
    fn command(&mut self, link: LinkId, method: &str, params: &Value) -> Result<Value, Refusal> {
        if method == SURFACE {
            if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
                seat.active = params["active"] != false;
                self.dirty = true;
            }
            return Ok(json!({"type": "ok"}));
        }
        let changed = self.board.apply(method, params)?;
        for pane in &changed.closed {
            self.panes.remove(pane);
        }
        if let Some(pane) = changed.opened {
            self.open_pane(pane, &Greeting::default());
        }
        self.announce();
        Ok(json!({"type": "ok"}))
    }

    fn read_pane(&mut self, method: &str, params: &Value) -> Result<Value, Refusal> {
        let id = params["pane_id"].as_str().unwrap_or_default().to_owned();
        let pane = self.panes.get_mut(&id).ok_or("pane_not_found")?;
        let content = pane.screen.content();
        if params["content_revision"]
            .as_u64()
            .is_some_and(|seen| seen != content)
        {
            return Err("stale_content");
        }
        match method {
            "pane.scroll" => {
                let offset = params["offset_from_bottom"]
                    .as_u64()
                    .ok_or("invalid_params")?;
                let now = pane.screen.offset() as i64;
                let lines = i64::try_from(offset)
                    .unwrap_or(i64::MAX)
                    .saturating_sub(now);
                self.orders.scrolled(&id, lines);
                pane.screen
                    .scroll_to(usize::try_from(offset).unwrap_or(usize::MAX));
                self.dirty = true;
                Ok(json!({"type": "ok"}))
            }
            "pane.link.resolve" => {
                let cell = |key: &str| {
                    let value = params[key].as_u64().ok_or("invalid_params")?;
                    u16::try_from(value).map_err(|_| "invalid_params")
                };
                let rows = pane.screen.address_at(cell("viewport_row")?, cell("col")?);
                let regions: Vec<Value> = rows
                    .iter()
                    .map(|(row, first, last)| {
                        json!({"row": row, "start_col": first, "end_col": last})
                    })
                    .collect();
                Ok(json!({"type": "pane_link_resolved", "regions": regions}))
            }
            "pane.copy_search" => {
                let params: CopySearchParams =
                    serde_json::from_value(params.clone()).map_err(|_| "invalid_params")?;
                Ok(search(&pane.screen.search(&params.query), &params))
            }
            _ => Err("method_not_found"),
        }
    }

    fn end_programs(&mut self) {
        if self.popup.as_ref().is_some_and(|(_, pane)| pane.exited()) {
            self.popup = None;
            self.dirty = true;
        }
        let ended: Vec<String> = (self.panes.iter())
            .filter(|(_, pane)| pane.exited())
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ended {
            for gone in self.board.close_pane(id).unwrap_or_default() {
                self.panes.remove(&gone);
            }
        }
        if !ended.is_empty() {
            self.publish();
        }
    }
}

/// Changes the board when the user asks for it.
fn is_command(method: &str) -> bool {
    COMMANDS.contains(&method) && method != SURFACE
}

/// What the record keeps of a command besides its target.
fn arguments(method: &str, params: &Value) -> Map<String, Value> {
    const NAMES: [(&str, &str); 4] = [
        // keep-sorted start
        ("direction", "direction"),
        ("label", "label"),
        ("mode", "mode"),
        ("query", "query"),
        // keep-sorted end
    ];
    let mut names = NAMES.to_vec();
    if method == "pane.scroll" {
        names.push(("offset_from_bottom", "offset"));
    }
    names
        .into_iter()
        .filter_map(|(key, name)| {
            let value = params.get(key).filter(|value| !value.is_null())?;
            Some((name.to_owned(), value.clone()))
        })
        .collect()
}

/// A page of the matches around the next one, as Herdr counts it.
fn search(found: &[sheprd_client::scrollback::TextRange], params: &CopySearchParams) -> Value {
    let (origin_start, origin_end) = params
        .previous
        .map_or((params.cursor, params.cursor), |p| (p.start, p.end));
    let current = match params.direction {
        SearchDirection::Forward => found
            .iter()
            .position(|range| range.start > origin_end)
            .or((!found.is_empty()).then_some(0)),
        SearchDirection::Backward => found
            .iter()
            .rposition(|range| range.end < origin_start)
            .or(found.len().checked_sub(1)),
    };
    let first = current.unwrap_or(0).saturating_sub(MATCHES / 2);
    let page = &found[first..found.len().min(first + MATCHES)];
    json!({
        "type": "pane_copy_search",
        "pane_id": params.pane_id,
        "content_revision": params.content_revision,
        "matches": page,
        "total": found.len(),
        "current": current.map(|index| index - first),
        "current_global": current,
    })
}

/// A message's name without its content.
fn name(message: &ClientMessage) -> String {
    let text = format!("{message:?}");
    text.chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

impl Daemon for Herdr1 {
    type Message = Mail;

    fn read(_: bool, stream: &mut BufReader<UnixStream>) -> io::Result<Mail> {
        let mut prefix = [0; 4];
        stream.read_exact(&mut prefix)?;
        let length = u32::from_le_bytes(prefix) as usize;
        if length == 0 || length > MAX_CLIPBOARD_IMAGE_FRAME_SIZE {
            return Ok(Mail::Unreadable(prefix.to_vec()));
        }
        let mut payload = vec![0; length];
        stream.read_exact(&mut payload)?;
        Ok(match decode_payload(&payload) {
            Ok(message) => Mail::Message(Box::new(message)),
            Err(_) => Mail::Unreadable(payload),
        })
    }

    fn dialed(&mut self, link: Link) -> Option<Slow> {
        let taken = self.orders.dialed();
        if taken.is_some() {
            self.seats.push(Seat {
                link,
                size: None,
                active: false,
                focused: true,
                sent: Sent::default(),
                report_all: false,
                broken: false,
                dropped: false,
            });
        }
        taken
    }

    fn message(&mut self, link: LinkId, message: Mail) {
        let message = match message {
            Mail::Message(message) => *message,
            Mail::Unreadable(bytes) => {
                // The daemon hangs up on what it cannot read.
                self.orders.received(link, "wire", chord::raw(&bytes), None);
                self.seats.retain(|seat| seat.link.id != link);
                return;
            }
        };
        match message {
            ClientMessage::ClientShellPaneInput { pane_id, events } => {
                self.events(link, &pane_id, &events);
            }
            ClientMessage::ClientShellPopupInput {
                terminal_id,
                events,
            } => self.events(link, &terminal_id, &events),
            ClientMessage::ClipboardImage { target, data, .. } => {
                let pane = match target {
                    ClientClipboardImageTarget::Pane(id)
                    | ClientClipboardImageTarget::Popup(id) => Some(id),
                    ClientClipboardImageTarget::DirectTerminal => self.front(),
                };
                self.input(link, &pane.unwrap_or_default(), image(&data), None);
            }
            // The app never sends these two; if it did, it would be input.
            ClientMessage::Input { data } => {
                let pane = self.front().unwrap_or_default();
                let mut decoder = Decoder::default();
                let found = decoder.feed(&data, false);
                for (what, bytes) in found.into_iter().chain(decoder.finish()) {
                    self.input(link, &pane, what, Some(&bytes));
                }
            }
            message @ (ClientMessage::AttachMouse { .. } | ClientMessage::AttachScroll { .. }) => {
                let pane = self.front().unwrap_or_default();
                let what = chord::raw(name(&message).as_bytes());
                self.input(link, &pane, what, None);
            }
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let Ok(request) = serde_json::from_str::<Value>(&request) else {
                    let what = chord::raw(request.as_bytes());
                    self.orders.received(link, "wire", what, None);
                    return;
                };
                let params = &request["params"];
                let target = ["target_pane_id", "pane_id", "tab_id", "workspace_id"]
                    .iter()
                    .find_map(|key| params[key].as_str());
                let method = request["method"].as_str().unwrap_or_default();
                self.orders
                    .asked(method, target.map(str::to_owned), arguments(method, params));
                if self.connected(link) {
                    self.take(link, request);
                }
            }
            ClientMessage::ClientShellResize { surface_size, .. } => {
                let ClientSurfaceSize { cols, rows } = surface_size;
                let target = format!("{cols}x{rows}");
                self.orders.asked("resize", Some(target), size(cols, rows));
                if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
                    seat.size = Some(surface_size);
                    self.size = surface_size;
                    self.dirty = true;
                }
            }
            ClientMessage::ClientShellFocus { focused } => {
                let method = if focused { "focus" } else { "blur" };
                self.orders.requested(method, None);
                if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
                    seat.focused = focused;
                }
            }
            ClientMessage::EndpointControl { kind, data } if kind == ENDPOINT_HELLO_KIND => {
                self.hello(link, &data);
            }
            ClientMessage::EndpointControl { kind, .. } => {
                self.orders.requested(&kind, None);
                let seat = self.seats.iter_mut().find(|seat| seat.link.id == link);
                if let Some(seat) = seat
                    && kind == "endpoint.health.ping.v1"
                {
                    Self::control(seat, "endpoint.health.pong.v1", String::new());
                }
            }
            other => self.orders.requested(&name(&other), None),
        }
    }

    fn gone(&mut self, link: LinkId) {
        let seats = self.seats.len();
        self.seats.retain(|seat| seat.link.id != link);
        if self.seats.len() < seats {
            self.orders.requested("detach", None);
        }
        self.orders.forget(|command| command.link != link);
    }

    fn act(&mut self, act: &Act) {
        self.perform(act);
    }

    fn due(&self) -> Option<Instant> {
        let popup = self.popup.as_ref().map(|(_, pane)| pane);
        let programs = self.panes.values().chain(popup).filter_map(Pane::due);
        programs.chain(self.orders.due()).min()
    }

    fn tick(&mut self, now: Instant) {
        while let Some(command) = self.orders.next(now) {
            self.answer(command);
        }
        let popup = self.popup.as_mut().map(|(_, pane)| pane);
        for pane in self.panes.values_mut().chain(popup) {
            self.dirty |= !pane.step(now).is_empty();
        }
        self.end_programs();
        if self.dirty {
            self.refresh();
        }
    }
}

#[cfg(test)]
#[path = "herdr1_tests.rs"]
mod tests;
