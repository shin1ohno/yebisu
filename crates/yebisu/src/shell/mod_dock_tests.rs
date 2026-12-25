//! R4: the frame draws the adopted scene at L0's M2 rectangle, adopts off
//! the UI thread, and routes a tap there back as an event target. What a
//! refusal, a lock and the terminal beside it do is in `mod_dock_tests/`.
use crate::{
    app::Smoke,
    layout::{M2_RANGE, ModSlot, Rect},
    mock_peer,
    mod_view::{EventKind, Fixture},
};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px, size};
use sheprd_client::{Client, protocol::ClientMessage};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[path = "mod_dock_tests/gallery.rs"]
mod gallery;
#[path = "mod_dock_tests/input.rs"]
mod input;
#[path = "mod_dock_tests/key_order.rs"]
mod key_order;
#[path = "mod_dock_tests/loading.rs"]
mod loading;
#[path = "mod_dock_tests/look.rs"]
mod look;
#[path = "mod_dock_tests/panels.rs"]
mod panels;
#[path = "mod_dock_tests/refusal.rs"]
mod refusal;
#[path = "mod_dock_tests/reports.rs"]
mod reports;
#[path = "mod_dock_tests/spaces.rs"]
mod spaces;
#[path = "mod_dock_tests/text.rs"]
mod text;

/// A Herdr 1 terminal on the private peer, drawn in the frame at 1376x1032.
fn terminal(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let peer = mock_peer::connect_quiet();
    let (view, _receipts, cx) = terminal_on(peer, cx);
    (view, cx)
}

/// The same on a peer that answers sizes, with what it receives.
fn recorded_terminal(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    Receiver<ClientMessage>,
    &mut VisualTestContext,
) {
    terminal_on(mock_peer::connect_recorded(1), cx)
}

fn terminal_on(
    peer: crate::Result<(Client, Receiver<ClientMessage>)>,
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    Receiver<ClientMessage>,
    &mut VisualTestContext,
) {
    let (client, receipts) = peer.unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, _| this.select_host("mod-dock"));
    connect(&view, client, cx);
    (view, receipts, cx)
}

/// Installs `client` as the terminal's link and waits for its first frame.
fn connect(view: &Entity<Smoke>, client: Client, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some() && !this.row_tabs().is_empty()
    }) {
        assert!(
            Instant::now() < deadline,
            "private peer did not become ready"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

fn redraw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn m2(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Rect> {
    cx.update(|window, cx| view.update(cx, |this, _| this.frame_layout(window).m2))
}

fn as_bounds(rect: Rect) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(rect.x), px(rect.y)),
        size: size(px(rect.width), px(rect.height)),
    }
}

#[gpui::test]
fn r4_the_scene_fills_l0s_m2_rectangle(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    assert_eq!(m2(&view, cx), None);
    assert!(cx.debug_bounds("shell-mod-dock").is_none());
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    let rect = m2(&view, cx).unwrap_or_else(|| panic!("M2 withdrawn at 1376 pt"));
    assert_eq!(rect.width, M2_RANGE.default);
    let expected = as_bounds(rect);
    assert_eq!(cx.debug_bounds("shell-mod-dock"), Some(expected));
    assert_eq!(cx.debug_bounds("mod-slot"), Some(expected));
    assert_eq!(cx.debug_bounds("mod-node-0"), Some(expected));
    let plus = cx
        .debug_bounds("mod-node-3")
        .unwrap_or_else(|| panic!("+1 not painted"));
    assert!(expected.contains(&plus.origin));
    cx.simulate_click(plus.center(), Modifiers::none());
    cx.run_until_parked();
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let routed: Vec<_> = events.iter().map(|e| (e.target, e.kind)).collect();
    assert_eq!(routed, [(3, EventKind::Click)]);
}

