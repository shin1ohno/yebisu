//! A herdr-core: terminals that stream their raw output, and documents. The
//! app draws the terminals and keeps tabs, panes and focus itself, so this
//! host has no shared focus and no popup.
use super::{
    chord,
    decode::Decoder,
    host::{Daemon, Link, LinkId},
    orders::{Orders, image},
    pane::Pane,
    shell::{IMAGE_PATH, REPORT_KEYS, REPORT_NO_KEYS},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sheprd_core_client::{
    Method,
    frame::{HEADER, Kind, MAX_PAYLOAD, encode},
    hello::{GENERATION, MIN_VERSION},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{self, BufRead, BufReader, Read},
    os::unix::net::UnixStream,
    time::Instant,
};
use yebisu_check::catalog::Act;

mod docs;
use docs::Docs;

/// Unread bytes herdr-core allows a viewer.
const CREDIT: usize = 256 << 10;
/// The largest piece of output in one frame.
const PIECE: usize = 16 << 10;
/// A program waits while a viewer is this far behind.
const BEHIND: usize = 256 << 10;
/// The longest hello line.
const MAX_HELLO: u64 = 64 << 10;

pub(super) enum Mail {
    Hello(Vec<u8>),
    Frame {
        channel: u32,
        kind: Kind,
        payload: Vec<u8>,
    },
    Unreadable(Vec<u8>),
}

/// A terminal a viewer attached to. It stays after its end, so input that
/// comes too late is still named.
struct Channel {
    terminal: String,
    decoder: Decoder,
    open: bool,
    observe: bool,
    credit: usize,
    /// Output the viewer has no credit for yet.
    queued: VecDeque<u8>,
}

struct Seat {
    link: Link,
    channels: BTreeMap<u32, Channel>,
    subscriptions: BTreeSet<u32>,
    next: u32,
    broken: bool,
    /// The host hung up. The seat stays until its reader ends, so input that
    /// was on its way is still recorded under its terminal's name.
    dropped: bool,
}

struct Command {
    link: LinkId,
    request: Value,
}

struct Terminal {
    address: String,
    pane: Pane,
    labels: Value,
    pid: u32,
    /// Why it ended.
    ended: Option<&'static str>,
}

/// The terminals a host starts with.
const FIRST: [&str; 2] = ["p1", "p2"];

/// A refusal's kind.
type Refusal = &'static str;

pub(super) struct Herdr2 {
    orders: Orders<Command>,
    seats: Vec<Seat>,
    terminals: Vec<Terminal>,
    docs: Docs,
    /// The terminal the app last focused or typed into.
    front: String,
    events: u64,
}

impl Seat {
    fn write(&mut self, channel: u32, kind: Kind, payload: &[u8]) {
        if self.broken {
            return;
        }
        let written = encode(channel, kind, payload)
            .map_err(|error| io::Error::other(error.to_string()))
            .and_then(|bytes| self.link.write(&bytes));
        if written.is_err() {
            self.broken = true;
            // The reader ends with the socket, and `gone` takes the seat.
            self.link.close();
        }
    }

    fn hang_up(&mut self) {
        (self.broken, self.dropped) = (true, true);
        for channel in self.channels.values_mut() {
            channel.open = false;
            channel.queued.clear();
        }
        self.link.close();
    }

    /// Sends what the viewer has credit for.
    fn pump(&mut self) {
        let mut pieces = Vec::new();
        for (number, channel) in &mut self.channels {
            while channel.open && channel.credit > 0 && !channel.queued.is_empty() {
                let count = channel.queued.len().min(channel.credit).min(PIECE);
                channel.credit -= count;
                pieces.push((*number, channel.queued.drain(..count).collect::<Vec<u8>>()));
            }
        }
        for (number, piece) in pieces {
            self.write(number, Kind::Data, &piece);
        }
    }
}

impl Herdr2 {
    pub(super) fn new(host: &'static str) -> Self {
        let mut core = Self {
            orders: Orders::new(host),
            seats: Vec::new(),
            terminals: Vec::new(),
            docs: Docs::new(&FIRST),
            front: FIRST[0].to_owned(),
            events: 0,
        };
        core.open_terminal(&json!({}));
        core.open_terminal(&json!({}));
        core
    }

    fn open_terminal(&mut self, labels: &Value) -> String {
        let number = self.terminals.len() + 1;
        let address = format!("p{number}");
        let name = format!("{}/{address}", self.orders.host);
        self.terminals.push(Terminal {
            address: address.clone(),
            pane: Pane::new(&name, 80, 24),
            labels: if labels.is_object() {
                labels.clone()
            } else {
                json!({})
            },
            pid: 100 + 10 * number as u32,
            ended: None,
        });
        address
    }

    fn live(&mut self, address: &str) -> Result<&mut Terminal, Refusal> {
        let found = self.terminals.iter_mut().find(|t| t.address == address);
        match found {
            None => Err("not_found"),
            Some(terminal) if terminal.ended.is_some() => Err("finished"),
            Some(terminal) => Ok(terminal),
        }
    }

    /// Output of `address` goes to every viewer attached to it.
    fn output(&mut self, address: &str, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        for seat in &mut self.seats {
            for channel in seat.channels.values_mut() {
                if channel.open && channel.terminal == address {
                    channel.queued.extend(bytes);
                }
            }
            seat.pump();
        }
    }

    /// Ends a terminal: its viewers get the rest of its output and the reason.
    fn end(&mut self, address: &str, reason: &'static str) {
        let Ok(terminal) = self.live(address) else {
            return;
        };
        terminal.ended = Some(reason);
        let close = json!({"reason": reason, "exit_code": 0}).to_string();
        for seat in &mut self.seats {
            let mut last = Vec::new();
            for (number, channel) in &mut seat.channels {
                if channel.open && channel.terminal == address {
                    channel.open = false;
                    last.push((*number, std::mem::take(&mut channel.queued)));
                }
            }
            for (number, rest) in last {
                seat.write(number, Kind::Data, &Vec::from(rest));
                seat.write(number, Kind::Close, close.as_bytes());
            }
        }
        self.tell(
            "finished",
            Some(address),
            &json!({"exit_code": 0, "reason": reason}),
        );
    }

    /// Tells every subscriber what changed.
    fn tell(&mut self, kind: &str, terminal: Option<&str>, data: &Value) {
        self.events += 1;
        let mut params = json!({"seq": self.events, "type": kind, "data": data});
        if let Some(terminal) = terminal {
            params["terminal"] = json!(terminal);
        }
        let line = json!({"jsonrpc": "2.0", "method": "event", "params": params});
        let line = format!("{line}\n");
        for seat in &mut self.seats {
            for channel in seat.subscriptions.clone() {
                seat.write(channel, Kind::Data, line.as_bytes());
            }
        }
    }

    fn call(&mut self, link: LinkId, method: &str, params: &Value) -> Result<Value, Refusal> {
        let address = params["terminal"].as_str().unwrap_or_default();
        let name = params["name"].as_str().unwrap_or_default();
        match method {
            "terminal.list" => {
                let all = params["all"] == true;
                let shown = self.terminals.iter().filter(|t| all || t.ended.is_none());
                Ok(json!({"terminals": shown.map(record).collect::<Vec<_>>()}))
            }
            "terminal.get" => {
                let found = self.terminals.iter().find(|t| t.address == address);
                found.map(record).ok_or("not_found")
            }
            "doc.get" => Ok(self.docs.get(name)),
            "doc.set" => {
                let version = params["version"].as_u64().unwrap_or(0);
                let version = self.docs.set(name, &params["value"], version)?;
                self.tell("doc", None, &json!({"name": name, "version": version}));
                Ok(json!({"version": version}))
            }
            "events.subscribe" => {
                let seq = self.events;
                let live = self.terminals.iter().filter(|t| t.ended.is_none());
                let live: Vec<Value> = live.map(record).collect();
                let seat = self.seat(link).ok_or("lost")?;
                let channel = seat.next;
                seat.next += 1;
                seat.subscriptions.insert(channel);
                Ok(json!({"channel": channel, "seq": seq, "terminals": live}))
            }
            "terminal.run" => {
                let address = self.open_terminal(&params["labels"]);
                let created = record(self.live(&address)?);
                self.tell("created", Some(&address), &created);
                Ok(created)
            }
            "terminal.kill" => {
                self.live(address)?;
                self.end(address, "killed");
                let found = self.terminals.iter().find(|t| t.address == address);
                found.map(record).ok_or("not_found")
            }
            "terminal.put" => {
                self.live(address)?;
                let data = params["data"].as_str().unwrap_or_default();
                let bytes = STANDARD.decode(data).map_err(|_| "invalid_params")?;
                Ok(json!({"path": IMAGE_PATH, "bytes": bytes.len()}))
            }
            "terminal.attach" => {
                let side = |key: &str| {
                    let value = params[key].as_u64().filter(|value| *value > 0);
                    value.and_then(|value| u16::try_from(value).ok())
                };
                let (cols, rows) = side("cols").zip(side("rows")).ok_or("invalid_params")?;
                let observe = params["observe"] == true;
                let history = params["history"].as_u64().unwrap_or(0);
                let terminal = self.live(address)?;
                let drawn = if observe {
                    Vec::new()
                } else {
                    terminal.pane.resize(cols, rows)
                };
                let screen = &terminal.pane.screen;
                let paint = screen.paint(usize::try_from(history).unwrap_or(usize::MAX));
                let shown = record(terminal);
                self.output(address, &drawn);
                let seat = self.seat(link).ok_or("lost")?;
                let number = seat.next;
                seat.next += 1;
                seat.channels.insert(
                    number,
                    Channel {
                        terminal: address.to_owned(),
                        decoder: Decoder::default(),
                        open: true,
                        observe,
                        credit: CREDIT,
                        // `answer` sends it behind the reply.
                        queued: paint.into(),
                    },
                );
                Ok(json!({"channel": number, "terminal": shown}))
            }
            _ => Err("method_not_found"),
        }
    }

    fn seat(&mut self, link: LinkId) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|seat| seat.link.id == link)
    }

    fn answer(&mut self, link: LinkId, request: &Value, command: bool) {
        let method = request["method"].as_str().unwrap_or_default();
        // A refused attach would end the whole session, which is no answer
        // to a command.
        let refusable = command && method != "terminal.attach";
        let result = if refusable && self.orders.refuses() {
            self.orders.did(&format!("refused {method}"));
            Err("refused")
        } else {
            self.call(link, method, &request["params"])
        };
        let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
        match result {
            Ok(result) => reply["result"] = result,
            Err(kind) => {
                let message = if kind == "refused" {
                    "the practice host refused this command"
                } else {
                    kind
                };
                reply["error"] =
                    json!({"code": -32000, "message": message, "data": {"kind": kind}});
            }
        }
        if let Some(seat) = self.seat(link) {
            seat.write(0, Kind::Data, reply.to_string().as_bytes());
            seat.pump();
        }
    }

    /// Whether the connection still stands. What arrives after its end was
    /// sent before: it is recorded, and nothing comes of it.
    fn connected(&self, link: LinkId) -> bool {
        let mut seats = self.seats.iter();
        seats.any(|seat| seat.link.id == link && !seat.dropped)
    }

    fn request(&mut self, link: LinkId, payload: &[u8]) {
        let Ok(request) = serde_json::from_slice::<Value>(payload) else {
            return self.unreadable(link, payload);
        };
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        let terminal = params["terminal"].as_str().map(str::to_owned);
        // The app reads these on its own, every second or so; they are no
        // command of the user and would bury the commands in the record.
        const READS: [Method; 4] = [
            Method::DocGet,
            Method::EventsSubscribe,
            Method::TerminalGet,
            Method::TerminalList,
        ];
        if READS.iter().any(|read| read.as_str() == method) {
            return self.answer(link, &request, false);
        }
        if method == Method::TerminalPut.as_str() {
            // An image is input. Its path follows as a paste.
            let data = params["data"].as_str().unwrap_or_default();
            let bytes = STANDARD.decode(data).unwrap_or_default();
            let pane = terminal.unwrap_or_default();
            self.orders.received(&pane, image(&bytes));
        } else {
            let target = terminal.or_else(|| params["name"].as_str().map(str::to_owned));
            self.orders.requested(method, target);
        }
        if self.connected(link) {
            self.orders.queue(Command { link, request });
        }
    }

    /// herdr-core hangs up on what it cannot read.
    fn unreadable(&mut self, link: LinkId, bytes: &[u8]) {
        self.orders.received("wire", chord::raw(bytes));
        if let Some(seat) = self.seat(link) {
            seat.hang_up();
        }
        self.orders.forget(|command| command.link != link);
    }

    fn typed(&mut self, link: LinkId, number: u32, bytes: &[u8]) {
        let Self {
            seats, terminals, ..
        } = self;
        let seat = seats.iter_mut().find(|seat| seat.link.id == link);
        let Some(channel) = seat.and_then(|seat| seat.channels.get_mut(&number)) else {
            // No such terminal: recorded under the channel's number.
            let mut decoder = Decoder::default();
            let found = decoder.feed(bytes, false);
            for what in found.into_iter().chain(decoder.finish()) {
                self.orders.received(&format!("channel-{number}"), what);
            }
            return;
        };
        let address = channel.terminal.clone();
        let runs = channel.open && !channel.observe;
        let terminal = terminals.iter().find(|t| t.address == address);
        let now = Instant::now();
        let reports = terminal.is_some_and(|t| t.pane.screen.reads_reports(now));
        for what in channel.decoder.feed(bytes, reports) {
            self.orders.received(&address, what.clone());
            if runs && let Ok(terminal) = self.live(&address) {
                let printed = terminal.pane.input(&what);
                self.output(&address, &printed);
            }
        }
        if runs {
            self.front = address;
        }
    }

    /// A paste that lost its end is recorded when its terminal goes.
    fn finish_input(&self, channel: &mut Channel) {
        if let Some(rest) = channel.decoder.finish() {
            self.orders.received(&channel.terminal, rest);
        }
    }

    fn hello(&mut self, link: LinkId, line: &[u8]) {
        self.orders.requested("attach", None);
        let incompatible = self.orders.incompatible;
        let methods: Vec<&str> = Method::ALL.iter().map(|method| method.as_str()).collect();
        let id = serde_json::from_slice::<Value>(line).map(|hello| hello["id"].clone());
        let Ok(id) = id else {
            return self.unreadable(link, line);
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": {
            "generation": GENERATION + u32::from(incompatible),
            "version": MIN_VERSION,
            "framed": true,
            "features": [],
            "core": {"id": format!("practice-{}", self.orders.host), "name": self.orders.host},
            "methods": methods,
        }});
        if let Some(seat) = self.seat(link)
            && seat.link.write(format!("{reply}\n").as_bytes()).is_err()
        {
            seat.broken = true;
            seat.link.close();
        }
    }

    /// Where the host's own typing goes: the terminal the app last used while
    /// it still shows it, else the first one it shows.
    fn shown(&self) -> String {
        let mut open = (self.seats.iter())
            .flat_map(|seat| seat.channels.values())
            .filter(|channel| channel.open)
            .map(|channel| &channel.terminal);
        if open.clone().any(|terminal| *terminal == self.front) {
            return self.front.clone();
        }
        open.next().unwrap_or(&self.front).clone()
    }

    /// Does `act` to the terminal in front, or records that it has ended.
    fn on_front(&mut self, did: &str, act: impl FnOnce(&mut Pane) -> Vec<u8>) {
        let front = self.shown();
        if self.live(&front).is_err() {
            return self.orders.did(&format!("failed {did}"));
        }
        self.orders.did(did);
        if let Ok(terminal) = self.live(&front) {
            let printed = act(&mut terminal.pane);
            self.output(&front, &printed);
        }
    }

    /// The gesture's start: nothing is left of the one before. The connection
    /// stays, unless the app changed which terminals there are: then the core
    /// starts again, and the app finds the first ones.
    fn anew(&mut self) {
        self.orders.did("open");
        (self.orders.up, self.orders.incompatible) = (true, false);
        self.orders.set_delay(0);
        self.orders.refuses();
        let alive = self.terminals.iter().filter(|one| one.ended.is_none());
        if alive.count() != FIRST.len() || self.terminals.len() != FIRST.len() {
            return self.restart();
        }
        let host = self.orders.host;
        for address in FIRST {
            if let Ok(terminal) = self.live(address) {
                let printed = terminal.pane.anew(&format!("{host}/{address}"));
                self.output(address, &printed);
            }
        }
    }

    fn restart(&mut self) {
        self.hang_up();
        let (up, incompatible) = (self.orders.up, self.orders.incompatible);
        let seats = std::mem::take(&mut self.seats);
        *self = Self::new(self.orders.host);
        (self.orders.up, self.orders.incompatible) = (up, incompatible);
        self.seats = seats;
    }

    /// Breaks every connection, with the commands that wait on them.
    fn hang_up(&mut self) {
        self.seats.iter_mut().for_each(Seat::hang_up);
        self.orders.forget(|_| false);
    }

    /// Whether a viewer of `address` is too far behind for more output.
    fn behind(&self, address: &str) -> bool {
        let channels = self.seats.iter().flat_map(|seat| seat.channels.values());
        channels
            .filter(|channel| channel.open && channel.terminal == address)
            .any(|channel| channel.queued.len() > BEHIND)
    }
}

