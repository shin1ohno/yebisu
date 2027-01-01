//! A Herdr 1 peer over the real client wire that the link card's tests drive:
//! they print, open and close a popup, hold back an answer or end the link
//! when they want, and every frame shows the same links in the same cells.
//! `mock_peer` publishes only what a request asks for.
use super::{blank, pane, surface, write_as};
use crate::{mock_commands, mock_peer, terminal_links::qa};
use sheprd_client::{
    Client, ConnectOptions, ConnectTarget, Stream,
    protocol::{endpoint::*, *},
};
use std::{
    net::Shutdown,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};

type Failed = Box<dyn std::error::Error>;

/// What one peer does beyond publishing its links.
#[derive(Clone)]
pub(crate) struct Options {
    /// Answers a resize with a frame of that size; without it the frame stays
    /// 80 x 24, as on a host that has not answered yet.
    pub(crate) resizes: bool,
    /// Lists its one pane, as a real host does; without it the frame has none.
    pub(crate) panes: bool,
    /// The explicit hyperlink's destination.
    pub(crate) osc8: String,
    /// The Herdr version in the welcome. Any but the one yebisu needs speaks
    /// another protocol.
    pub(crate) version: &'static str,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            resizes: false,
            panes: false,
            osc8: qa::OSC8.into(),
            version: sheprd_client::MIN_HERDR_VERSION,
        }
    }
}

struct State {
    out: Stream,
    options: Options,
    snapshot: ClientShellSnapshot,
    size: (u16, u16),
    serial: u64,
    printed: u64,
    popup: bool,
    /// Answers to `pane.link.resolve` wait here while held.
    held: Option<Vec<ServerMessage>>,
    /// Every move is answered with this error and not made.
    refusal: Option<serde_json::Value>,
}

pub(crate) struct Peer {
    state: Arc<Mutex<State>>,
    /// Everything the client sent.
    pub(crate) wire: mpsc::Receiver<ClientMessage>,
}

