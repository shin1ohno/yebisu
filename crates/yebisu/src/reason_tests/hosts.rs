//! What a host refuses, and a host of another version: said by itself, for
//! the host on the screen only (device check R5, steps 3 and 4).
use super::{drawn, shows};
use crate::{
    app::Smoke,
    core::Command as CoreCommand,
    terminal_links::tests::{
        changes_peer::{Options, Peer},
        changes_scene::{Change, Scene, install, ready, revision, settle, shown_revision, wait},
        tap::finger,
        touch::{activate, centre},
    },
};
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext, point, px, size};
use sheprd_client::protocol::ClientMessage;

pub(super) const MARK: &str = "shell-status-detail-mark";
pub(super) const PANEL: &str = "shell-status-detail";
const DENIED: &str = r#"Navigation rejected: {"code":"denied","message":"the pane is busy"}"#;

fn denied() -> serde_json::Value {
    serde_json::json!({"code": "denied", "message": "the pane is busy"})
}

pub(super) fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    activate(&view, cx);
    (view, cx)
}

pub(super) fn options() -> Options {
    Options {
        resizes: true,
        panes: true,
        ..Options::default()
    }
}

pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = centre(cx, selector);
    finger(cx, at);
}

pub(super) fn tap_terminal(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
    finger(cx, grid.center());
}

fn type_text(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |this, window, cx| {
        this.replace_text_in_range(None, text, window, cx);
    });
}

/// The pane each input named, in the order the host received them.
fn input(peer: &Peer) -> Vec<String> {
    peer.wire
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::ClientShellPaneInput { pane_id, .. } => Some(pane_id),
            _ => None,
        })
        .collect()
}

/// dc-r5r6/r5-3.4 on Herdr 1: nothing is touched between the host's answer
/// and the reason, the host's next output does not wipe it, and the next tap
/// ends it and types in the pane that kept the focus.
#[gpui::test]
fn a_rejected_move_says_why_by_itself(cx: &mut TestAppContext) {
    const ITEM: &str = "dc-r5r6/r5-3.4 Herdr 1";
    let (view, cx) = window(cx);
    let peer = install(&view, cx, "a", options());
    peer.refuse_moves(denied());
    assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: a reason before");
    tap(cx, "shell-tab-body-1");
    wait(&view, cx, "the host did not answer", |this| {
        this.terminal.live.failed_request.is_some() && this.terminal.navigating.is_none()
    });
    assert_eq!(drawn(&view, cx, DENIED), Ok(()), "{ITEM}");

    let before = revision(&view, cx);
    peer.print();
    wait(&view, cx, "no output", |this| {
        shown_revision(this) != before
    });
    assert_eq!(drawn(&view, cx, DENIED), Ok(()), "{ITEM}: after output");

    settle(&view, cx);
    assert_eq!(input(&peer), Vec::<String>::new(), "{ITEM}: typed before");
    tap_terminal(&view, cx);
    for part in [PANEL, MARK] {
        assert!(
            cx.debug_bounds(part).is_none(),
            "{ITEM}: {part} after a tap"
        );
    }
    type_text(&view, cx, "x");
    let mut got = Vec::new();
    for _ in 0..1000 {
        settle(&view, cx);
        got.extend(input(&peer));
        if !got.is_empty() {
            break;
        }
    }
    assert_eq!(got, ["w1:p1"], "{ITEM}: the fresh gesture");
}

