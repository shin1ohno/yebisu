//! The offer in the … menu, and what a tap on it types (issue 288).
use crate::{
    app::Smoke,
    core::resume::Agent,
    core_mock::{Host, paste::Probe},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::time::{Duration, Instant};

#[path = "resume_offer/line_tests.rs"]
mod line;

const ROW: &str = "shell-overflow-item-Resume claude";

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            ready(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "the core did not become ready");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn open_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
}

fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, Host, Probe, &mut VisualTestContext) {
    let (probe, host) = (Probe::default(), Host::default());
    let peer = host.with_paste(false, probe.clone());
    let (backend, _receipts) = peer.unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.setup_input.text = "resume-offer".into();
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, |this| {
        this.terminal.live.connected && this.terminal.input.ready
    });
    (view, host, probe, cx)
}

/// Everything the core's terminals were sent.
fn typed(probe: &Probe) -> String {
    let bytes = probe
        .lock()
        .inputs
        .iter()
        .flat_map(|(_, bytes)| bytes.clone())
        .collect();
    String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"))
}

fn commit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |this, _| {
        let input = this.terminal.input.commit(text);
        this.send_terminal(input.unwrap_or_else(|| panic!("typing refused")));
    });
}

#[gpui::test]
fn issue_288_a_tap_that_would_reach_something_else_types_nothing(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(&pane, Agent::Claude);
        pane
    });
    let accept = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            this.accept_resume_offer();
            assert!(
                this.resume_offer().is_some(),
                "a refused tap spent the offer"
            );
            this.terminal.live.status.clone()
        })
    };
    // The row was drawn for another pane.
    open_menu(&view, cx);
    view.update(cx, |this, _| {
        assert_eq!(this.shell.resume_offer.row, Some(pane.clone()));
        this.shell.resume_offer.row = Some("elsewhere".into());
    });
    assert_eq!(accept(&view, cx), "Not resumed: another pane has the focus");
    open_menu(&view, cx);
    // Half a command waits on the line: Return would run both as one.
    commit(&view, cx, "rm -rf ./");
    wait(&view, cx, |_| typed(&probe).ends_with("./"));
    let half = "Not resumed: clear the terminal's line first";
    assert_eq!(accept(&view, cx), half);
    commit(&view, cx, "\r");
    view.update(cx, |this, _| {
        let at = this.terminal.input.destination.clone();
        let at = at.unwrap_or_else(|| panic!("no destination"));
        this.shell.resume_offer.begun(&at);
    });
    assert_eq!(accept(&view, cx), half, "a paste is on the line too");
    commit(&view, cx, "\r");
    view.update(cx, |this, _| {
        this.terminal.input.hold_until_tap("Rename closed")
    });
    assert_eq!(accept(&view, cx), "Not resumed: tap the terminal first");
    view.update(cx, |this, _| this.terminal.input.fresh_gesture());
    wait(&view, cx, |_| typed(&probe).ends_with("\r\r"));
    assert_eq!(typed(&probe), "rm -rf ./\r\r");
    // The peer only echoes: this is the shell's answer to the Returns.
    line::prints((&view, &host, &pane), cx, "\r\n$ ", "$ ");
    // Nothing is in the way now.
    view.update(cx, |this, _| {
        this.accept_resume_offer();
        this.accept_resume_offer();
    });
    wait(&view, cx, |_| typed(&probe).ends_with("continue\r"));
    assert_eq!(typed(&probe), "rm -rf ./\r\rclaude --continue\r");
}

#[gpui::test]
fn issue_288_the_offer_types_the_command_once_and_only_when_tapped(cx: &mut TestAppContext) {
    let (view, _host, probe, cx) = window(cx);
    open_menu(&view, cx);
    assert!(cx.debug_bounds(ROW).is_none(), "no offer, no row");
    let pane = view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(&pane, Agent::Claude);
        core.resume_offers().publish("elsewhere", Agent::Codex);
        pane
    });
    wait(&view, cx, |this| this.terminal.input.ready);
    view.read_with(cx, |this, _| {
        assert_eq!(this.resume_offer(), Some((pane, Agent::Claude)));
        assert_eq!(
            this.notifications.visible_status_at(Instant::now()),
            "claude ended when the host restarted · Resume is in the … menu"
        );
    });
    open_menu(&view, cx);
    let row = cx
        .debug_bounds(ROW)
        .unwrap_or_else(|| panic!("no Resume row"));
    assert!(probe.lock().inputs.is_empty(), "typed without a tap");
    cx.simulate_click(row.center(), Modifiers::none());
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    assert_eq!(typed(&probe), "claude --continue\r");
    open_menu(&view, cx);
    assert!(cx.debug_bounds(ROW).is_none(), "the offer was not spent");
    view.update(cx, |this, _| this.accept_resume_offer());
    wait(&view, cx, |this| this.terminal.input.ready);
    assert_eq!(typed(&probe), "claude --continue\r", "typed twice");
}