/// The cells to press for an explicit hyperlink at each edge of a frame:
/// top left, top right, middle, bottom left and bottom right.
pub(crate) fn spots((cols, rows): (u16, u16)) -> [(&'static str, (u16, u16)); 5] {
    let right = cols - width(qa::OSC8_TEXT);
    let middle = right / 2;
    [
        ("top left", (1, 0)),
        ("top right", (right + 12, 0)),
        ("middle", (middle + 7, rows / 2 - 1)),
        ("bottom left", (1, rows - 1)),
        ("bottom right", (right + 12, rows - 1)),
    ]
}

fn width(text: &str) -> u16 {
    u16::try_from(text.chars().count()).unwrap_or(u16::MAX)
}

impl State {
    fn frame(&self) -> PaneSurfaceFrame {
        let (cols, rows) = self.size;
        let mut shown = surface();
        shown.boot_id.clone_from(&self.snapshot.boot_id);
        shown.projection_revision = self.snapshot.revision;
        shown.surface_revision = self.serial;
        shown.frame.width = cols;
        shown.frame.height = rows;
        shown.frame.cells = vec![blank(); usize::from(cols) * usize::from(rows)];
        shown.frame.hyperlinks = vec![self.options.osc8.clone()];
        let right = cols - width(qa::OSC8_TEXT);
        for (column, row) in [
            (0, 0),
            (right, 0),
            (right / 2, rows / 2 - 1),
            (0, rows - 1),
            (right, rows - 1),
        ] {
            write_as(&mut shown, column, row, qa::OSC8_TEXT, Some(0), false);
        }
        let printed = format!("line {}", self.printed);
        write_as(&mut shown, 1, 1, &printed, None, false);
        write_as(&mut shown, 1, 2, qa::MAILTO, None, false);
        write_as(&mut shown, 1, rows / 2, qa::PLAIN, None, false);
        let (top, rest) = qa::WRAPPED.split_at(qa::WRAPPED_TOP.len());
        write_as(
            &mut shown,
            cols - width(top),
            rows / 2 + 1,
            top,
            None,
            false,
        );
        write_as(&mut shown, 0, rows / 2 + 2, rest, None, false);
        shown.panes = Vec::new();
        if self.options.panes {
            let rect = SurfaceRect {
                x: 0,
                y: 0,
                width: cols,
                height: rows,
            };
            let id = self.snapshot.focused_pane_id.as_deref().unwrap_or("w1:p1");
            shown.panes = vec![PaneSurfacePane {
                content_revision: self.printed + 1,
                // History above the screen: a swipe that reached the terminal
                // would ask the host to scroll.
                scroll: Some(PaneSurfaceScrollMetrics {
                    offset_from_bottom: 0,
                    max_offset_from_bottom: 100,
                    viewport_rows: u64::from(rows),
                }),
                ..pane(id, rect)
            }];
        }
        if self.popup {
            let (cols, rows) = (30, 6);
            shown.popup = Some(Box::new(ClientShellPopupSurface {
                terminal_id: "popup".into(),
                title: "Popup".into(),
                width: None,
                height: None,
                frame: FrameData {
                    width: cols,
                    height: rows,
                    cells: vec![blank(); usize::from(cols) * usize::from(rows)],
                    cursor: None,
                    hyperlinks: vec![],
                    graphics: vec![],
                },
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                pixel_width: 0,
                pixel_height: 0,
            }));
        }
        shown
    }

    fn send(&mut self, message: &ServerMessage) -> Result<(), Failed> {
        Ok(write_message(&mut self.out, message, MAX_FRAME_SIZE)?)
    }

    /// The next frame, with whatever changed since the last one.
    fn publish(&mut self) -> Result<(), Failed> {
        self.serial += 1;
        let frame = self.frame();
        self.send(&ServerMessage::PaneSurface(frame))
    }

    fn publish_snapshot(&mut self) -> Result<(), Failed> {
        let data = serde_json::to_string(&self.snapshot)?;
        self.send(&ServerMessage::EndpointControl {
            kind: ENDPOINT_SNAPSHOT_KIND.into(),
            data,
        })
    }

    fn answer(&mut self, request: &serde_json::Value) -> Result<(), Failed> {
        let id = request["id"].as_str().unwrap_or_default().to_owned();
        let method = request["method"].as_str().unwrap_or_default();
        let resolve = method == "pane.link.resolve";
        let refusal = self.refusal.clone().filter(|_| method.ends_with(".focus"));
        let result = if resolve {
            let regions = qa::mock_regions(&self.frame().frame, &request["params"]);
            serde_json::json!({"type": "pane_link_resolved", "regions": regions})
        } else {
            serde_json::json!({})
        };
        // A move shows its target before the answer, as Herdr 1 does.
        let moved = if refusal.is_some() {
            false
        } else if method == "workspace.focus" {
            self.snapshot.revision += 1;
            true
        } else {
            mock_commands::apply(&mut self.snapshot, request)
        };
        if moved {
            self.publish_snapshot()?;
            self.publish()?;
        }
        let data = match refusal {
            Some(error) => serde_json::json!({"id": id, "error": error}),
            None => serde_json::json!({"id": id, "result": result}),
        };
        let answer = ServerMessage::ClientShellEndpointResponseChunk {
            boot_id: self.snapshot.boot_id.clone(),
            request_id: id.clone(),
            final_chunk: true,
            data: serde_json::to_vec(&data)?,
        };
        if resolve && let Some(held) = &mut self.held {
            held.push(answer);
            return Ok(());
        }
        self.send(&answer)
    }
}

/// One space with two tabs, `w1:t1` in front.
fn two_tabs() -> Result<ClientShellSnapshot, Failed> {
    let mut snapshot: ClientShellSnapshot = serde_json::from_str(mock_peer::SNAPSHOT)?;
    let (Some(mut tab), Some(mut pane)) = (
        snapshot.tabs.first().cloned(),
        snapshot.panes.first().cloned(),
    ) else {
        return Err("the snapshot fixture has no tab".into());
    };
    tab.tab_id = "w1:t2".into();
    tab.number = 2;
    tab.label = "second".into();
    tab.focused = false;
    pane.pane_id = "w1:p2".into();
    pane.tab_id.clone_from(&tab.tab_id);
    pane.focused = false;
    snapshot.tabs.push(tab);
    snapshot.panes.push(pane);
    Ok(snapshot)
}

fn welcome(version: &str) -> Result<String, Failed> {
    let mut welcome: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/endpoint-welcome-v1.json"))?;
    welcome["server_version"] = version.into();
    if version != sheprd_client::MIN_HERDR_VERSION {
        welcome["generation"] = (ENDPOINT_PROTOCOL_GENERATION + 1).into();
    }
    welcome["methods"] = serde_json::json!([
        "client_shell.surface.set",
        "pane.copy_search",
        "pane.focus",
        "pane.link.resolve",
        "pane.scroll",
        "tab.focus",
        "workspace.focus"
    ]);
    welcome["capabilities"] = serde_json::json!(["surface_interest", "presentation_effects_fence"]);
    Ok(welcome.to_string())
}

fn serve(
    mut input: Stream,
    state: &Mutex<State>,
    receipts: &mpsc::Sender<ClientMessage>,
) -> Result<(), Failed> {
    let _: ClientMessage = read_message(&mut input, MAX_FRAME_SIZE)?;
    {
        let mut state = lock(state);
        let version = state.options.version;
        state.send(&ServerMessage::EndpointControl {
            kind: ENDPOINT_WELCOME_KIND.into(),
            data: welcome(version)?,
        })?;
        state.publish_snapshot()?;
        state.publish()?;
    }
    loop {
        let message: ClientMessage = read_message(&mut input, MAX_FRAME_SIZE)?;
        let _ = receipts.send(message.clone());
        let mut state = lock(state);
        match message {
            ClientMessage::ClientShellResize { surface_size, .. } if state.options.resizes => {
                state.size = (surface_size.cols, surface_size.rows);
                state.publish()?;
            }
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                state.answer(&serde_json::from_str(&request)?)?;
            }
            _ => {}
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Peer {
    pub(crate) fn connect(options: Options) -> (Client, Self) {
        Self::try_connect(options).unwrap_or_else(|e| panic!("links peer: {e}"))
    }

    fn try_connect(options: Options) -> Result<(Client, Self), Failed> {
        let (local, server) = Stream::pair()?;
        let state = Arc::new(Mutex::new(State {
            out: server.try_clone()?,
            options,
            snapshot: two_tabs()?,
            size: (80, 24),
            serial: 0,
            printed: 0,
            popup: false,
            held: None,
            refusal: None,
        }));
        let (receipts, wire) = mpsc::channel();
        let ends = mock_peer::test_end::close_at_test_end(&server);
        let shared = state.clone();
        std::thread::Builder::new()
            .name("yebisu-links-peer".into())
            .spawn(move || {
                let _ends = ends;
                // An ended socket is how every one of these peers stops.
                let _ = serve(server, &shared, &receipts);
            })?;
        let client = sheprd_client::connect_with_connector(
            ConnectTarget::Local,
            ConnectOptions::default(),
            true,
            move |_, _| Ok(local),
        )?;
        Ok((client, Self { state, wire }))
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        change(&mut state);
        state.publish().unwrap_or_else(|e| panic!("publish: {e}"));
    }

    /// One more line of output, away from every link.
    pub(crate) fn print(&self) {
        self.change(|state| state.printed += 1);
    }

    pub(crate) fn popup(&self, open: bool) {
        self.change(|state| state.popup = open);
    }

    /// From now on the host refuses every move with `error`.
    pub(crate) fn refuse_moves(&self, error: serde_json::Value) {
        lock(&self.state).refusal = Some(error);
    }

    /// Keeps the answers to `pane.link.resolve` back until `release`.
    pub(crate) fn hold_answers(&self) {
        lock(&self.state).held = Some(Vec::new());
    }

    /// Sends the answers held back, once the first question has come; false
    /// when none was asked.
    pub(crate) fn release(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut state = lock(&self.state);
            if state.held.as_ref().is_some_and(|held| !held.is_empty()) {
                for answer in state.held.take().unwrap_or_default() {
                    state
                        .send(&answer)
                        .unwrap_or_else(|e| panic!("answer: {e}"));
                }
                return true;
            }
            drop(state);
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether the client ended the connection, waited for.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn ended(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match self.wire.recv_timeout(Duration::from_millis(50)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                _ if Instant::now() >= deadline => return false,
                _ => {}
            }
        }
    }

    /// Waits for the first frame: nothing may come before the welcome.
    pub(crate) fn begun(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock(&self.state).serial == 0 {
            assert!(Instant::now() < deadline, "the peer sent no frame");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The transport ends, as when a host goes away: after the first frame,
    /// since a host that ends before its welcome counts as an outdated one,
    /// which is never dialed again.
    pub(crate) fn hang_up(&self) {
        self.begun();
        let _ = lock(&self.state).out.shutdown(Shutdown::Both);
    }
}