#[gpui::test]
fn r4_a_fixture_is_adopted_off_the_ui_thread_and_requests_m2(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| this.load_mod_fixture("form".into(), cx));
    cx.run_until_parked();
    let (region, drawn) = view.update(cx, |this, _| {
        (
            this.shell.fit.mod_regions.m2,
            this.shell.mod_view.scene.is_some(),
        )
    });
    assert_eq!(region, ModSlot::Wants(M2_RANGE.default));
    assert!(drawn);
    redraw(&view, cx);
    assert!(cx.debug_bounds("mod-node-2").is_some());
}

#[gpui::test]
fn r8_a_dropped_line_dims_m2_and_stops_its_input(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    view.update(cx, |this, _| {
        // The status bar hands the line state to the clock on every draw.
        this.terminal.live.connected = false;
        this.shell.fit.disconnect.observe(false, Instant::now());
    });
    redraw(&view, cx);
    assert!(view.update(cx, |this, _| this.shell.mod_view.faded));
    let plus = cx
        .debug_bounds("mod-node-3")
        .unwrap_or_else(|| panic!("+1 not painted while dimmed"));
    cx.simulate_click(plus.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        view.update(cx, |this, _| this.shell.mod_view.events.len()),
        0
    );
}

/// The border colours of the drawn panes, left to right.
fn borders(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<gpui::Hsla> {
    redraw(view, cx);
    let outlines = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_deref();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        let panes = this.terminal.geometry.framed_panes(surface);
        panes.iter().map(|pane| pane.outline).collect::<Vec<_>>()
    });
    assert_eq!(outlines.len(), 2, "a split is drawn");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let snap = |at: gpui::Point<Pixels>| at.map(|v| window.pixel_snap(v).scale(scale));
        let quads = window.painted_quads();
        let border = |outline: Bounds<Pixels>| {
            let at = Bounds::from_corners(snap(outline.origin), snap(outline.bottom_right()));
            let quad = quads.iter().find(|quad| quad.bounds == at);
            quad.unwrap_or_else(|| panic!("no border at {outline:?}"))
                .border_color
        };
        outlines.into_iter().map(border).collect()
    })
}

/// The border of the pane typing goes to, and of any other.
fn edges() -> [gpui::Hsla; 2] {
    [0x88c0d0, 0x4c566a].map(|color| gpui::rgb(color).into())
}

/// Two panes side by side, the first focused.
fn split(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, _| {
        let shown = this.terminal.live.surface.as_deref();
        let mut surface = shown.cloned().unwrap_or_else(|| panic!("surface"));
        let frame = &surface.frame;
        surface.panes = mock_peer::split::panes(frame.width, frame.height, [false, false], false);
        let surface = std::sync::Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
    });
}

/// herdr-app #362: the accent border says where typing goes, so no pane has
/// it while a mod or a sheet has the keyboard; it comes back with it.
#[gpui::test]
fn issue_362_no_pane_has_the_focus_border_while_a_mod_has_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let [accent, slate] = edges();
    view.update(cx, |this, _| this.install_mod_scene(Fixture::Form.adopt()));
    split(&view, cx);
    assert_eq!(borders(&view, cx), [accent, slate], "typing goes to pane 1");
    let field = cx
        .debug_bounds("mod-node-2")
        .unwrap_or_else(|| panic!("the form's field is not painted"));
    cx.simulate_click(field.center(), Modifiers::none());
    assert_eq!(borders(&view, cx), [slate, slate], "the mod has the keys");
    let pane = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_deref();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        this.terminal.geometry.framed_panes(surface)[0]
            .body
            .center()
    });
    cx.simulate_click(pane, Modifiers::none());
    assert_eq!(borders(&view, cx), [accent, slate], "back in pane 1");
    // The search panel's own field takes the keys without the window focus.
    let fake = crate::shell::search::tests::install_fake(&view, cx);
    let anchor = as_bounds(m2(&view, cx).unwrap_or_else(|| panic!("M2")));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.open_sidebar_search(anchor, window, cx));
    });
    assert_eq!(
        borders(&view, cx),
        [slate, slate],
        "the search has the keys"
    );
    let reason = crate::shell::search::DismissReason::Cancel;
    let restored = crate::shell::search::Restored::Text;
    crate::shell::search::tests::close(&fake, cx, reason, restored);
    assert_eq!(borders(&view, cx), [accent, slate], "the search closed");
    view.update(cx, |this, cx| assert!(this.open_hosts(cx)));
    assert_eq!(borders(&view, cx), [slate, slate], "Hosts has the keys");
}

