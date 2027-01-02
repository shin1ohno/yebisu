//! The paste tests' window: the real view with real clients on in-process
//! hosts of either Herdr, the app's own controls, and what every connection
//! received, in order, in one short form for both kinds.
use crate::{
    app::Smoke,
    core::{
        Session,
        herdr_doc_sync::{DocPlan, DocSource},
    },
    core_mock::{self, paste::Probe},
    handoff::{AsyncPublicationGate, PublicationControl},
    mock_peer,
    navigation_order_tests::peer::click,
    shell::{HerdrKind, single_pane::Mailbox},
};
use gpui::{
    ClipboardEntry, ClipboardItem, Entity, EntityInputHandler, TestAppContext, VisualTestContext,
    px, size,
};
use serde_json::{Value, json};
use sheprd_client::protocol::{ClientClipboardImageTarget, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

/// The picture of a paste that a test gives up, and of one it finishes.
pub(crate) const OLD: (u32, u32) = (40, 30);
pub(crate) const NEW: (u32, u32) = (24, 32);
/// No state is waited for longer, however busy the machine is: a debug build
/// needs half a minute for a large picture beside other tests.
const LONGEST: Duration = Duration::from_secs(120);
/// The path a Herdr 2 host gives the old picture, if it was sent.
pub(crate) const OLD_PATH: &str = "/stale/old.png";

pub(crate) fn png((width, height): (u32, u32)) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("png: {e}"));
    bytes.into_inner()
}

/// A picture that does not compress: the bytes are a fixed pseudo-random run.
pub(crate) fn noise(width: u32, height: u32) -> Vec<u8> {
    large(width, height, height)
}

/// A PNG without compression, so as many bytes as its pixels have, with noise
/// in the first `rows` only. What the app makes of it is as large as that
/// noise, and a debug build needs seconds less for it than for noise all over.
pub(crate) fn large(width: u32, height: u32, rows: u32) -> Vec<u8> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut seed = 0x9e37_79b9_u32;
    let pixels = image::RgbaImage::from_fn(width, height, |_, row| {
        if row >= rows {
            return image::Rgba([7, 9, 11, 255]);
        }
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        image::Rgba(seed.to_le_bytes())
    });
    let mut bytes = Vec::new();
    let (stored, plain) = (CompressionType::Uncompressed, FilterType::NoFilter);
    let encoder = PngEncoder::new_with_quality(&mut bytes, stored, plain);
    image::DynamicImage::ImageRgba8(pixels)
        .write_with_encoder(encoder)
        .unwrap_or_else(|e| panic!("noise: {e}"));
    bytes
}

pub(crate) fn image(bytes: Vec<u8>) -> ClipboardEntry {
    ClipboardEntry::Image(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes))
}

/// `format width x height` of a picture as it was received.
fn measured(bytes: &[u8]) -> String {
    let format = image::guess_format(bytes);
    match image::load_from_memory(bytes) {
        Ok(image) => format!("{format:?} {}x{}", image.width(), image.height()),
        Err(error) => format!("broken picture of {} bytes: {error}", bytes.len()),
    }
}

enum Wire {
    One(Receiver<ClientMessage>),
    Two(Probe),
}

/// One connection to a host and what arrived on it.
pub(crate) struct Connection {
    pub(crate) host: &'static str,
    wire: Wire,
    got: Vec<String>,
    /// The Herdr 2 host behind it.
    peer: Option<core_mock::Host>,
}

impl Connection {
    pub(crate) fn peer(&self) -> &core_mock::Host {
        let peer = self.peer.as_ref();
        peer.unwrap_or_else(|| panic!("{}: not a Herdr 2 host", self.host))
    }

    pub(crate) fn probe(&self) -> &Probe {
        match &self.wire {
            Wire::Two(probe) => probe,
            Wire::One(_) => panic!("{}: not a Herdr 2 connection", self.host),
        }
    }

    /// Everything received so far: `terminal what`, in order. A picture that
    /// Herdr 2 got stands before the path it was answered with.
    pub(crate) fn received(&mut self) -> Vec<String> {
        match &self.wire {
            Wire::One(wire) => {
                for message in wire.try_iter() {
                    herdr1(message, &mut self.got);
                }
            }
            Wire::Two(probe) => self.got = herdr2(probe),
        }
        self.got.clone()
    }
}

