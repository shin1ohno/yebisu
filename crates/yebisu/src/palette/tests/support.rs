use crate::app::Smoke;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

pub(crate) enum Wire {
    Legacy(Receiver<ClientMessage>),
    Core(Receiver<(u32, Vec<u8>)>),
}

impl Wire {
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
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = if core {
        let Ok((backend, wire)) = crate::core_mock::recorded(false) else {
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
    (view, cx, wire)
}
