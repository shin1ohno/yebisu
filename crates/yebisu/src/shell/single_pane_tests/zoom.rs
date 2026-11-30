//! Rule: a narrow column with a two-pane tab sends Zoom, once.
use super::support::{connected, measure, ready, show_zoomed, snapshot, zoom_requests};
use gpui::{Context, Entity, IntoElement, ParentElement, Render, TestAppContext, Window, div};

struct Root(Entity<crate::app::Smoke>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.0.clone())
    }
}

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
fn herdr1_zoom_waits_while_input_would_be_discarded(cx: &mut TestAppContext) {
    let peer = connected(cx);
    // run_action would close the palette and cancel a selection: wait.
    let (_, cx) = cx.add_window_view(|_, _| Root(peer.view.clone()));
    cx.update(|window, cx| {
        peer.view.update(cx, |this, cx| {
            measure(this, 400.0);
            this.terminal_focus.focus(window, cx);
            assert!(this.toggle_palette(window, cx).is_ok());
            this.enforce_herdr1(400.0);
            this.actions.palette.retire();
            this.handoff.select_mode = true;
            this.enforce_herdr1(400.0);
            this.handoff.select_mode = false;
            this.terminal.input.mark("かな", None);
            this.enforce_herdr1(400.0);
            // The Hosts sheet over the terminal takes the typing (review S1).
            this.terminal.input.discard();
            this.shell.hosts_sheet.open_list();
            assert!(this.hosts_sheet_modal());
            this.enforce_herdr1(400.0);
            this.shell.hosts_sheet.close();
            // The Shortcuts popover holds the input too (review adf0 SF2).
            this.shell.shortcuts.open = true;
            assert!(this.terminal.input.ready, "the popover is the only blocker");
            this.enforce_herdr1(400.0);
            this.shell.shortcuts.open = false;
        })
    });
    assert!(zoom_requests(&peer).is_empty(), "nothing is sent meanwhile");
    // Keys typed while the surface is still resizing wait in the input queue.
    peer.view.update(cx, |this, _| {
        this.terminal.input.discard();
        this.terminal.input.ready = false;
        this.enforce_herdr1(400.0);
    });
    assert!(zoom_requests(&peer).is_empty(), "held input is not dropped");
    // The first free frame sends it.
    peer.view.update(cx, |this, _| {
        this.terminal.input.discard();
        this.terminal.input.ready = true;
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