fn herdr1(message: ClientMessage, got: &mut Vec<String>) {
    match message {
        ClientMessage::ClientShellPaneInput { pane_id, events } => {
            got.extend(events.into_iter().map(|event| match event {
                ClientPaneInputEvent::Paste(text) => format!("{pane_id} paste {text}"),
                ClientPaneInputEvent::TextCommit(text) => format!("{pane_id} text {text}"),
                other => format!("{pane_id} {other:?}"),
            }));
        }
        ClientMessage::ClipboardImage {
            target,
            extension,
            data,
        } => {
            let target = match target {
                ClientClipboardImageTarget::Pane(id) => id,
                other => format!("{other:?}"),
            };
            assert_eq!(extension, "png");
            got.push(format!("{target} picture {}", measured(&data)));
        }
        ClientMessage::ClientShellPopupInput { .. } => got.push(format!("{message:?}")),
        _ => {}
    }
}

fn herdr2(probe: &Probe) -> Vec<String> {
    let state = probe.lock();
    let mut pictures: Vec<_> = state
        .puts
        .iter()
        .enumerate()
        .map(|(index, put)| {
            assert_eq!(put["request"]["params"]["name"], "paste.png");
            let bytes: Vec<u8> =
                serde_json::from_value(put["bytes"].clone()).unwrap_or_else(|e| panic!("{e}"));
            let terminal = put["request"]["params"]["terminal"].as_str();
            let line = format!("{} picture {}", terminal.unwrap_or("?"), measured(&bytes));
            (path(index), Some(line))
        })
        .collect();
    let mut inputs = Vec::new();
    for (terminal, bytes) in &state.inputs {
        let text = String::from_utf8_lossy(bytes);
        let line = match text
            .strip_prefix("\x1b[200~")
            .and_then(|text| text.strip_suffix("\x1b[201~"))
        {
            Some(text) => {
                let sent = pictures.iter_mut().find(|(path, _)| path == text);
                inputs.extend(sent.and_then(|(_, line)| line.take()));
                format!("{terminal} paste {text}")
            }
            None => format!("{terminal} text {text}"),
        };
        inputs.push(line);
    }
    let unanswered = pictures.into_iter().filter_map(|(_, line)| line);
    unanswered.chain(inputs).collect()
}

/// The path the private host gives its picture `index`, as it is typed.
pub(crate) fn path(index: usize) -> String {
    format!("/state\\ with\\ space/paste-{index}.png")
}

/// Two spaces: a tab with two panes and a tab with one, and a second space.
fn document() -> Value {
    let pane = |id: u32, terminal: &str| json!({"id": format!("p{id:032}"), "type": "block", "content": {"terminal": terminal}});
    let tab = |id: u32, name: &str, panes: Vec<Value>| {
        let id = format!("tb{id:032}");
        json!({"id": id, "name": name, "root": {"id": id, "type": "row", "children": panes}})
    };
    let space = |id: u32, name: &str, tabs: Vec<Value>| json!({"id": format!("sp{id:032}"), "name": name, "folder": "/src", "tabs": tabs});
    json!({"spaces": [
        space(15, "Build", vec![
            tab(15, "one", vec![pane(15, "t1"), pane(16, "t2")]),
            tab(16, "two", vec![pane(17, "t3")]),
        ]),
        space(16, "Other", vec![tab(17, "three", vec![pane(18, "t30")])]),
    ]})
}

pub(crate) struct Rig<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    /// The host connected last, the one shown first, is a Herdr 2.
    pub(crate) core: bool,
    pub(crate) connections: Vec<Connection>,
    /// The case that runs and the items it is about, in every failure.
    pub(crate) row: String,
    pub(crate) items: String,
    /// Herdr 2 hosts have a herdr-app document; otherwise only the iPad has
    /// tabs for them.
    documented: bool,
}

/// Shown, drawn at the size it asked for, and ready for a paste. Typing may
/// still wait for a tap after a sheet; Paste does not.
fn ready(this: &mut Smoke) -> bool {
    this.refresh_terminal_input();
    this.sync_handoff();
    this.terminal.live.connected
        && this.terminal.navigating.is_none()
        && this.terminal.input.ready
        && this.handoff.stamp.is_some()
}

