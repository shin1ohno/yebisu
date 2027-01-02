use crate::app::Smoke;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::{Arc, atomic::AtomicBool, mpsc::Receiver},
    time::{Duration, Instant},
};

pub(crate) enum Wire {
    Legacy(Receiver<ClientMessage>),
    Core(Receiver<(u32, Vec<u8>)>),
}

impl Wire {
    /// Appends the text the terminal received: Herdr 1 text commits, or the
    /// bytes Herdr 2 wrote.
    pub(crate) fn drain_text(&self, received: &mut String) {
        use sheprd_client::protocol::ClientPaneInputEvent;
        match self {
            Self::Legacy(rx) => {
                for message in rx.try_iter() {
                    if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                        for event in events {
                            if let ClientPaneInputEvent::TextCommit(text) = event {
                                received.push_str(&text);
                            }
                        }
                    }
                }
            }
            Self::Core(rx) => {
                for (_, bytes) in rx.try_iter() {
                    received.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }
    pub(super) fn observed_contains(&self, needle: &str) -> bool {
        match self {
            Self::Legacy(wire) => wire
                .try_iter()
                .any(|message| format!("{message:?}").contains(needle)),
            Self::Core(wire) => wire
                .try_iter()
                .any(|(_, bytes)| String::from_utf8_lossy(&bytes).contains(needle)),
        }
    }
}

pub(crate) fn connected(
    cx: &mut TestAppContext,
    core: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx, wire, _) = connected_closable(cx, core);
    (view, cx, wire)
}

/// As `connected`; for Herdr 2 it also returns the mock peer's close flag.
/// Setting it makes the peer close its socket, so the real worker stops and
/// reports the lost peer itself (core.rs). A test that writes a lost peer
/// into the inbox instead races the running worker: its next publication
/// replaces the whole inbox and reads connected again.
pub(crate) fn connected_closable(
    cx: &mut TestAppContext,
    core: bool,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Wire,
    Option<Arc<AtomicBool>>,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let mut close = None;
    let wire = if core {
        let probe = crate::core_mock::paste::Probe::default();
        close = Some(probe.close.clone());
        let Ok((backend, wire)) = crate::core_mock::Host::default().with_paste(false, probe) else {
            panic!("core peer creation failed")
        };
        view.update(cx, |this, cx| {
            this.select_host("private-core");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
        Wire::Core(wire)
    } else {
        let Ok((client, wire)) = crate::mock_peer::connect_recorded(1) else {
            panic!("peer creation failed")
        };
        view.update(cx, |this, _| {
            this.select_host("sandbox");
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
        });
        Wire::Legacy(wire)
    };
    cx.update(|window, _| window.activate_window());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        let ready = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.poll_terminal(cx);
                this.terminal.size = None;
                this.refresh_terminal_input();
                this.terminal.live.connected
                    && this.terminal.live.surface.is_some()
                    && this.terminal.input.ready
            })
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "terminal readiness timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    (view, cx, wire, close)
}

/// `refresh_terminal_input` keeps what it saw last while the peer's thread
/// writes the inbox; the app's next poll reads it then. After a palette that
/// was nothing to type into, so a test that goes on at once waits for it.
pub(super) fn refresh_to_ready(this: &mut Smoke) {
    let deadline = Instant::now() + Duration::from_secs(10);
    this.refresh_terminal_input();
    while !this.terminal.input.ready && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
        this.refresh_terminal_input();
    }
}

/// The host test adapter acknowledges native retirement explicitly; the
/// Simulator tests must exercise UIKit's real acknowledgement separately.
pub(super) fn assert_fresh_input(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    forbidden: &str,
) {
    view.update(cx, |this, _| this.controlled_text_retirement());
    cx.run_until_parked();
    cx.simulate_input("palette-sentinel");
    cx.simulate_input("palette-fifo-fence");
    // Each letter is a write of the connection's own thread, which a busy
    // machine runs late, and one typed while the terminal changes its size
    // leaves with a later poll. A lost letter never comes, however long this is.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut received = String::new();
    loop {
        cx.run_until_parked();
        // The app's 33 ms timer (app.rs), which the test clock never fires.
        // Toggle Sidebar resizes the terminal, and until a poll takes the new
        // frame every repaint makes the input unready again.
        view.update(cx, |this, cx| this.poll_terminal(cx));
        wire.drain_text(&mut received);
        if received.contains("palette-fifo-fence") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal input did not reach FIFO fence: {received:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !received.contains(forbidden),
        "palette text leaked: {received:?}"
    );
    assert_eq!(
        received.matches("palette-sentinel").count(),
        1,
        "{received:?}"
    );
    assert_eq!(
        received.matches("palette-fifo-fence").count(),
        1,
        "{received:?}"
    );
}
