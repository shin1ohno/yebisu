//! One connected view over a Herdr 1 or Herdr 2 host the test keeps: the
//! palette is used through its keys and painted controls, and what the host
//! received is read on the host's side.
use crate::{
    app::Smoke,
    core::{Session, herdr_doc_sync},
    core_mock::{Host, paste::Probe},
    mock_peer,
    native_menus::NativeCommand,
    shell::single_pane::Mailbox,
};
use gpui::{
    Bounds, Entity, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Pixels, Point, TestAppContext,
    VisualTestContext, Window, px, size,
};
use serde_json::Value;
use sheprd_client::{
    Client, Stream,
    protocol::{ClientKeyKind, ClientMessage, ClientPaneInputEvent, MAX_FRAME_SIZE, read_message},
};
use std::{
    sync::{atomic::Ordering, mpsc::Receiver},
    time::{Duration, Instant},
};

pub(crate) enum Peer {
    Herdr1(Receiver<ClientMessage>),
    Herdr2(Host, Probe),
}

/// What a host received: the requests' methods and what its terminals got.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Received {
    pub(crate) requests: Vec<String>,
    pub(crate) typed: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sidebar {
    Full,
    Rail,
}

impl Sidebar {
    pub(crate) fn other(self) -> Self {
        match self {
            Self::Full => Self::Rail,
            Self::Rail => Self::Full,
        }
    }
}

type CloseNative = Box<dyn FnOnce(&mut VisualTestContext)>;

pub(crate) struct Rig<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) peer: Peer,
    /// The Herdr 2 requests and inputs already read.
    read: (usize, usize),
    /// Closes the native field that is open, as UIKit does.
    pub(crate) native: Option<CloseNative>,
}

/// How long a state may take on a busy machine; a wait ends with the state.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

fn window(cx: &mut TestAppContext, width: f32) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1200.)));
    cx.update(|window, _| window.activate_window());
    // Every pane of a tab is drawn, whatever the column measures.
    view.update(cx, |this, _| {
        this.shell.single_pane.set_mailbox(Mailbox::detached())
    });
    (view, cx)
}

impl<'a> Rig<'a> {
    pub(crate) fn herdr1(
        cx: &'a mut TestAppContext,
        (client, received): (Client, Receiver<ClientMessage>),
    ) -> Self {
        let (view, cx) = window(cx, 1200.);
        view.update(cx, |this, _| {
            this.select_host("rig");
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
        });
        Self::connected(view, cx, Peer::Herdr1(received))
    }

    /// `document`: the host's `herdr-app` layout and the terminals it names.
    pub(crate) fn herdr2(
        cx: &'a mut TestAppContext,
        document: Option<(&str, &[&str])>,
        width: f32,
    ) -> Self {
        Self::herdr2_asking(cx, document, width, false)
    }

    /// `report_all`: its programs ask for every key and every release.
    pub(crate) fn herdr2_asking(
        cx: &'a mut TestAppContext,
        document: Option<(&str, &[&str])>,
        width: f32,
        report_all: bool,
    ) -> Self {
        let (view, cx) = window(cx, width);
        let (host, probe) = (Host::default(), Probe::default());
        if let Some((text, live)) = document {
            host.set_live(live);
            host.doc()
                .set_silent(serde_json::from_str(text).unwrap_or_else(|e| panic!("fixture: {e}")));
        }
        let (backend, _) = host
            .with_paste(report_all, probe.clone())
            .unwrap_or_else(|e| panic!("peer: {e}"));
        let reads = document.is_some();
        view.update(cx, |this, cx| {
            this.select_host("rig");
            if !reads {
                return this.connect_core_using(cx, move |_| Ok(backend));
            }
            let generation = this.terminal.link.reset_for_core();
            this.terminal.core_mode = true;
            this.terminal.live = crate::live::Live::default();
            this.terminal.core = Some(
                Session::start_doc(
                    "rig".into(),
                    generation,
                    this.terminal.link.inbox.clone(),
                    move || Ok(backend),
                    None,
                    Mailbox::detached(),
                    herdr_doc_sync::DocPlan {
                        source: herdr_doc_sync::DocSource::Core,
                        period: Duration::from_millis(200),
                    },
                )
                .unwrap_or_else(|e| panic!("start: {e}")),
            );
        });
        let mut rig = Self::connected(view, cx, Peer::Herdr2(host, probe));
        if reads {
            rig.pump("the document is read", |this| {
                crate::actions::current_core_session(&this.terminal)
                    .is_some_and(|row| row.doc.is_some())
            });
            rig.ready();
        }
        rig
    }

