//! Rule: a narrow column with a two-pane tab sends Zoom, once.
use super::support::{connected, measure, ready, show_zoomed, snapshot, zoom_requests};
use gpui::TestAppContext;

#[gpui::test]
fn herdr1_narrow_column_requests_zoom_once(cx: &mut TestAppContext) {
    // On the real screen path: the first narrow frame sends one pane.zoom
    // for the focused pane; later frames, also after the host answered and
    // before its snapshot shows the zoom, send nothing more.
    let peer = connected(cx);
    peer.view.update(cx, |this, _| {
        measure(this, 400.0);
        this.enforce_herdr1(400.0);
        this.enforce_herdr1(400.0);
    });
    ready(&peer.view, cx);
    // The host answered, but the snapshot in hand does not show the zoom yet.
    peer.view.update(cx, |this, _| {
        show_zoomed(this, false);
        this.enforce_herdr1(400.0);
    });
    let sent = zoom_requests(&peer);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["params"]["pane_id"], "w1:p1");
    assert_eq!(sent[0]["params"]["mode"], "toggle");
}

#[gpui::test]
fn herdr1_zoom_waits_for_surfaces_selections_and_compositions(cx: &mut TestAppContext) {
    let peer = connected(cx);
    // Drive the zoom policy without a concurrent root paint.
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        peer.view.update(cx, |this, cx| {
            measure(this, 400.0);
            this.input_port.focus.focus(window, cx);
            assert!(this.toggle_palette(window, cx).is_ok());
            this.enforce_herdr1(400.0);
            this.close_palette(window, cx);
            this.handoff.select_mode = true;
            this.enforce_herdr1(400.0);
            this.handoff.select_mode = false;
            this.compose("かな", cx);
            this.enforce_herdr1(400.0);
            // The Hosts sheet over the terminal takes the typing (review S1).
            this.compose("", cx);
            this.shell.hosts_sheet.open_list();
            assert!(this.hosts_sheet_modal());
            this.enforce_herdr1(400.0);
            this.shell.hosts_sheet.close();
        })
    });
    assert!(zoom_requests(&peer).is_empty(), "nothing is sent meanwhile");
    // The surface is still resizing.
    peer.view.update(cx, |this, _| {
        let mut other = sheprd_client::ConnectOptions::default();
        other.surface_size.cols += 1;
        this.terminal.size = Some(other);
        assert!(!this.terminal.at_size());
        this.enforce_herdr1(400.0);
    });
    assert!(zoom_requests(&peer).is_empty(), "sent during a resize");
    // The reader applies a publication. What nobody asked for is not kept:
    // it would stand in the way of what the person does next.
    peer.view.update(cx, |this, _| {
        this.terminal.size = None;
        let inbox = this.terminal.link.inbox.clone();
        let _reader = inbox.lock().unwrap_or_else(|e| panic!("reader: {e}"));
        this.enforce_herdr1(400.0);
        assert!(!this.request_waits());
    });
    // The first free frame sends it.
    peer.view.update(cx, |this, _| {
        this.terminal.size = None;
        this.enforce_herdr1(400.0);
    });
    assert_eq!(zoom_requests(&peer).len(), 1);
}

#[gpui::test]
fn herdr1_frames_and_gutters_force_single_pane_at_611_points(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view.update(cx, |this, _| {
        measure(this, 611.0);
        this.terminal.geometry.cell_width = 8.0;
        this.terminal.geometry.cell_height = 17.0;
        this.enforce_herdr1(611.0);
    });
    let sent = zoom_requests(&peer);
    assert_eq!(sent.len(), 1, "611 pt must zoom a two-pane tab");
    assert_eq!(sent[0]["params"]["pane_id"], "w1:p1");
    ready(&peer.view, cx);

    peer.view.update(cx, |this, _| {
        show_zoomed(this, true);
        this.enforce_herdr1(611.0);
    });
    assert!(
        zoom_requests(&peer).is_empty(),
        "keep the zoom while narrow"
    );

    peer.view.update(cx, |this, _| {
        measure(this, 700.0);
        this.enforce_herdr1(700.0);
    });
    assert_eq!(
        zoom_requests(&peer).len(),
        1,
        "release the automatic zoom when both fit"
    );
}

#[gpui::test]
fn herdr1_uses_two_pane_budget_while_split_geometry_is_missing(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view.update(cx, |this, _| {
        // After a split, the peer can report three panes in tab metadata
        // before providing rectangles that describe how they are arranged.
        this.terminal.live.snapshot = Some(std::sync::Arc::new(snapshot(3, false)));
        assert!(
            this.terminal
                .coherent_frame()
                .is_some_and(|(_, surface)| surface.panes.is_empty())
        );
        measure(this, 959.0);
        this.terminal.geometry.cell_width = 8.4;
        this.terminal.geometry.cell_height = 20.0;
        this.enforce_herdr1(959.0);
    });
    assert!(
        zoom_requests(&peer).is_empty(),
        "no zoom without evidence of a narrow split"
    );
}
