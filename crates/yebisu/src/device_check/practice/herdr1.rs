//! A Herdr 1 daemon: workspaces, tabs and panes on the host, drawn there and
//! sent as cells over the endpoint protocol.
use super::{
    chord,
    decode::Decoder,
    host::{Daemon, Link, LinkId},
    orders::{Orders, image},
    pane::Pane,
    shell::{REPORT_KEYS, REPORT_NO_KEYS},
};
use serde_json::{Value, json};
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
use yebisu_check::{catalog::Act, event::Received};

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
    request: Value,
}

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
}

impl Herdr1 {
    pub(super) fn new(host: &'static str) -> Self {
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
        };
        daemon.start_programs();
        daemon
    }

    fn start_programs(&mut self) {
        let ids: Vec<String> = self.board.panes().into_iter().map(str::to_owned).collect();
        self.panes.clear();
        for id in ids {
            self.open_pane(id);
        }
    }

    fn open_pane(&mut self, id: String) {
        let name = format!("{}/{id}", self.orders.host);
        self.panes
            .insert(id, Pane::new(&name, self.size.cols, self.size.rows));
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
        self.orders.requested("attach", None);
        let hello: Option<EndpointClientHello> = serde_json::from_str(data).ok();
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
        let snapshot = self.board.snapshot(&self.boot_id(), self.revision);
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
                    pane.resize(inner.width, inner.height);
                }
            }
        }
        if let Some((_, pane)) = &mut self.popup {
            let size = frame::popup_size(self.size);
            pane.resize(size.cols, size.rows);
        }
        let boot = self.boot_id();
        let popup = self.popup.as_ref().map(|(id, pane)| (*id, pane));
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

    /// Tells every viewer about the board, then shows it.
    fn publish(&mut self) {
        self.revision += 1;
        let snapshot = self.board.snapshot(&self.boot_id(), self.revision);
        if let Ok(snapshot) = serde_json::to_string(&snapshot) {
            for seat in self.seats.iter_mut().filter(|seat| seat.size.is_some()) {
                Self::control(seat, ENDPOINT_SNAPSHOT_KIND, snapshot.clone());
            }
        }
        self.refresh();
    }

    /// The program that gets input for `pane`, a popup's name included.
    fn program(&mut self, pane: &str) -> Option<&mut Pane> {
        match &mut self.popup {
            Some((id, popup)) if *id == pane => Some(popup),
            _ => self.panes.get_mut(pane),
        }
    }

    /// Where the host's own typing goes.
    fn front(&self) -> Option<String> {
        let popup = self.popup.as_ref().map(|(id, _)| *id);
        popup.or(self.board.focused()).map(str::to_owned)
    }

    /// Does `act` to the program in front, or records that none was there.
    fn on_front(&mut self, did: &str, act: impl FnOnce(&mut Pane)) {
        let front = self.front().filter(|pane| self.program(pane).is_some());
        let Some(front) = front else {
            return self.orders.did(&format!("failed {did}"));
        };
        self.orders.did(did);
        if let Some(pane) = self.program(&front) {
            act(pane);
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
    fn input(&mut self, link: LinkId, pane: &str, what: Received) {
        self.orders.received(pane, what.clone());
        if self.connected(link)
            && let Some(program) = self.program(pane)
        {
            program.input(&what);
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
                self.orders.requested("pane.wheel", Some(pane.to_owned()));
                let lines = i32::from((*lines).max(1));
                let up = matches!(kind, ClientMouseKind::ScrollUp);
                if let Some(program) = self.program(pane) {
                    program.screen.scroll(if up { lines } else { -lines });
                    self.dirty = true;
                }
                continue;
            }
            for what in chord::semantic(event) {
                self.input(link, pane, what);
            }
        }
    }

    /// Answers one request of the app.
    fn answer(&mut self, Command { link, request }: Command) {
        let method = request["method"].as_str().unwrap_or_default();
        let board = COMMANDS.contains(&method);
        let result = if board && self.orders.refuses() {
            self.orders.did(&format!("refused {method}"));
            Err(("refused", "the practice host refused this command"))
        } else if board {
            self.command(link, method, &request["params"])
                .map(|()| json!({"type": "ok"}))
                .map_err(|code| (code, code))
        } else {
            self.read_pane(method, &request["params"])
                .map_err(|code| (code, code))
        };
        if self.dirty {
            self.refresh();
        }
        let id = &request["id"];
        let body = match result {
            Ok(result) => json!({"id": id, "result": result}),
            Err((code, message)) => json!({"id": id, "error": {"code": code, "message": message}}),
        };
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

    fn command(&mut self, link: LinkId, method: &str, params: &Value) -> Result<(), Refusal> {
        if method == "client_shell.surface.set" {
            if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
                seat.active = params["active"] != false;
                self.dirty = true;
            }
            return Ok(());
        }
        let changed = self.board.apply(method, params)?;
        for pane in &changed.closed {
            self.panes.remove(pane);
        }
        if let Some(pane) = changed.opened {
            self.open_pane(pane);
        }
        self.publish();
        Ok(())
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

    fn dialed(&mut self, link: Link) -> bool {
        if self.orders.up {
            self.seats.push(Seat {
                link,
                size: None,
                active: false,
                sent: Sent::default(),
                report_all: false,
                broken: false,
                dropped: false,
            });
        }
        self.orders.up
    }

    fn message(&mut self, link: LinkId, message: Mail) {
        let message = match message {
            Mail::Message(message) => *message,
            Mail::Unreadable(bytes) => {
                // The daemon hangs up on what it cannot read.
                self.orders.received("wire", chord::raw(&bytes));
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
                self.input(link, &pane.unwrap_or_default(), image(&data));
            }
            // The app never sends these two; if it did, it would be input.
            ClientMessage::Input { data } => {
                let pane = self.front().unwrap_or_default();
                let mut decoder = Decoder::default();
                let found = decoder.feed(&data, false);
                for what in found.into_iter().chain(decoder.finish()) {
                    self.input(link, &pane, what);
                }
            }
            message @ (ClientMessage::AttachMouse { .. } | ClientMessage::AttachScroll { .. }) => {
                let pane = self.front().unwrap_or_default();
                self.input(link, &pane, chord::raw(name(&message).as_bytes()));
            }
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let Ok(request) = serde_json::from_str::<Value>(&request) else {
                    self.orders.received("wire", chord::raw(request.as_bytes()));
                    return;
                };
                let params = &request["params"];
                let target = ["target_pane_id", "pane_id", "tab_id", "workspace_id"]
                    .iter()
                    .find_map(|key| params[key].as_str());
                let method = request["method"].as_str().unwrap_or_default();
                self.orders.requested(method, target.map(str::to_owned));
                if self.connected(link) {
                    self.orders.queue(Command { link, request });
                }
            }
            ClientMessage::ClientShellResize { surface_size, .. } => {
                let size = format!("{}x{}", surface_size.cols, surface_size.rows);
                self.orders.requested("resize", Some(size));
                if let Some(seat) = self.seats.iter_mut().find(|seat| seat.link.id == link) {
                    seat.size = Some(surface_size);
                    self.size = surface_size;
                    self.dirty = true;
                }
            }
            ClientMessage::ClientShellFocus { focused } => {
                let method = if focused { "focus" } else { "blur" };
                self.orders.requested(method, None);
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
        match act {
            Act::Shell { line, .. } => {
                self.on_front(&format!("shell {line}"), |pane| {
                    pane.run_from_host(line);
                });
            }
            Act::Print { text, .. } => {
                self.on_front("print", |pane| {
                    pane.print(text);
                });
            }
            Act::Indent { left, .. } => {
                self.on_front(&format!("indent {left}"), |pane| {
                    pane.indent(*left);
                });
            }
            Act::ReportKeys { on, .. } => {
                self.on_front(&super::switched("report_keys", *on), |pane| {
                    pane.set_mode(if *on { REPORT_KEYS } else { REPORT_NO_KEYS });
                });
            }
            Act::FocusPane { pane, .. } => {
                if self.board.focus_pane(pane).is_err() {
                    return self.orders.did(&format!("failed focus_pane {pane}"));
                }
                self.orders.did(&format!("focus_pane {pane}"));
                return self.publish();
            }
            Act::Popup { show, .. } => {
                self.orders.did(super::switched("popup", *show).as_str());
                // A popup that replaces another is another terminal.
                let name = match &self.popup {
                    Some(("popup", _)) => "popup2",
                    _ => "popup",
                };
                let size = frame::popup_size(self.size);
                self.popup = show.then(|| {
                    let prompt = format!("{}/{name}", self.orders.host);
                    (name, Pane::new(&prompt, size.cols, size.rows))
                });
            }
            Act::Delay { ms, .. } => {
                self.orders.did(&format!("delay {ms}"));
                self.orders.set_delay(*ms);
            }
            Act::Refuse { .. } => {
                self.orders.did("refuse");
                self.orders.refuse_next();
            }
            Act::Drop { .. } => {
                self.orders.did("drop");
                self.orders.up = false;
                self.hang_up();
            }
            Act::Restore { .. } => {
                self.orders.did("restore");
                self.orders.up = true;
            }
            Act::Restart { .. } => {
                self.orders.did("restart");
                self.hang_up();
                self.orders.set_delay(0);
                self.orders.refuses();
                self.boot += 1;
                self.revision = 1;
                self.board = Board::new();
                self.popup = None;
                self.start_programs();
            }
            Act::Incompatible { on, .. } => {
                self.orders
                    .did(super::switched("incompatible", *on).as_str());
                self.orders.incompatible = *on;
                if *on {
                    // A daemon changes its version by starting again.
                    self.hang_up();
                }
            }
            Act::Open { .. } => {
                // The gesture's start: nothing is left of the one before, and
                // the connection stays.
                self.orders.did("open");
                (self.orders.up, self.orders.incompatible) = (true, false);
                self.orders.set_delay(0);
                self.orders.refuses();
                self.board = Board::new();
                self.popup = None;
                self.start_programs();
                return self.publish();
            }
            // The app's own, and what `practice::unable` refuses.
            Act::Set { .. }
            | Act::CopyText { .. }
            | Act::CopyImage { .. }
            | Act::Auto { .. }
            | Act::Run { .. }
            | Act::Arrange { .. }
            | Act::Fault { .. }
            | Act::Agent { .. } => {}
        }
        self.dirty = true;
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

impl Herdr1 {
    /// Breaks every connection, with the commands that wait on them. The
    /// client takes a socket that closes before the welcome for a daemon too
    /// old to know the protocol, and the app never dials that one again, so a
    /// connection that has not said hello gets its welcome first.
    fn hang_up(&mut self) {
        self.seats.retain(|seat| seat.size.is_none());
        for seat in &mut self.seats {
            seat.dropped = true;
        }
        self.orders.forget(|_| false);
    }
}

#[cfg(test)]
#[path = "herdr1_tests.rs"]
mod tests;
