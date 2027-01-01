//! A Herdr 1 peer that writes what the test says, in that order and in one
//! write. mock_peer.rs always sends the new frame before the answer, and it
//! answers a resize with a frame of its own, which would stand in for one the
//! test holds back.
use crate::{
    app::Smoke,
    mock_peer,
    observation::Observation,
    shell::{HerdrKind, style::tint},
    terminal::InputTarget,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{
    Context, Entity, EntityInputHandler, Hsla, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, PlatformInput, TestAppContext, VisualTestContext, Window, point, px, size,
};
use serde_json::{Value, json};
use sheprd_client::{
    Client, ConnectOptions, ConnectTarget, Stream,
    protocol::{endpoint::*, *},
};
use std::{
    io::Write,
    sync::mpsc::{Receiver, channel, sync_channel},
    time::{Duration, Instant},
};

pub(crate) const HOST: &str = "sandbox";
const BOOT: &str = "boot-v1";
const END: &str = "end-of-row";
pub(crate) const P1: &str = "w1:p1";
pub(crate) const P2: &str = "w2:p2";
pub(crate) const P3: &str = "w3:p3";

/// Every pane a row can name: its tab, its space and the first cell of its
/// surface. The first three are listed from the start.
const PANES: [(&str, &str, &str, &str); 5] = [
    (P1, "w1:t1", "w1", "1"),
    (P2, "w2:t2", "w2", "2"),
    (P3, "w3:t3", "w3", "3"),
    ("w1:p4", "w1:t4", "w1", "4"),
    ("w1:p5", "w1:t1", "w1", "5"),
];

/// One message of the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Say {
    /// The success answer to the last request.
    Answer,
    /// The API error answer to the last request.
    Error,
    /// The snapshot of this revision, this pane focused.
    Snapshot(&'static str, u64),
    /// The surface of this revision, showing this pane.
    Surface(&'static str, u64),
    /// The same with a popup of this terminal over it.
    Popup(&'static str, u64, &'static str),
    /// `ClientShellKeyboardReportAll`.
    ReportAll(bool),
}

/// The real window on a connection to the peer, and what the peer received.
pub(crate) struct Bench<'a> {
    pub view: Entity<Smoke>,
    pub cx: &'a mut VisualTestContext,
    /// Pane or popup input in the order of the wire.
    pub inputs: Vec<(String, ClientPaneInputEvent)>,
    /// Endpoint requests, as `method target`.
    pub requests: Vec<String>,
    out: Stream,
    wire: Receiver<ClientMessage>,
    records: Receiver<Value>,
    listed: Vec<&'static str>,
    /// The panes side by side in every surface, if the tab is split.
    split: Vec<&'static str>,
    size: Option<(u16, u16)>,
    serial: u64,
    fence: u64,
    request: String,
}

/// The connection to the peer, whichever host is shown.
fn connection(this: &Smoke) -> &crate::link::Link {
    let terminal = this.terminal_for(HOST, HerdrKind::Herdr1);
    &terminal
        .unwrap_or_else(|| panic!("no view of the peer"))
        .link
}

fn endpoint(kind: &str, data: String) -> ServerMessage {
    ServerMessage::EndpointControl {
        kind: kind.into(),
        data,
    }
}

fn snapshot(listed: &[&str], focused: &str, revision: u64) -> String {
    let mut all: Value =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let one = all.clone();
    let at = PANES
        .iter()
        .find(|(pane, ..)| *pane == focused)
        .unwrap_or_else(|| panic!("unknown pane {focused}"));
    for key in ["workspaces", "tabs", "panes", "agents"] {
        all[key] = json!([]);
    }
    let mut push = |key: &str, id: &str, value: &str, focus: bool, set: &[(&str, Value)]| {
        let rows = all[key].as_array_mut().unwrap_or_else(|| panic!("{key}"));
        if rows.iter().any(|row| row[id] == value) {
            return;
        }
        let mut row = one[key][0].clone();
        row[id] = value.into();
        row["focused"] = focus.into();
        for (name, value) in set {
            row[*name] = value.clone();
        }
        rows.push(row);
    };
    for (pane, tab, space, marker) in PANES.iter().filter(|(pane, ..)| listed.contains(pane)) {
        let number = json!(marker.parse::<u64>().unwrap_or_default());
        let home = [("workspace_id", json!(space)), ("tab_id", json!(tab))];
        push(
            "workspaces",
            "workspace_id",
            space,
            *space == at.2,
            &[
                ("number", number.clone()),
                ("active_tab_id", json!(tab)),
                ("label", json!(space)),
            ],
        );
        push(
            "tabs",
            "tab_id",
            tab,
            *tab == at.1,
            &[home[0].clone(), ("number", number)],
        );
        push("panes", "pane_id", pane, *pane == focused, &home);
        push("agents", "pane_id", pane, *pane == focused, &home);
    }
    all["revision"] = revision.into();
    all["focused_workspace_id"] = at.2.into();
    all["focused_tab_id"] = at.1.into();
    all["focused_pane_id"] = focused.into();
    all.to_string()
}

fn connect(listed: &[&'static str]) -> crate::Result<(Client, Stream, Receiver<ClientMessage>)> {
    let (send, wire) = channel();
    let (local, mut server) = Stream::pair()?;
    let out = server.try_clone()?;
    let guard = mock_peer::test_end::close_at_test_end(&server);
    let first = snapshot(listed, P1, 7);
    std::thread::spawn(move || {
        let _guard = guard;
        let serve = || -> Result<(), Box<dyn std::error::Error>> {
            let _: ClientMessage = read_message(&mut server, MAX_FRAME_SIZE)?;
            let mut welcome: Value =
                serde_json::from_str(include_str!("../../fixtures/endpoint-welcome-v1.json"))?;
            welcome["server_version"] = sheprd_client::MIN_HERDR_VERSION.into();
            welcome["methods"] = json!([
                "pane.focus",
                "pane.focus_direction",
                "pane.split",
                "pane.zoom",
                "tab.create",
                "tab.focus",
                "workspace.focus"
            ]);
            for message in [
                endpoint(ENDPOINT_WELCOME_KIND, welcome.to_string()),
                endpoint(ENDPOINT_SNAPSHOT_KIND, first),
                ServerMessage::PaneSurface(mock_peer::surface(7)),
            ] {
                write_message(&mut server, &message, MAX_FRAME_SIZE)?;
            }
            loop {
                send.send(read_message(&mut server, MAX_CLIPBOARD_IMAGE_FRAME_SIZE)?)?;
            }
        };
        let _ = serve();
    });
    sheprd_client::connect_with_connector(
        ConnectTarget::Local,
        ConnectOptions::default(),
        true,
        move |_, _| Ok(local),
    )
    .map(|client| (client, out, wire))
    .map_err(|e| crate::Error::Ssh(e.to_string()))
}

/// A drawn, active window whose shown host is the peer, at `p1`/revision 7
/// with a surface of the size the window asked for.
pub(crate) fn bench<'a>(cx: &'a mut TestAppContext, more: &[&'static str]) -> Bench<'a> {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.update(|window, _| window.activate_window());
    let listed = [&[P1, P2, P3], more].concat();
    let (client, out, wire) = connect(&listed).unwrap_or_else(|e| panic!("peer: {e}"));
    let (send, records) = sync_channel(4096);
    view.update(cx, |this, _| {
        this.observation = Observation::injected(send);
        this.select_host(HOST);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let mut bench = Bench {
        view,
        cx,
        inputs: Vec::new(),
        requests: Vec::new(),
        out,
        wire,
        records,
        listed,
        split: Vec::new(),
        size: None,
        serial: 1,
        fence: 0,
        request: String::new(),
    };
    bench.wait("the first frame", |bench| {
        bench.poll();
        bench.size.is_some()
    });
    bench.say(&[Say::Surface(P1, 7)]);
    bench.poll();
    assert_eq!(bench.typing_goes_to().as_deref(), Some(P1), "fixture");
    bench
}

impl Bench<'_> {
    /// The peer closes its end, as a lost connection does.
    pub fn hang_up(&mut self) {
        self.out
            .shutdown(std::net::Shutdown::Both)
            .unwrap_or_else(|e| panic!("hang up: {e}"));
        self.wait("the app saw the connection end", |bench| {
            bench.poll();
            bench.with(|this, _, _| !this.terminal.live.connected)
        });
    }

    pub fn wait(&mut self, what: &str, mut ready: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready(self) {
            assert!(Instant::now() < deadline, "timeout: {what}");
            std::thread::sleep(Duration::from_millis(2));
            self.drain();
        }
    }

    /// The shown tab is split into these two panes, side by side.
    pub fn split(&mut self, panes: [&'static str; 2]) {
        self.split = panes.to_vec();
        self.say(&[Say::Surface(P1, 7)]);
        self.poll();
        // The panes' borders change the size the app asks for.
        self.received();
        self.say(&[Say::Surface(P1, 7)]);
        self.poll();
        assert_eq!(self.typing_goes_to().as_deref(), Some(P1), "fixture");
    }

    /// The columns and rows the app asked for last.
    pub fn size(&self) -> Option<(u16, u16)> {
        self.size
    }

    /// The host has this pane too from now on.
    pub fn list(&mut self, pane: &'static str) {
        self.listed.push(pane);
    }

    /// One poll of the app, then what it draws because of it.
    pub fn poll(&mut self) {
        self.view.update(self.cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    /// Writes `messages` at once and waits until the app's reader has applied
    /// them all. The app does not poll meanwhile: a clipboard text at the end
    /// of the same write is the mark.
    pub fn say(&mut self, messages: &[Say]) {
        self.drain();
        self.fence += 1;
        let mark = format!("mark-{}", self.fence);
        let mut bytes = Vec::new();
        for message in messages {
            let message = self.message(*message);
            write_message(&mut bytes, &message, MAX_FRAME_SIZE)
                .unwrap_or_else(|e| panic!("encode: {e}"));
        }
        let end = ServerMessage::Clipboard {
            data: STANDARD.encode(&mark),
        };
        write_message(&mut bytes, &end, MAX_FRAME_SIZE).unwrap_or_else(|e| panic!("encode: {e}"));
        self.out
            .write_all(&bytes)
            .unwrap_or_else(|e| panic!("write: {e}"));
        self.wait("the reader applied the write", |bench| {
            bench.view.read_with(bench.cx, |this, _| {
                let live = connection(this).inbox.lock();
                live.unwrap_or_else(|e| e.into_inner()).clipboard.back() == Some(&mark)
            })
        });
    }

    fn message(&mut self, say: Say) -> ServerMessage {
        let answer = |body: &str, value: Value| ServerMessage::ClientShellEndpointResponseChunk {
            boot_id: BOOT.into(),
            request_id: self.request.clone(),
            final_chunk: true,
            data: json!({"id": self.request, body: value})
                .to_string()
                .into_bytes(),
        };
        match say {
            Say::Answer => answer("result", json!({})),
            Say::Error => answer("error", json!("pane not found")),
            Say::Snapshot(pane, revision) => {
                if !self.listed.contains(&pane) {
                    self.listed.push(pane);
                }
                endpoint(
                    ENDPOINT_SNAPSHOT_KIND,
                    snapshot(&self.listed, pane, revision),
                )
            }
            Say::Surface(pane, revision) => {
                ServerMessage::PaneSurface(self.surface(pane, revision))
            }
            Say::Popup(pane, revision, terminal) => {
                let mut surface = self.surface(pane, revision);
                surface.popup = Some(Box::new(ClientShellPopupSurface {
                    terminal_id: terminal.into(),
                    title: "popup".into(),
                    width: None,
                    height: None,
                    frame: mock_peer::surface(revision).frame,
                    mouse_reporting: false,
                    sgr_pixel_mouse: false,
                    pixel_width: 0,
                    pixel_height: 0,
                }));
                ServerMessage::PaneSurface(surface)
            }
            Say::ReportAll(enabled) => ServerMessage::ClientShellKeyboardReportAll { enabled },
        }
    }

    /// Blank cells of the size the client last asked for, with the marker of
    /// `pane` in the first one.
    fn surface(&mut self, pane: &str, revision: u64) -> PaneSurfaceFrame {
        self.serial += 1;
        let mut surface = mock_peer::surface(revision);
        surface.surface_revision = self.serial;
        let (cols, rows) = self.size.unwrap_or((80, 24));
        let mut blank = surface.frame.cells[0].clone();
        blank.symbol = " ".into();
        surface.frame.width = cols;
        surface.frame.height = rows;
        surface.frame.cells = vec![blank; usize::from(cols) * usize::from(rows)];
        surface.frame.cells[0].symbol = marker(pane).into();
        if !self.split.is_empty() {
            surface.panes = mock_peer::split::panes(cols, rows, [false; 2], false);
            for (part, id) in surface.panes.iter_mut().zip(&self.split) {
                part.pane_id = (*id).into();
                part.focused = *id == pane;
            }
        }
        surface
    }

    fn drain(&mut self) {
        while let Ok(message) = self.wire.try_recv() {
            self.take(message);
        }
    }

    fn take(&mut self, message: ClientMessage) {
        match message {
            ClientMessage::ClientShellResize { surface_size, .. } => {
                self.size = Some((surface_size.cols, surface_size.rows));
            }
            ClientMessage::ClientShellPaneInput { pane_id, events } => {
                self.inputs
                    .extend(events.into_iter().map(|event| (pane_id.clone(), event)));
            }
            ClientMessage::ClientShellPopupInput {
                terminal_id,
                events,
            } => self
                .inputs
                .extend(events.into_iter().map(|event| (terminal_id.clone(), event))),
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                self.request = request["id"].as_str().unwrap_or_default().into();
                let target = ["pane_id", "tab_id", "workspace_id", "target_pane_id"]
                    .iter()
                    .find_map(|key| request["params"][key].as_str())
                    .unwrap_or_default();
                self.requests.push(format!(
                    "{} {target}",
                    request["method"].as_str().unwrap_or_default()
                ));
            }
            _ => {}
        }
    }

    /// Clicks the painted element `selector`, as a tap does.
    pub fn click(&mut self, selector: &'static str) {
        click(self.cx, selector);
    }

    /// The next request of the app, which the next answer belongs to.
    pub fn requested(&mut self, count: usize) {
        self.wait("the app sent its request", |bench| {
            bench.requests.len() >= count
        });
    }

    /// Types one letter as a key press of the window: the key callback first,
    /// then, as UIKit does for a key GPUI declines, the text callback.
    pub fn type_key(&mut self, key: &str) {
        self.cx.simulate_keystrokes(key);
        self.cx.run_until_parked();
    }

    /// One KeyDown. Returns whether the app took it; UIKit types a printable
    /// key only when it did not.
    pub fn key_down(&mut self, key: &'static str, is_held: bool) -> bool {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        let event = PlatformInput::KeyDown(KeyDownEvent {
            // With the character it types, as UIKit reports it.
            keystroke: keystroke.with_simulated_ime(),
            is_held,
            prefer_character_input: false,
        });
        let result = self
            .cx
            .update(|window, cx| window.dispatch_event(event, cx));
        self.cx.run_until_parked();
        !result.propagate
    }

    pub fn key_up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    pub fn with<R>(
        &mut self,
        change: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> R,
    ) -> R {
        let result = self.view.update_in(self.cx, change);
        self.cx.run_until_parked();
        result
    }

    /// UIKit's text callbacks: marked text, and a commit without a KeyDown.
    pub fn mark(&mut self, text: &str) {
        self.with(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    pub fn commit(&mut self, text: &str) {
        self.with(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
    }

    /// How many painted fills have the colour of selected terminal text, after
    /// one more poll.
    pub fn highlights(&mut self) -> usize {
        self.poll();
        self.highlights_on_screen()
    }

    /// The same in the picture as it is, without asking for a new one.
    pub fn highlights_on_screen(&mut self) -> usize {
        self.with(|this, window, _| {
            let color = crate::shell::style::Tint {
                rgb: crate::theme::Theme::from_palette(this.local_theme).primary(),
                ..tint::SELECTION
            };
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.background == Hsla::from(color).into())
                .count()
        })
    }

    /// The pane or popup that typed text reaches now, if any does.
    pub fn typing_goes_to(&mut self) -> Option<String> {
        self.view.update(self.cx, |this, _| {
            this.refresh_terminal_input();
            let input = &this.terminal.input;
            let destination = input.destination.as_ref().filter(|_| input.ready)?;
            Some(match &destination.target {
                InputTarget::Pane(id) | InputTarget::Popup(id) => id.clone(),
            })
        })
    }

    /// The marker cell, the input pane and the revisions of the snapshot and
    /// the surface of the last painted terminal.
    pub fn painted(&mut self) -> (String, String, u64) {
        let last = self
            .records
            .try_iter()
            .filter(|record| record["kind"] == "terminal")
            .last()
            .unwrap_or_else(|| panic!("no terminal was painted"));
        let text = |key: &str| last[key].as_str().unwrap_or_default().to_owned();
        let projection = last["projection"].as_u64().unwrap_or_default();
        (text("surface_marker"), text("input_pane"), projection)
    }

    /// The pane and the revision of the app's newest snapshot, and whether a
    /// move or a command still waits.
    pub fn board(&mut self) -> (String, u64, bool) {
        self.with(|this, _, _| {
            let snapshot = crate::board::snapshot(&this.terminal.live);
            let snapshot = snapshot.unwrap_or_else(|| panic!("no snapshot"));
            let pane = snapshot.focused_pane_id.clone().unwrap_or_default();
            (pane, snapshot.revision, this.terminal.navigating.is_some())
        })
    }

    /// The spaces whose painted sidebar row has the current row's fill.
    pub fn current_spaces(&mut self) -> Vec<&'static str> {
        let rows = [
            ("w1", "sidebar-space-sandbox-w1"),
            ("w2", "sidebar-space-sandbox-w2"),
            ("w3", "sidebar-space-sandbox-w3"),
        ]
        .map(|(space, id)| {
            let row = self.cx.debug_bounds(id);
            (space, row.unwrap_or_else(|| panic!("{id} is not painted")))
        });
        self.cx.update(|window, _| {
            let quads = window.painted_quads();
            let scale = window.scale_factor();
            rows.into_iter()
                .filter(|(_, row)| {
                    let at = row.origin.map(|v| window.pixel_snap(v).scale(scale));
                    quads.iter().any(|quad| {
                        quad.bounds.origin == at
                            && quad.background == Hsla::from(tint::CURRENT_ROW).into()
                    })
                })
                .map(|(space, _)| space)
                .collect()
        })
    }

    /// Every input the host received so far, as `pane text`. The mark goes
    /// through the same ordered writer, so nothing is still on its way.
    pub fn received(&mut self) -> Vec<String> {
        self.view.read_with(self.cx, |this, _| {
            let handle = connection(this).handle.as_ref();
            handle
                .unwrap_or_else(|| panic!("no connection"))
                .send_input(BOOT, P1, [ClientPaneInputEvent::Paste(END.into())])
                .unwrap_or_else(|e| panic!("end mark: {e}"));
        });
        let end = |(_, event): &(String, ClientPaneInputEvent)| {
            *event == ClientPaneInputEvent::Paste(END.into())
        };
        self.wait("the end mark", |bench| bench.inputs.iter().any(end));
        self.inputs.retain(|input| !end(input));
        self.inputs
            .iter()
            .map(|(pane, event)| match event {
                ClientPaneInputEvent::TextCommit(text) => format!("{pane} {text}"),
                ClientPaneInputEvent::Key {
                    code,
                    modifiers,
                    kind,
                    ..
                } => format!("{pane} {kind:?} {code:?}/{modifiers}"),
                other => format!("{pane} {other:?}"),
            })
            .collect()
    }
}

pub(crate) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector);
    let at = at.unwrap_or_else(|| panic!("{selector} is not painted"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Presses in the middle of the terminal, moves some cells and releases.
pub(crate) fn drag(cx: &mut VisualTestContext) {
    let area = cx.debug_bounds("terminal-input");
    let from = area.unwrap_or_else(|| panic!("no terminal")).center();
    let to = from + point(px(60.), px(0.));
    let none = Modifiers::none();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    cx.run_until_parked();
}

pub(crate) fn marker(pane: &str) -> &'static str {
    PANES
        .iter()
        .find(|(id, ..)| *id == pane)
        .map_or("?", |row| row.3)
}

pub(crate) fn space(pane: &str) -> &'static str {
    PANES
        .iter()
        .find(|(id, ..)| *id == pane)
        .map_or("?", |row| row.2)
}