/// A terminal as herdr-core lists it.
fn record(terminal: &Terminal) -> Value {
    let program = terminal.pane.program();
    let screen = &terminal.pane.screen;
    let mut record = json!({
        "address": terminal.address, "labels": terminal.labels, "argv": ["zsh"],
        "cwd": "/practice", "keep": true, "created_ms": 1,
        "cols": screen.cols(), "rows": screen.rows(),
    });
    match terminal.ended {
        Some(reason) => {
            record["state"] = json!("finished");
            record["reason"] = json!(reason);
            record["exit_code"] = json!(0);
        }
        None => {
            record["state"] = json!("live");
            record["pid"] = json!(terminal.pid);
            let pid = terminal.pid + u32::from(program != "zsh");
            record["foreground"] =
                json!({"argv": [program], "cwd": "/practice", "name": program, "pid": pid});
        }
    }
    record
}

impl Daemon for Herdr2 {
    type Message = Mail;

    fn read(first: bool, stream: &mut BufReader<UnixStream>) -> io::Result<Mail> {
        if first {
            let mut line = Vec::new();
            stream.take(MAX_HELLO).read_until(b'\n', &mut line)?;
            if line.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            return Ok(Mail::Hello(line));
        }
        let mut header = [0; HEADER];
        stream.read_exact(&mut header)?;
        let [a, b, c, d, kind, e, f, g, h] = header;
        let length = u32::from_le_bytes([e, f, g, h]) as usize;
        let (Ok(kind), true) = (Kind::try_from(kind), length <= MAX_PAYLOAD) else {
            return Ok(Mail::Unreadable(header.to_vec()));
        };
        let mut payload = vec![0; length];
        stream.read_exact(&mut payload)?;
        Ok(Mail::Frame {
            channel: u32::from_le_bytes([a, b, c, d]),
            kind,
            payload,
        })
    }