/// The same on Herdr 2, where a host refuses an act on a pane: its next state
/// carries the answer and then hides it no more.
#[gpui::test]
fn what_herdr2_refuses_is_said_by_itself(cx: &mut TestAppContext) {
    const ITEM: &str = "dc-r5r6/r5-3.4 Herdr 2";
    let (view, cx) = window(cx);
    let (host, _wire) = Scene::core(&view, cx, Change::Pane);
    host.runs().refuse(
        "terminal.kill",
        serde_json::json!({"code": -32000, "message": "still busy"}),
    );
    view.update(cx, |this, _| {
        let tab = this.core_tabs().into_iter().find(|tab| tab.active);
        let pane = tab.unwrap_or_else(|| panic!("no tab")).panes[1].clone();
        this.core_command(CoreCommand::ClosePane(pane));
    });
    wait(
        &view,
        cx,
        "dc-r5r6/r5-3.4 Herdr 2: no reason came",
        |this| this.terminal.reason().is_some(),
    );
    let said = view.read_with(cx, |this, _| this.terminal_status());
    assert!(
        said.contains("Could not close Herdr 2 pane"),
        "{ITEM}: {said}"
    );
    assert!(said.contains("still busy"), "{ITEM}: {said}");
    assert_eq!(drawn(&view, cx, &said), Ok(()), "{ITEM}");

    let before = revision(&view, cx);
    let first = view.read_with(cx, |this, _| this.core_tabs()[0].panes[0].clone());
    for id in host.history().connections() {
        host.history().deliver_to(id, &first, "one more line\r\n");
    }
    wait(&view, cx, "no output", |this| {
        shown_revision(this) != before
    });
    assert_eq!(drawn(&view, cx, &said), Ok(()), "{ITEM}: after output");
    tap_terminal(&view, cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: after a tap");
}

/// A refusal that comes once its host is not on the screen any more waits
/// there: the other host names it nowhere.
#[gpui::test]
fn a_reason_is_drawn_for_the_host_it_is_about(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _b = install(&view, cx, "b", options());
    let a = install(&view, cx, "a", options());
    a.refuse_moves(denied());
    tap(cx, "shell-tab-body-1");
    tap(cx, "sidebar-space-b-w1");
    wait(&view, cx, "host a did not answer", |this| {
        let hidden = this.board.hidden.get("a");
        hidden.is_some_and(|view| view.live.failed_request.is_some()) && ready(this)
    });
    for part in [PANEL, MARK] {
        assert!(cx.debug_bounds(part).is_none(), "{part} on host b");
    }
    tap(cx, "sidebar-space-a-w1");
    wait(&view, cx, "host a is not shown", |this| {
        this.terminal.reconnect.target == "a" && ready(this)
    });
    assert_eq!(drawn(&view, cx, DENIED), Ok(()));
}

/// dc-r5r6/r5-4.4: the row of a hidden host has the fixed words only; the
/// exact reason is drawn with the host, each time it comes on the screen.
#[gpui::test]
fn a_version_that_does_not_fit_is_said_once_its_host_is_shown(cx: &mut TestAppContext) {
    const ITEM: &str = "dc-r5r6/r5-4.4";
    let (view, cx) = window(cx);
    let _a = install(&view, cx, "a", options());
    let (client, _b) = Peer::connect(Options {
        version: "0.1.0",
        ..options()
    });
    view.update(cx, |this, _| {
        this.select_host("b");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.select_host("a");
    });
    wait(&view, cx, "host b has no stop reason", |this| {
        let hidden = this.board.hidden.get("b");
        hidden.is_some_and(|view| view.live.version_mismatch.get().is_some()) && ready(this)
    });
    settle(&view, cx);
    let exact = view.read_with(cx, |this, _| {
        let reason = this.board.hidden["b"].live.version_mismatch.get();
        format!(
            "Version mismatch: {:?}",
            reason.unwrap_or_else(|| panic!("reason"))
        )
    });
    assert!(exact.contains("0.1.0"), "{ITEM}: {exact}");
    for part in [PANEL, MARK] {
        assert!(cx.debug_bounds(part).is_none(), "{ITEM}: {part} on host a");
    }
    let short = shows(cx, "sidebar-host-b-SSH · Herdr 1 · Version mismatch");
    assert!(short, "{ITEM}: the row of host b says something else");

    // A tap on the row also dials, and the dial is refused; the way through the
    // keyboard or the board only shows the host.
    for round in ["tapped", "shown"] {
        if round == "tapped" {
            tap(cx, "sidebar-host-b");
        } else {
            view.update(cx, |this, cx| {
                this.select_host("b");
                cx.notify();
            });
        }
        wait(&view, cx, "host b is not shown", |this| {
            this.terminal.reconnect.target == "b"
        });
        assert_eq!(drawn(&view, cx, &exact), Ok(()), "{ITEM}: {round}");
        // Read; the mark keeps it for as long as it is so.
        let line = centre(cx, "shell-status-line");
        finger(cx, point(line.x, px(300.)));
        assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: {round}, a tap");
        assert!(cx.debug_bounds(MARK).is_some(), "{ITEM}: {round}, no mark");
        // Nothing is dialed, and the reason says why once more.
        tap(cx, "shell-status-reconnect");
        let again = drawn(&view, cx, &exact);
        assert_eq!(again, Ok(()), "{ITEM}: {round}, Reconnect");
        tap(cx, "sidebar-space-a-w1");
        wait(&view, cx, "host a is not shown", |this| {
            this.terminal.reconnect.target == "a" && ready(this)
        });
        assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: {round}, host a");
    }
}

/// A long reason wraps inside the window, above the bar, also in the
/// narrowest one; under a sheet it waits until the sheet is closed.
#[gpui::test]
fn a_reason_fits_every_window_and_waits_under_a_sheet(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = install(&view, cx, "a", options());
    let long = format!("Navigation rejected: {}", "word\n".repeat(100));
    for (wide, high) in [(1200., 1000.), (744., 1133.), (340., 700.)] {
        cx.simulate_resize(size(px(wide), px(high)));
        settle(&view, cx);
        view.update(cx, |this, cx| {
            this.terminal.refuse(&long);
            cx.notify();
        });
        cx.run_until_parked();
        let panel = cx
            .debug_bounds(PANEL)
            .unwrap_or_else(|| panic!("{wide}: not drawn"));
        let line = cx
            .debug_bounds("shell-status-line")
            .unwrap_or_else(|| panic!("{wide}: no line"));
        assert!(
            panel.left() >= px(0.) && panel.right() <= px(wide),
            "{wide}: {panel:?}"
        );
        assert!(panel.top() >= px(high / 2.), "{wide}: {panel:?}");
        assert!(panel.bottom() <= line.top(), "{wide}: {panel:?} {line:?}");
        view.update_in(cx, |this, window, cx| {
            this.terminal.end_reason();
            this.begin_settings_modal(window, cx);
            this.terminal.refuse("under the sheet");
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(PANEL).is_none(), "{wide}: over a sheet");
        view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
        cx.run_until_parked();
        assert_eq!(drawn(&view, cx, "under the sheet"), Ok(()), "{wide}");
    }
}
