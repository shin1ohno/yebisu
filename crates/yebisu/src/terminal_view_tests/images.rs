//! Images of a terminal whose frame went away (herdr-app #22): nothing paints
//! them again, so the paint without a frame has to release them.
use super::*;
use crate::terminal_painter::{picture, placed};

#[gpui::test]
fn issue_22_a_terminal_without_a_frame_keeps_no_picture(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    let view = cx.new(Smoke::new);
    let (client, _receipts) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    install(&view, cx, client);
    let asset = picture(1, 8, 8);
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let surface = live.surface.as_mut().unwrap_or_else(|| panic!("no frame"));
        let surface = Arc::make_mut(surface);
        surface.panes.clear();
        surface.graphics.placements = vec![placed(&asset, 1, 1)];
        live.surface_images = Arc::new([asset].into_iter().collect());
    });
    draw_terminal(&view, cx);
    cx.run_until_parked();
    draw_terminal(&view, cx);
    let kept = view.read_with(cx, |this, _| this.terminal.painter.kept_textures());
    assert_eq!(kept.len(), 1, "the picture is drawn");
    let resident =
        |cx: &mut VisualTestContext| cx.update(|window, _| window.has_image_atlas_entry(&kept[0]));
    assert!(resident(cx));
    view.update(cx, |this, _| this.terminal.live = Default::default());
    draw_terminal(&view, cx);
    assert!(!resident(cx), "the picture outlived its terminal's frame");
}

/// Another host is on screen: its terminal is the only one that paints.
#[gpui::test]
fn issue_22_a_hidden_terminal_gives_up_its_pictures(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    let view = cx.new(Smoke::new);
    let (client, _receipts) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    install(&view, cx, client);
    let asset = picture(1, 8, 8);
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let surface = live.surface.as_mut().unwrap_or_else(|| panic!("no frame"));
        let surface = Arc::make_mut(surface);
        surface.panes.clear();
        surface.graphics.placements = vec![placed(&asset, 1, 1)];
        live.surface_images = Arc::new([asset].into_iter().collect());
    });
    draw_terminal(&view, cx);
    cx.run_until_parked();
    draw_terminal(&view, cx);
    let kept = view.read_with(cx, |this, _| this.terminal.painter.kept_textures());
    assert_eq!(kept.len(), 1, "the picture is drawn");
    let release = |cx: &mut VisualTestContext, after: u64| {
        view.update(cx, |this, cx| {
            let now = Instant::now() + Duration::from_secs(after);
            this.release_hidden_images(now, cx);
        });
        cx.update(|window, _| window.has_image_atlas_entry(&kept[0]))
    };
    assert!(release(cx, 61), "the terminal on screen keeps its own");
    view.update(cx, |this, _| this.select_host("another"));
    assert!(release(cx, 10), "a short look at another host keeps it");
    assert!(!release(cx, 61), "kept for a terminal nobody sees");
}
