//! App Store review 14501267525 (a rival): two devices share a terminal, and
//! coming back to one leaves the other's size.
use crate::{
    app::Smoke,
    core::{
        Session,
        status::{PollPlan, StatusSource},
    },
    core_mock::Host,
    terminal_input::destination,
};
use gpui::{AppLifecyclePhase, Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::{ClientMouseKind, ClientMousePosition, ClientPaneInputEvent};
use std::time::{Duration, Instant};

/// The size the Mac gives the terminal.
const MAC: (u16, u16) = (200, 60);

struct Ipad<'a> {
    host: Host,
    view: Entity<Smoke>,
    cx: &'a mut VisualTestContext,
    terminal: String,
    /// The size the iPad's window asks for.
    ours: (u16, u16),
}

impl<'a> Ipad<'a> {
    /// A drawn Herdr 2 terminal whose session lists as the application does,
    /// only more often.
    fn new(cx: &'a mut TestAppContext) -> Self {
        let host = Host::default();
        let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(size(px(1376.), px(1032.)));
        view.update(cx, |this, cx| {
            this.select_host("reclaim");
            this.terminal.reconnect.begin("reclaim".into());
            let generation = this.terminal.link.reset_for_core();
            this.terminal.core_mode = true;
            this.terminal.open = true;
            this.terminal.core = Some(
                Session::start_with(
                    "reclaim".into(),
                    generation,
                    this.terminal.link.inbox.clone(),
                    move || Ok(backend),
                    None,
                    crate::shell::single_pane::Mailbox::detached(),
                    PollPlan {
                        source: StatusSource::Core,
                        period: Duration::from_millis(10),
                    },
                )
                .unwrap_or_else(|e| panic!("start: {e}")),
            );
            cx.notify();
        });
        let mut ipad = Self {
            host,
            view,
            cx,
            terminal: String::new(),
            ours: (0, 0),
        };
        ipad.until("the first frame", |ipad| {
            let asked = ipad.view.read_with(ipad.cx, |this, _| this.terminal.size);
            let shown = ipad.view.read_with(ipad.cx, |this, _| {
                let surface = this.terminal.live.surface.as_ref()?;
                Some(surface.panes.first()?.pane_id.clone())
            });
            ipad.terminal = shown.unwrap_or_default();
            ipad.ours = asked.map_or((0, 0), |s| (s.surface_size.cols, s.surface_size.rows));
            ipad.ours.0 > 80 && ipad.size() == ipad.ours
        });
        ipad.lists(5);
        ipad.host.sizes().clear();
        ipad
    }

    /// The size the core lists for the terminal.
    fn size(&self) -> (u16, u16) {
        self.host.sizes().of(&self.terminal)
    }