    /// Either host, with a recorded peer and no document.
    pub(crate) fn on(cx: &'a mut TestAppContext, herdr2: bool) -> Self {
        if herdr2 {
            return Self::herdr2(cx, None, 1200.);
        }
        Self::herdr1(
            cx,
            mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}")),
        )
    }

    /// Either host, whose programs ask for every key and every release or not.
    pub(crate) fn reporting(cx: &'a mut TestAppContext, herdr2: bool, report_all: bool) -> Self {
        let mut rig = match (herdr2, report_all) {
            (_, false) => return Self::on(cx, herdr2),
            (true, true) => Self::herdr2_asking(cx, None, 1200., true),
            (false, true) => {
                let peer = crate::find::peer::connect_quiet(true);
                Self::herdr1(cx, peer.unwrap_or_else(|e| panic!("peer: {e}")))
            }
        };
        rig.pump("the host says which keys it wants", |this| {
            this.refresh_terminal_input();
            this.terminal.input.report_all
        });
        rig
    }

    fn connected(view: Entity<Smoke>, cx: &'a mut VisualTestContext, peer: Peer) -> Self {
        let mut rig = Self {
            view,
            cx,
            peer,
            read: (0, 0),
            native: None,
        };
        rig.cx.update(|window, cx| {
            rig.view
                .update(cx, |this, cx| this.terminal_focus.focus(window, cx))
        });
        rig.ready();
        rig
    }

    /// Polls as the running app does until `done`, and draws the result.
    #[track_caller]
    pub(crate) fn pump(&mut self, what: &str, mut done: impl FnMut(&mut Smoke) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            let reached = self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                done(this)
            });
            if reached {
                break;
            }
            let status = self
                .view
                .read_with(self.cx, |this, _| this.terminal_status());
            assert!(Instant::now() < deadline, "{what}: {status}");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.draw();
    }

    pub(crate) fn draw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    /// The shown terminal takes input: no command is on its way.
    #[track_caller]
    pub(crate) fn ready(&mut self) {
        self.pump("the terminal takes input", |this| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.terminal.live.connected
                && this.terminal.live.surface.is_some()
                && this.terminal.navigating.is_none()
                && this.terminal.input.ready
        });
    }

    pub(crate) fn painted(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(selector.to_owned().leak())
    }

    #[track_caller]
    pub(crate) fn click_on(&mut self, selector: &str) {
        let Some(bounds) = self.painted(selector) else {
            panic!("{selector} is not painted")
        };
        self.click(bounds.center());
    }

    pub(crate) fn click(&mut self, at: Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// One press and release of a hardware key.
    pub(crate) fn press(&mut self, key: Keystroke) {
        self.cx.update(|window, cx| {
            window.dispatch_keystroke(key.clone(), cx);
        });
        self.cx.simulate_event(KeyUpEvent { keystroke: key });
        self.cx.run_until_parked();
    }

    /// One KeyDown of a key that stays down, as UIKit repeats it when `is_held`.
    pub(crate) fn key_down(&mut self, key: &'static str, is_held: bool) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        self.cx.simulate_event(KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input: false,
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn key_up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    /// `key` closes what covers the terminal, UIKit refuses to retire the old
    /// text view while it is down, and its release may ask again.
    #[track_caller]
    pub(crate) fn release_asks_again(&mut self, key: &'static str) -> bool {
        self.key_down(key, false);
        self.view.update(self.cx, |this, _| {
            assert!(this.terminal.input.requires_gesture(), "nothing to retire");
            this.retirement.reason = None;
        });
        self.key_up(key);
        // This build has no UIKit, so a request leaves only its reason.
        self.view
            .read_with(self.cx, |this, _| this.retirement.reason.is_some())
    }

    #[track_caller]
    pub(crate) fn close_native(&mut self) {
        let Some(close) = self.native.take() else {
            panic!("no native field is open")
        };
        close(self.cx);
        self.draw();
    }

    #[track_caller]
    pub(crate) fn press_keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            let Ok(key) = Keystroke::parse(key) else {
                panic!("no key {key}")
            };
            self.press(key);
        }
    }

    /// The iPad style's first key for the command `name`, as UIKit sends it.
    pub(crate) fn press_shortcut(&mut self, name: &str) {
        let shortcut = self.view.read_with(self.cx, |this, _| {
            crate::actions::catalog(&this.terminal)
                .into_iter()
                .find(|row| row.info.name == name)
                .and_then(|row| row.shortcuts.first().copied())
        });
        let Some(shortcut) = shortcut else {
            panic!("{name} has no shortcut")
        };
        let mut key = Keystroke::parse(shortcut).unwrap_or_else(|e| panic!("{shortcut}: {e}"));
        crate::actions::normalize_shortcut(&mut key);
        self.press(key);
    }

    /// The command `name` chosen in the OS menu.
    pub(crate) fn choose_in_menu(&mut self, name: &str) {
        let command = NativeCommand::named(name);
        self.cx.update(|window, cx| {
            self.view.update(cx, |this, cx| {
                this.install_native_menus(window, cx);
                this.native_command_action(&command, window, cx);
            })
        });
        self.cx.run_until_parked();
    }

    /// The open palette as its painted panel and field report it.
    #[track_caller]
    pub(crate) fn assert_palette(&mut self, open: bool, case: &str) {
        self.uikit_retires();
        let painted = self.painted("action-palette").is_some();
        self.cx.update(|window, cx| {
            let this = self.view.read(cx);
            let state = this.palette_qa(window);
            let status = &this.terminal.live.status;
            assert_eq!(painted, open, "{case}: palette painted: {status}, {state}");
            assert_eq!(state["open"], open, "{case}: {state}");
            if open {
                assert_eq!(state["session"], state["painted_session"], "{case}");
                assert_eq!(state["field_focused"], true, "{case}: {state}");
            }
        });
    }

    #[track_caller]
    pub(crate) fn open_palette(&mut self, case: &str) {
        self.press_keys("cmd-shift-p");
        self.assert_palette(true, &format!("{case}: Command-Shift-P"));
    }

    #[track_caller]
    pub(crate) fn close_palette(&mut self) {
        self.press_keys("escape");
        self.assert_palette(false, "Escape");
    }

    /// Types a command's label into the open palette, which selects its row.
    #[track_caller]
    pub(crate) fn find_row(&mut self, name: &str) {
        let label = self.label(name);
        self.cx.simulate_input(&label);
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            let state = self.view.read(cx).palette_qa(window);
            assert_eq!(state["query"], label.as_str(), "{state}");
            assert_eq!(state["selected_id"], name, "{label}");
        });
    }

    pub(crate) fn label(&mut self, name: &str) -> String {
        self.view.read_with(self.cx, |this, _| {
            this.palette_catalog()
                .into_iter()
                .find(|row| row.info.name == name)
                .map(|row| row.label)
                .unwrap_or_else(|| panic!("no command {name}"))
        })
    }

    /// UIKit retires the old text client, if the app asks it to.
    pub(crate) fn uikit_retires(&mut self) {
        self.cx.update(|window, cx| {
            self.view.update(cx, |this, cx| {
                uikit_answers(this, window);
                cx.notify();
            })
        });
        self.cx.run_until_parked();
    }

    /// The sidebar as it is drawn, not the saved choice.
    #[track_caller]
    pub(crate) fn sidebar(&mut self) -> Sidebar {
        self.draw();
        let list = self.painted("shell-sidebar-list").map(|b| b.size.width);
        let terminal = self.painted("terminal-input").map(|b| b.left());
        match (list, terminal) {
            (Some(width), Some(left)) if width >= px(290.) && left >= px(300.) => Sidebar::Full,
            (None, Some(left)) if left > px(60.) && left < px(90.) => Sidebar::Rail,
            other => panic!("the drawn sidebar is neither full nor the rail: {other:?}"),
        }
    }

    /// Everything the host received since the last call. The document's own
    /// reads are not a command's requests.
    pub(crate) fn received(&mut self) -> Received {
        let mut received = Received::default();
        match &self.peer {
            Peer::Herdr1(wire) => {
                for message in wire.try_iter() {
                    match message {
                        ClientMessage::ClientShellEndpointRequest { request, .. } => {
                            let request: Value = serde_json::from_str(&request)
                                .unwrap_or_else(|e| panic!("request: {e}"));
                            received
                                .requests
                                .push(request["method"].as_str().unwrap_or("?").to_owned());
                        }
                        ClientMessage::ClientShellPaneInput { events, .. } => {
                            for event in events {
                                received.typed.push_str(&typed(&event));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Peer::Herdr2(host, probe) => {
                let methods = host.doc().methods();
                let state = probe.lock();
                received.requests = methods[self.read.0..]
                    .iter()
                    .filter(|method| !matches!(method.as_str(), "doc.get" | "terminal.list"))
                    .cloned()
                    .chain(state.puts.iter().map(|_| "terminal.put".to_owned()))
                    .collect();
                for (_, bytes) in &state.inputs[self.read.1..] {
                    received.typed.push_str(&String::from_utf8_lossy(bytes));
                }
                self.read = (methods.len(), state.inputs.len());
            }
        }
        received
    }

    /// Everything the host received up to a text typed now, without the text:
    /// requests and input leave in order, so nothing is still on its way.
    #[track_caller]
    pub(crate) fn received_until_now(&mut self) -> Received {
        const FENCE: &str = "fence";
        self.uikit_retires();
        self.ready();
        // A close without a destination asked again when it had one.
        self.uikit_retires();
        self.cx.simulate_input(FENCE);
        let deadline = Instant::now() + PATIENCE;
        let mut all = Received::default();
        while !all.typed.contains(FENCE) {
            assert!(Instant::now() < deadline, "the fence never arrived");
            self.cx.run_until_parked();
            self.view.update(self.cx, |this, cx| this.poll_terminal(cx));
            let more = self.received();
            all.requests.extend(more.requests);
            all.typed.push_str(&more.typed);
            std::thread::sleep(Duration::from_millis(5));
        }
        all.typed = all.typed.replacen(FENCE, "", 1);
        all
    }

    /// The host is gone and the view knows it.
    #[track_caller]
    pub(crate) fn lose_host(&mut self) {
        mock_peer::test_end::hang_up();
        self.pump("the lost host reaches the view", link_ended);
    }

    /// The host is back, and the app dials it as its redial does.
    #[track_caller]
    pub(crate) fn reconnect(&mut self) {
        self.host_returns();
        self.view.update(self.cx, |this, cx| {
            this.start_host_connection("rig".into(), cx);
        });
        self.ready();
    }

    /// The host is back and answers the next dial. Returns the peer that was
    /// lost.
    #[track_caller]
    pub(crate) fn host_returns(&mut self) -> Peer {
        let fail = |error: crate::Error| -> ! { panic!("peer: {error}") };
        self.view.update(self.cx, |this, _| {
            let peer = if this.terminal.core_mode {
                let (host, probe) = (Host::default(), Probe::default());
                let dialed = host.with_paste(false, probe.clone());
                let (backend, _) = dialed.unwrap_or_else(|e| fail(e));
                this.terminal.core_test_backend = Some(backend);
                self.read = (0, 0);
                Peer::Herdr2(host, probe)
            } else {
                let dialed = mock_peer::connect_recorded(1);
                let (client, received) = dialed.unwrap_or_else(|e| fail(e));
                this.terminal.test_client = Some(client);
                Peer::Herdr1(received)
            };
            std::mem::replace(&mut self.peer, peer)
        })
    }

    /// The app's own redial one second after the loss, and a dial that hangs
    /// until the returned value ends it. The redial's clock is stopped again
    /// afterwards, so no second dial starts by itself.
    #[track_caller]
    pub(crate) fn redial(&mut self) -> Dial {
        let dial = match self.peer {
            Peer::Herdr1(_) => Dial::silent_herdr1(),
            Peer::Herdr2(..) => Dial::silent_herdr2(),
        };
        let start = Instant::now();
        let dial = self.cx.update(|window, cx| {
            self.view.update(cx, |this, cx| {
                let dial = match dial {
                    (Some(client), None, dial) => {
                        this.terminal.test_client = Some(client);
                        dial
                    }
                    (None, Some(backend), dial) => {
                        this.terminal.core_test_backend = Some(backend);
                        dial
                    }
                    _ => panic!("one dial"),
                };
                this.redial.enabled = true;
                this.poll_core_redial_at(start, cx);
                this.poll_core_redial_at(start + Duration::from_secs(1), cx);
                this.redial.enabled = false;
                assert!(
                    this.terminal.test_client.is_none()
                        && this.terminal.core_test_backend.is_none(),
                    "the redial did not start"
                );
                // The dial asks UIKit in the same turn, before the next frame.
                uikit_answers(this, window);
                dial
            })
        });
        self.draw();
        self.view.read_with(self.cx, |this, _| {
            assert!(!link_ended_now(this), "the dial already ended")
        });
        dial
    }

    /// The hanging dial fails. What the app sent it is returned.
    #[track_caller]
    pub(crate) fn fail(&mut self, dial: Dial) -> Received {
        let received = match dial {
            Dial::Herdr1(mut server) => {
                let mut received = Received::default();
                while let Ok(message) =
                    read_message::<_, ClientMessage>(&mut server, MAX_FRAME_SIZE)
                {
                    if matches!(
                        message,
                        ClientMessage::ClientShellPaneInput { .. }
                            | ClientMessage::ClientShellEndpointRequest { .. }
                    ) {
                        received.requests.push(format!("{message:?}"));
                    }
                }
                received
            }
            Dial::Herdr2(host, probe) => {
                probe.close.store(true, Ordering::Release);
                probe.before_read.resume();
                let inputs = &probe.lock().inputs;
                Received {
                    requests: host.doc().methods(),
                    typed: inputs
                        .iter()
                        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
                        .collect(),
                }
            }
        };
        self.pump("the dial fails", link_ended);
        received
    }
}

/// A dial the peer never answers.
pub(crate) enum Dial {
    Herdr1(Stream),
    Herdr2(Host, Probe),
}

type Dialed = (
    Option<Client>,
    Option<sheprd_core_client::CoreBackend>,
    Dial,
);

impl Dial {
    fn silent_herdr1() -> Dialed {
        let (local, server) = Stream::pair().unwrap_or_else(|e| panic!("pair: {e}"));
        server
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap_or_else(|e| panic!("timeout: {e}"));
        let client = sheprd_client::connect_with_connector(
            sheprd_client::ConnectTarget::Local,
            sheprd_client::ConnectOptions::default(),
            true,
            move |_, _| Ok(local),
        )
        .unwrap_or_else(|e| panic!("client: {e}"));
        (Some(client), None, Self::Herdr1(server))
    }

    fn silent_herdr2() -> Dialed {
        let (host, probe) = (Host::default(), Probe::default());
        // The peer answers the hello and then reads nothing.
        probe.before_read.arm();
        let (backend, _) = host
            .with_paste(false, probe.clone())
            .unwrap_or_else(|e| panic!("peer: {e}"));
        (None, Some(backend), Self::Herdr2(host, probe))
    }
}

/// UIKit's answer to the app's request to retire the old text client. The host
/// build has no UIKit, so the answer comes here, and only when the app would
/// ask (`submit_text_retirement`): the owner has the focus and there is
/// something to retire for. Find asks for its own field (find/retirement.rs).
pub(crate) fn uikit_answers(this: &mut Smoke, window: &Window) {
    let palette = this.local_palette_retirement().is_some();
    if this.terminal.input.requires_gesture()
        && this.retirement_owner_focused(palette, window)
        && let Some(ticket) = this.begin_text_retirement(40)
    {
        assert!(this.complete_text_retirement(&ticket, 40, 41));
    }
    if this.terminal_focus.is_focused(window)
        && let Some(ticket) = this.begin_find_retirement(40)
    {
        assert!(this.complete_find_retirement(&ticket, 40, 41, window));
    }
}

fn link_ended_now(this: &Smoke) -> bool {
    !this.terminal.live.connected
        && match &this.terminal.core {
            Some(core) => core.finished(),
            None => {
                this.terminal.link.drained.load(Ordering::Acquire)
                    && this
                        .terminal
                        .link
                        .reader
                        .as_ref()
                        .is_none_or(|reader| reader.is_finished())
            }
        }
}

fn link_ended(this: &mut Smoke) -> bool {
    link_ended_now(this)
}

/// A text as it is; any other press, repeat or paste so that it cannot be
/// missed.
fn typed(event: &ClientPaneInputEvent) -> String {
    match event {
        ClientPaneInputEvent::TextCommit(text) => text.clone(),
        ClientPaneInputEvent::Key { kind, .. } if *kind == ClientKeyKind::Release => String::new(),
        other => format!("<{other:?}>"),
    }
}
