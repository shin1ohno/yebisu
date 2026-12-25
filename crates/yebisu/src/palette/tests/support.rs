use crate::{app::Smoke, input_port::world::field::PALETTE};
use gpui::{Entity, EntityInputHandler, TestAppContext, VisualTestContext, px, size};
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
    pub(super) fn drain_text(&self, received: &mut String) {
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

/// Runs `f` as a callback of the window does.
pub(super) fn on<R>(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
) -> R {
    cx.update(|window, cx| view.update(cx, |this, cx| f(this, window, cx)))
}

/// Opens the palette with its key; it has the cursor.
pub(super) fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(state["open"], true, "{state}");
        assert_eq!(state["field_focused"], true, "{state}");
    });
}

/// The field as the input core has it.
pub(super) fn field(this: &Smoke) -> yebisu_input::Document {
    let typed = this.input_port.core.field(PALETTE);
    typed.unwrap_or_else(|| panic!("no palette field")).clone()
}

/// The software keyboard, or the end of a composition.
pub(super) fn type_text(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    on(view, cx, |this, window, cx| {
        this.replace_text_in_range(None, text, window, cx);
    });
    cx.run_until_parked();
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
        let ready = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            // The Herdr 1 peer keeps its size, so no frame has the one asked.
            this.terminal.size = None;
            this.sync_input(None, cx);
            this.terminal.live.connected && this.typing_is_live()
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "terminal readiness timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    (view, cx, wire, close)
}

/// What is typed once the palette closed reaches the terminal, once and
/// without a tap; nothing typed into the palette does.
pub(super) fn assert_fresh_input(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    forbidden: &str,
) {
    cx.simulate_input("palette-sentinel");
    cx.simulate_input("palette-fifo-fence");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut received = String::new();
    loop {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.poll_terminal(cx);
        });
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.sync_input(None, cx);
        });
        wire.drain_text(&mut received);
        if received.contains("palette-fifo-fence") {
            break;
        }
        let dest = view.read_with(cx, |this, _| {
            let core = &this.input_port.core;
            format!("{:?} at {:?}", core.place(), core.world().dest)
        });
        assert!(
            Instant::now() < deadline,
            "terminal input did not reach FIFO fence: {received:?}, {dest}"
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