    fn dialed(&mut self, link: Link) -> bool {
        if self.orders.up {
            self.seats.push(Seat {
                link,
                channels: BTreeMap::new(),
                subscriptions: BTreeSet::new(),
                next: 1,
                broken: false,
                dropped: false,
            });
        }
        self.orders.up
    }

    fn message(&mut self, link: LinkId, message: Mail) {
        let (number, kind, payload) = match message {
            Mail::Hello(line) => return self.hello(link, &line),
            Mail::Unreadable(bytes) => return self.unreadable(link, &bytes),
            Mail::Frame {
                channel,
                kind,
                payload,
            } => (channel, kind, payload),
        };
        match (number, kind) {
            (0, Kind::Data) => return self.request(link, &payload),
            (_, Kind::Data) => return self.typed(link, number, &payload),
            _ => {}
        }
        let Some(seat) = self.seat(link) else {
            return;
        };
        if kind == Kind::Close {
            seat.subscriptions.remove(&number);
        }
        let Some(channel) = seat.channels.get_mut(&number) else {
            // An event stream has credit and an end, and no size or focus.
            if !matches!(kind, Kind::Credit | Kind::Close) || number == 0 {
                self.unreadable(link, &payload);
            }
            return;
        };
        let address = channel.terminal.clone();
        let (open, observe) = (channel.open, channel.observe);
        match (kind, payload.as_slice()) {
            (Kind::Credit, [a, b, c, d]) => {
                channel.credit += u32::from_le_bytes([*a, *b, *c, *d]) as usize;
                seat.pump();
            }
            // The app's answer to an end that the host sent.
            (Kind::Close, _) if !open => {}
            (Kind::Close, _) => {
                channel.open = false;
                let rest = channel.decoder.finish();
                seat.write(number, Kind::Close, &[]);
                if let Some(rest) = rest {
                    self.orders.received(&address, rest);
                }
                self.orders.requested("terminal.detach", Some(address));
            }
            (Kind::Resize, [a, b, c, d]) => {
                let (cols, rows) = (u16::from_le_bytes([*a, *b]), u16::from_le_bytes([*c, *d]));
                let target = format!("{address} {cols}x{rows}");
                self.orders.requested("terminal.resize", Some(target));
                if open
                    && !observe
                    && let Ok(terminal) = self.live(&address)
                {
                    let printed = terminal.pane.resize(cols, rows);
                    self.output(&address, &printed);
                }
            }
            (Kind::Focus, [focused]) => {
                if *focused == 0 {
                    self.orders.requested("terminal.blur", Some(address));
                } else {
                    self.orders
                        .requested("terminal.focus", Some(address.clone()));
                    if open {
                        self.front = address;
                    }
                }
            }
            (Kind::Facts, _) => self.orders.requested("terminal.facts", Some(address)),
            _ => self.unreadable(link, &payload),
        }
    }