impl<'a> Rig<'a> {
    /// A terminal on each of `hosts`, the last one shown.
    pub(crate) fn new(cx: &'a mut TestAppContext, core: bool, hosts: &[&'static str]) -> Self {
        let hosts: Vec<_> = hosts.iter().map(|host| (*host, core)).collect();
        Self::with(cx, &hosts)
    }

    /// The same for hosts that are each a Herdr 2 (true) or a Herdr 1.
    pub(crate) fn with(cx: &'a mut TestAppContext, hosts: &[(&'static str, bool)]) -> Self {
        Self::arranged(cx, hosts, true)
    }

    /// The same with or without a herdr-app document on the Herdr 2 hosts.
    pub(crate) fn arranged(
        cx: &'a mut TestAppContext,
        hosts: &[(&'static str, bool)],
        documented: bool,
    ) -> Self {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        cx.update(|window, _| window.activate_window());
        view.update(cx, |this, _| {
            this.shell.single_pane.set_mailbox(Mailbox::detached());
        });
        let mut rig = Self {
            view,
            cx,
            core: false,
            connections: Vec::new(),
            row: String::new(),
            items: String::new(),
            documented,
        };
        for (host, core) in hosts {
            rig.core = *core;
            rig.connect(host);
        }
        rig
    }

    fn connect(&mut self, host: &'static str) {
        if self.core {
            let documented = self.documented;
            let (backend, probe, peer) = Self::core_host(documented);
            self.view.update(self.cx, |this, _| {
                this.select_host_kind(host, HerdrKind::Herdr2);
                this.terminal.reconnect.begin(host.into());
                let generation = this.terminal.link.reset_for_core();
                // A test build reads no shared document unless it is told to.
                let session = Session::start_doc(
                    host.into(),
                    generation,
                    this.terminal.link.inbox.clone(),
                    move || Ok(backend),
                    None,
                    Mailbox::detached(),
                    DocPlan {
                        source: DocSource::Core,
                        period: Duration::from_millis(200),
                    },
                );
                this.terminal.core = Some(session.unwrap_or_else(|e| panic!("{host}: {e}")));
            });
            self.attached(host, Wire::Two(probe), Some(peer));
            // A document that comes late is drawn anew.
            self.wait("the document is not drawn", |this| {
                if !documented {
                    return ready(this) && this.shown_terminal().is_some();
                }
                let tabs = this.core_tabs();
                let panes: Vec<_> = tabs.iter().map(|tab| tab.panes.as_slice()).collect();
                let [one, two] = panes[..] else {
                    return false;
                };
                ready(this) && one == ["t1", "t2"] && two == ["t3"]
            });
        } else {
            let (client, wire) =
                mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
            self.view.update(self.cx, |this, _| {
                this.select_host(host);
                let generation = this.terminal.link.reset();
                this.terminal.link.install(generation, Ok(client));
            });
            self.attached(host, Wire::One(wire), None);
        }
    }

    fn core_host(documented: bool) -> (sheprd_core_client::CoreBackend, Probe, core_mock::Host) {
        let host = core_mock::Host::default();
        if documented {
            host.set_live(&["t1", "t2", "t3", "t30"]);
            host.doc().set_silent(document());
        } else {
            host.set_live(&[]);
        }
        let probe = Probe {
            bracketed: true,
            ..Probe::default()
        };
        let (backend, _) = host
            .with_paste(false, probe.clone())
            .unwrap_or_else(|e| panic!("core peer: {e}"));
        (backend, probe, host)
    }

    fn attached(&mut self, host: &'static str, wire: Wire, peer: Option<core_mock::Host>) {
        self.connections.push(Connection {
            host,
            wire,
            got: Vec::new(),
            peer,
        });
        self.until_ready(&format!("{host} connects"));
    }

    /// Polls as the app's timer does until `done`.
    #[track_caller]
    pub(crate) fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Smoke) -> bool) {
        let deadline = Instant::now() + LONGEST;
        loop {
            crate::core::paste_test_support::pump();
            self.cx.run_until_parked();
            if self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                done(this)
            }) {
                self.cx.run_until_parked();
                return;
            }
            if Instant::now() >= deadline {
                let state = self.view.update(self.cx, |this, _| {
                    format!(
                        "{} connected {} ready {} navigating {} stamp {} gesture {} workers {}",
                        this.terminal_status(),
                        this.terminal.live.connected,
                        this.terminal.input.ready,
                        this.terminal.navigating.is_some(),
                        this.handoff.stamp.is_some(),
                        this.terminal.input.requires_gesture(),
                        this.handoff.workers,
                    )
                });
                panic!("{} {}: {what}: {state}", self.items, self.row);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[track_caller]
    pub(crate) fn until_ready(&mut self, what: &str) {
        self.wait(what, ready);
    }

    /// Waits until the terminal shown is `terminal` of `host` and takes input.
    #[track_caller]
    pub(crate) fn shows(&mut self, host: &str, terminal: &str) {
        self.wait(&format!("{host} {terminal} is not shown"), |this| {
            this.terminal.reconnect.target == host
                && ready(this)
                && this.shown_terminal().as_deref() == Some(terminal)
        });
    }

    #[track_caller]
    pub(crate) fn click(&mut self, selector: &'static str) {
        self.cx.run_until_parked();
        click(self.cx, selector);
    }

    /// An item of the ... menu.
    #[track_caller]
    pub(crate) fn menu(&mut self, item: &'static str) {
        self.click("shell-more");
        self.click(item);
    }

    /// Commits `text` as UIKit does, to whatever has the focus.
    pub(crate) fn commit(&mut self, text: &str) {
        self.view.update_in(self.cx, |this, window, cx| {
            this.replace_text_in_range(None, text, window, cx);
        });
    }

    /// Does `act` before the worker of this Herdr 2 host goes on, as before a
    /// slow host's answer.
    #[track_caller]
    pub(crate) fn while_the_worker_waits(&mut self, host: &str, act: impl FnOnce(&mut Self)) {
        let (entered, arrived) = std::sync::mpsc::sync_channel(1);
        let (release, resume) = std::sync::mpsc::sync_channel(1);
        self.view.update(self.cx, |this, _| {
            let gate = crate::handoff::PublicationGate {
                entered,
                release: resume,
            };
            let view = this.terminal_for(host, HerdrKind::Herdr2);
            view.and_then(|view| view.core.as_ref())
                .unwrap_or_else(|| panic!("{host} has no session"))
                .send(crate::core::Command::PauseInput(gate))
                .unwrap_or_else(|e| panic!("pause: {e}"));
        });
        arrived
            .recv_timeout(LONGEST)
            .unwrap_or_else(|e| panic!("{}: the worker goes on: {e}", self.row));
        act(self);
        release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    }

    /// Types `text-0` and returns the terminal that got it. A tab that is
    /// drawn anew just then, for a document that was read again, drops what
    /// was typed for the frame before; the next number is typed in that case.
    #[track_caller]
    pub(crate) fn types(&mut self, connection: usize, text: &str) -> String {
        let deadline = Instant::now() + LONGEST;
        for attempt in 0_u32.. {
            self.until_ready("nothing takes input");
            let epoch = |rig: &mut Self| {
                rig.view
                    .update(rig.cx, |this, _| this.terminal.live.input_epoch)
            };
            let typed = epoch(self);
            let word = format!("{text}-{attempt}");
            self.commit(&word);
            let end = format!(" text {word}");
            while epoch(self) == typed {
                self.wait("", |_| true);
                let got = self.connections[connection].received();
                if let Some(terminal) = got.iter().find_map(|line| line.strip_suffix(&end)) {
                    return terminal.to_owned();
                }
                assert!(
                    Instant::now() < deadline,
                    "{} {}: {word} never came: {got:?}",
                    self.items,
                    self.row
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        unreachable!()
    }

    pub(crate) fn copy(&mut self, entries: Vec<ClipboardEntry>) {
        self.cx.write_to_clipboard(ClipboardItem { entries });
    }

    pub(crate) fn copy_text(&mut self, text: &str) {
        self.copy(vec![ClipboardEntry::String(text.to_owned().into())]);
    }

    /// Holds the next picture or Herdr 1 paste once it is prepared, where a
    /// large one spends its time, until the returned control opens.
    pub(crate) fn hold_preparation(&mut self) -> PublicationControl {
        let (gate, control) = AsyncPublicationGate::new();
        let task = self.cx.background_executor.spawn(gate);
        self.view.update(self.cx, |this, _| {
            this.handoff.completion_gate = Some(task);
        });
        control
    }

    pub(crate) fn serial(&mut self) -> u64 {
        self.view.read_with(self.cx, |this, _| this.handoff.serial)
    }

    /// Whether the status line draws exactly `text`, by itself.
    pub(crate) fn said(&mut self, text: &str) -> Result<(), String> {
        crate::reason::tests::drawn(&self.view, self.cx, text)
    }

    /// The next update of the host reaches the view, with its own status.
    pub(crate) fn host_speaks(&mut self) {
        self.view.update(self.cx, |this, cx| {
            if let Ok(mut live) = this.terminal.link.inbox.lock() {
                live.dirty = true;
            }
            this.poll_terminal(cx);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    #[track_caller]
    pub(crate) fn worker_ends(&mut self) {
        self.wait("the paste's worker goes on", |this| {
            this.handoff.workers == 0
        });
    }

    /// Waits until `connection` received `line`.
    #[track_caller]
    pub(crate) fn arrives(&mut self, connection: usize, line: &str) {
        let deadline = Instant::now() + LONGEST;
        loop {
            self.wait("", |_| true);
            let got = self.connections[connection].received();
            if got.iter().any(|got| got == line) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{} {}: {line:?} never came: {got:?}",
                self.items,
                self.row
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Pastes a fresh text and a fresh picture into the terminal shown and
    /// types a word behind them, by the ... menu and the text input. Returns
    /// what the host has to receive for that. The connection is ordered and
    /// whatever was kept back leaves with the next paste, so nothing old can
    /// come after the word.
    #[track_caller]
    pub(crate) fn fresh(&mut self, connection: usize, terminal: &str, name: &str) -> Vec<String> {
        let host = self.connections[connection].host;
        let core = matches!(self.connections[connection].wire, Wire::Two(_));
        self.shows(host, terminal);
        self.copy_text(&format!("fresh-{name}"));
        self.menu("shell-overflow-item-Paste");
        self.worker_ends();
        self.shows(host, terminal);
        let index = if core {
            self.connections[connection].probe().lock().puts.len()
        } else {
            0
        };
        self.copy(vec![image(png(NEW))]);
        self.menu("shell-overflow-item-Paste image");
        self.worker_ends();
        self.shows(host, terminal);
        let end = format!("end-{name}");
        self.commit(&end);
        let end = format!("{terminal} text {end}");
        self.arrives(connection, &end);
        let mut lines = vec![
            format!("{terminal} paste fresh-{name}"),
            format!("{terminal} picture Ok(Png) {}x{}", NEW.0, NEW.1),
        ];
        if core {
            lines.push(format!("{terminal} paste {}", path(index)));
        }
        lines.push(end);
        lines
    }

    /// Ends the app's connections. The test window outlives its case, and
    /// every session of a table would go on polling beside the next ones.
    pub(crate) fn end(self) {
        self.view.update(self.cx, |this, _| {
            this.board.hidden.clear();
            this.board.hidden_core.clear();
            this.terminal = Default::default();
        });
    }

    /// The host connected last goes away.
    pub(crate) fn lose_the_link(&mut self) {
        mock_peer::test_end::hang_up_newest();
        self.wait("the link does not end", |this| {
            !this.terminal.live.connected
        });
    }

    /// A new connection for the app's next dial of `host`, whatever is on the
    /// screen: only the dial over SSH is left out.
    fn next_dial(&mut self, host: &str, core: bool) -> (Wire, Option<core_mock::Host>) {
        if core {
            let (backend, probe, peer) = Self::core_host(self.documented);
            self.view.update(self.cx, |this, _| {
                this.terminal.core_test_backend = Some(backend);
            });
            return (Wire::Two(probe), Some(peer));
        }
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        self.view.update(self.cx, |this, _| {
            let shown = this.terminal.reconnect.target == host && !this.terminal.core_mode;
            let view = if shown {
                &mut this.terminal
            } else {
                this.board.hidden.entry(host.to_owned()).or_default()
            };
            view.test_client = Some(client);
        });
        (Wire::One(wire), None)
    }

    /// Expects `open` to dial `host` and to show it, and nothing else. Returns
    /// its new connection. Its caller needs the host build's fixture jobs.
    #[cfg(not(target_os = "ios"))]
    #[track_caller]
    pub(crate) fn opens(
        &mut self,
        (host, core): (&'static str, bool),
        open: impl FnOnce(&mut Self),
    ) -> usize {
        let (wire, peer) = self.next_dial(host, core);
        open(self);
        let kind = if core {
            HerdrKind::Herdr2
        } else {
            HerdrKind::Herdr1
        };
        self.wait("the chosen host is not shown", |this| {
            this.terminal.reconnect.target == host && this.terminal.herdr_kind() == kind
        });
        self.core = core;
        self.attached(host, wire, peer);
        self.connections.len() - 1
    }

    /// Dials the host of `connection` again and returns the terminal shown.
    pub(crate) fn reconnect(&mut self, connection: usize) -> String {
        let host = self.connections[connection].host;
        let (wire, peer) = self.next_dial(host, self.core);
        self.click("shell-status-reconnect");
        self.attached(host, wire, peer);
        self.view.read_with(self.cx, |this, _| {
            this.shown_terminal()
                .unwrap_or_else(|| panic!("no terminal is shown"))
        })
    }
}

impl Smoke {
    /// The pane that typing goes to, by the address its host knows.
    pub(crate) fn shown_terminal(&self) -> Option<String> {
        if self.terminal.core_mode {
            let tab = self.core_tabs().into_iter().find(|tab| tab.active)?;
            return tab.panes.get(tab.focused_pane).cloned();
        }
        match &self.handoff.stamp.as_ref()?.destination.target {
            crate::terminal::InputTarget::Pane(id) => Some(id.clone()),
            crate::terminal::InputTarget::Popup(_) => None,
        }
    }
}