/// A view of 1,801 nodes is decoded once, after the call that asked for
/// it, and never again to draw it.
#[gpui::test]
fn issue_1024_a_large_mod_view_is_decoded_once_and_off_the_ui_thread(cx: &mut TestAppContext) {
    let decoded = || crate::mod_view::DECODED.with(std::cell::Cell::get);
    let (view, cx) = terminal(cx);
    let before = decoded();
    view.update(cx, |this, cx| {
        this.load_mod_fixture("large".into(), cx);
        assert!(this.shell.mod_view.scene.is_none());
        assert_eq!(decoded(), before, "the UI thread decoded the view");
    });
    cx.run_until_parked();
    let nodes = view.read_with(cx, |this, _| {
        let state = &this.shell.mod_view;
        assert_eq!(state.error, None);
        state.scene.as_ref().map_or(0, |scene| scene.nodes.len())
    });
    assert_eq!(nodes, 1 + 600 * 3);
    let frames = view.read_with(cx, |this, _| this.find_handoff.frames);
    for _ in 0..10 {
        redraw(&view, cx);
    }
    let drawn = view.read_with(cx, |this, _| this.find_handoff.frames) - frames;
    assert!(drawn >= 10, "only {drawn} redraws");
    assert!(cx.debug_bounds("mod-node-1").is_some(), "the view is drawn");
    assert_eq!(decoded(), before + 1);
}

/// herdr-app #362: Find, a rename and the command palette take the keyboard
/// too; each gives the border back when it closes.
#[gpui::test]
fn issue_362_no_pane_has_the_focus_border_while_a_field_has_the_keyboard(cx: &mut TestAppContext) {
    use crate::shell::rename::{FieldDismiss, FieldRestored, RenameAnchor, tests as rename};
    let (view, cx) = terminal(cx);
    let fake = rename::install_fake(&view, cx);
    let [accent, slate] = edges();
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    split(&view, cx);
    // This peer has no copy search; Find opens only on a host that has.
    view.update(cx, |this, _| {
        let search = String::from("pane.copy_search");
        this.terminal.live.methods.push(search.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.methods.push(search),
            Err(_) => panic!("inbox"),
        }
    });
    assert_eq!(borders(&view, cx), [accent, slate], "typing goes to pane 1");
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_find(window, cx)));
    assert!(view.read_with(cx, |this, _| this.find.is_some()), "Find");
    assert_eq!(borders(&view, cx), [slate, slate], "Find has the keys");
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_find(window, cx)));
    assert_eq!(borders(&view, cx), [accent, slate], "Find closed");
    // The rename field is native: the window focus stays on the terminal.
    rename::opened(
        &view,
        &fake,
        cx,
        rename::space("w1"),
        RenameAnchor::SpaceRow,
    );
    assert_eq!(
        borders(&view, cx),
        [slate, slate],
        "the rename has the keys"
    );
    rename::close(&fake, cx, FieldDismiss::Escape, FieldRestored::Text);
    assert_eq!(borders(&view, cx), [accent, slate], "the rename closed");
    // The palette acts on the focused pane, which stays marked (#1351).
    for open in [true, false] {
        cx.update(|window, cx| {
            let toggled = view.update(cx, |this, cx| this.toggle_palette(window, cx));
            assert!(toggled.is_ok(), "{toggled:?}");
        });
        let now = view.read_with(cx, |this, _| this.actions.palette.is_open());
        assert_eq!(now, open);
        assert_eq!(borders(&view, cx), [accent, slate], "palette open: {open}");
    }
}