    fn gone(&mut self, link: LinkId) {
        let index = self.seats.iter().position(|seat| seat.link.id == link);
        if let Some(index) = index {
            let mut seat = self.seats.remove(index);
            for channel in seat.channels.values_mut() {
                self.finish_input(channel);
            }
            if !seat.dropped {
                self.orders.requested("detach", None);
            }
        }
        self.orders.forget(|command| command.link != link);
    }

    fn act(&mut self, act: &Act) {
        match act {
            Act::Shell { line, .. } => {
                self.on_front(&format!("shell {line}"), |pane| pane.run_from_host(line));
            }
            Act::Print { text, .. } => {
                self.on_front("print", |pane| pane.print(text));
            }
            Act::Indent { left, .. } => {
                self.on_front(&format!("indent {left}"), |pane| pane.indent(*left));
            }
            Act::Open { .. } => self.anew(),
            Act::ReportKeys { on, .. } => {
                self.on_front(&super::switched("report_keys", *on), |pane| {
                    pane.set_mode(if *on { REPORT_KEYS } else { REPORT_NO_KEYS })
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
                self.restart();
            }
            Act::Incompatible { on, .. } => {
                self.orders.did(&super::switched("incompatible", *on));
                self.orders.incompatible = *on;
                if *on {
                    // A core changes its version by starting again.
                    self.hang_up();
                }
            }
            // `practice::unable` refuses what a herdr-core cannot do.
            Act::FocusPane { .. }
            | Act::Popup { .. }
            | Act::Arrange { .. }
            | Act::Fault { .. }
            | Act::Agent { .. }
            | Act::Run { .. }
            | Act::Set { .. }
            | Act::CopyText { .. }
            | Act::CopyImage { .. }
            | Act::Auto { .. } => {}
        }
    }

    fn due(&self) -> Option<Instant> {
        let programs = (self.terminals.iter())
            .filter(|terminal| terminal.ended.is_none() && !self.behind(&terminal.address))
            .filter_map(|terminal| terminal.pane.due());
        programs.chain(self.orders.due()).min()
    }

    fn tick(&mut self, now: Instant) {
        while let Some(Command { link, request }) = self.orders.next(now) {
            self.answer(link, &request, true);
        }
        for index in 0..self.terminals.len() {
            let address = self.terminals[index].address.clone();
            if self.terminals[index].ended.is_some() || self.behind(&address) {
                continue;
            }
            let pane = &mut self.terminals[index].pane;
            let printed = pane.step(now);
            let exited = pane.exited();
            self.output(&address, &printed);
            if exited {
                self.end(&address, "exited");
            }
        }
    }
}

#[cfg(test)]
#[path = "herdr2_tests.rs"]
mod tests;