    fn turn(&mut self) {
        self.cx.run_until_parked();
        self.view.update(self.cx, |this, cx| this.poll_terminal(cx));
        self.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(3));
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}");
            self.turn();
        }
    }

    /// Waits until the core has listed `count` times more.
    fn lists(&mut self, count: u64) {
        let listed = |ipad: &mut Self| {
            ipad.view.read_with(ipad.cx, |this, _| {
                let core = this.terminal.core.as_ref();
                core.map_or(0, |core| core.statuses_mailbox().sizes().0)
            })
        };
        let end = listed(self) + count;
        self.until("the core lists", |ipad| listed(ipad) >= end);
    }

    fn mac_resizes(&mut self) {
        self.host.sizes().set(&self.terminal, MAC);
        self.lists(3);
    }

    fn lifecycle(&mut self, phase: AppLifecyclePhase) {
        self.view
            .update(self.cx, |this, cx| this.lifecycle(phase, cx));
        self.turn();
    }

    fn types(&mut self, text: &str) {
        self.view.update(self.cx, |this, _| {
            let terminal = &this.terminal;
            let target = destination(&terminal.live, terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"));
            let event = ClientPaneInputEvent::TextCommit(text.into());
            let core = terminal.core.as_ref().unwrap_or_else(|| panic!("core"));
            core.send(crate::core::Command::Input(target, event))
                .unwrap_or_else(|e| panic!("type: {e}"));
        });
    }

    /// What the pointer does over the terminal.
    fn points(&mut self, kind: ClientMouseKind) {
        let pane = self.terminal.clone();
        self.view.update(self.cx, |this, _| {
            let terminal = &this.terminal;
            let destination = destination(&terminal.live, terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"));
            let event = ClientPaneInputEvent::Mouse {
                kind,
                position: ClientMousePosition::Cell { column: 0, row: 0 },
                geometry: None,
                modifiers: 0,
                lines: 1,
            };
            let command = crate::core::Command::Wheel {
                destination,
                pane,
                event,
            };
            let core = terminal.core.as_ref().unwrap_or_else(|| panic!("core"));
            core.send(command).unwrap_or_else(|e| panic!("wheel: {e}"));
        });
    }

    /// The sizes asked back since the last call: the tab is attached anew with
    /// the iPad's size, which is then sent once more, as after every attach.
    fn asked(&mut self) -> Vec<(u16, u16)> {
        let sent = self.host.sizes().sent(&self.terminal);
        self.host.sizes().clear();
        let (attached, after): (Vec<_>, Vec<_>) = sent.into_iter().partition(|sent| sent.attach);
        assert!(after.iter().all(|sent| sent.size == self.ours), "{after:?}");
        attached.iter().map(|sent| sent.size).collect()
    }
}

#[gpui::test]
fn review_14501267525_a_return_takes_the_size_back_from_the_mac(cx: &mut TestAppContext) {
    let mut ipad = Ipad::new(cx);
    let ours = ipad.ours;
    ipad.lifecycle(AppLifecyclePhase::Inactive);
    ipad.mac_resizes();
    assert_eq!(ipad.asked(), [], "another app is in front");
    ipad.lifecycle(AppLifecyclePhase::Active);
    ipad.until("the terminal keeps the Mac's size", |ipad| {
        ipad.size() == ours
    });
    ipad.lists(5);
    assert_eq!(ipad.asked(), [ours], "asked for once");

    // Nobody touched it: the return asks for nothing.
    ipad.lifecycle(AppLifecyclePhase::Inactive);
    ipad.lists(3);
    ipad.lifecycle(AppLifecyclePhase::Active);
    ipad.lists(5);
    assert_eq!(ipad.asked(), []);
}

/// Side by side both windows are in front: the device in use decides.
#[gpui::test]
fn review_14501267525_typing_takes_the_size_back_and_looking_does_not(cx: &mut TestAppContext) {
    let mut ipad = Ipad::new(cx);
    let ours = ipad.ours;
    ipad.mac_resizes();
    ipad.view.update(ipad.cx, |_, cx| cx.notify());
    ipad.lists(5);
    assert_eq!(ipad.asked(), [], "the Mac is in use");
    ipad.types("a");
    ipad.until("typing keeps the Mac's size", |ipad| ipad.size() == ours);
    ipad.lists(3);
    assert_eq!(ipad.asked(), [ours], "asked for once");
    // And in turns, as often as the Mac takes it.
    ipad.mac_resizes();
    ipad.types("d");
    ipad.until("the second time", |ipad| ipad.size() == ours);
    for text in ["e", "f", "g"] {
        ipad.types(text);
        ipad.lists(2);
    }
    assert_eq!(ipad.asked(), [ours]);
}

/// A core that keeps the other client's size is not asked with every key.
#[gpui::test]
fn a_size_the_core_does_not_give_back_is_asked_for_once(cx: &mut TestAppContext) {
    let mut ipad = Ipad::new(cx);
    let ours = ipad.ours;
    ipad.host.sizes().keep();
    ipad.mac_resizes();
    for text in ["a", "b", "c", "d"] {
        ipad.types(text);
        ipad.lists(3);
    }
    assert_eq!(ipad.asked(), [ours]);
    // A return is worth one more try.
    ipad.lifecycle(AppLifecyclePhase::Inactive);
    ipad.lifecycle(AppLifecyclePhase::Active);
    ipad.lists(5);
    assert_eq!(ipad.asked(), [ours]);
}

/// A turn of the wheel is a use of the terminal here, as a key is; a pointer
/// that only passes over it is none.
#[gpui::test]
fn review_14501267525_scrolling_takes_the_size_back_too(cx: &mut TestAppContext) {
    let mut ipad = Ipad::new(cx);
    let ours = ipad.ours;
    ipad.mac_resizes();
    ipad.points(ClientMouseKind::Moved);
    ipad.lists(5);
    assert_eq!(ipad.asked(), [], "the pointer passed over it");
    ipad.points(ClientMouseKind::ScrollUp);
    ipad.until("the wheel keeps the Mac's size", |ipad| ipad.size() == ours);
}
