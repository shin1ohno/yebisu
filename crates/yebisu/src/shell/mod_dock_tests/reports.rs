//! What a mod learns of its region: size and visibility, once per change.
use super::*;
use crate::mod_view::{
    Scene, Session,
    fixtures::{callback, dim, publication, style, with},
};
use gpui::AppLifecyclePhase;
use yebisu_mod_wire::Component;

/// A full-size root that asks for its size, over a bar `width` wide.
fn sized(session: &mut Session, rev: u64, width: f32) -> Scene {
    let full = style("size_full").unwrap_or_else(|e| panic!("{e}"));
    let nodes = vec![
        with(
            Component::VFlex,
            None,
            &[1],
            vec![full, callback("on_size_change", 3)],
        ),
        with(
            Component::Div,
            None,
            &[],
            vec![dim("w", f64::from(width)), dim("h", 10.)],
        ),
    ];
    publication(rev, rev, nodes)
        .and_then(|publish| session.adopt(publish))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn kinds(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<EventKind> {
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    events.iter().map(|event| event.kind).collect()
}

fn sizes(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(f32, f32)> {
    let size = |kind| match kind {
        EventKind::Size { width, height } => (width, height),
        other => panic!("{other:?}"),
    };
    kinds(view, cx).into_iter().map(size).collect()
}

fn dock(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("shell-mod-dock")
        .unwrap_or_else(|| panic!("no region"))
}

#[gpui::test]
fn issue_23_a_mod_is_told_its_size_after_each_change(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let mut session = Session::new().unwrap_or_else(|e| panic!("{e}"));
    let scene = sized(&mut session, 1, 10.);
    view.update(cx, |this, _| this.install_mod_scene(Ok(scene)));
    redraw(&view, cx);
    let height = f32::from(dock(cx).size.height);
    assert_eq!(sizes(&view, cx), [(320., height)]);
    cx.simulate_resize(size(px(1376.), px(900.)));
    redraw(&view, cx);
    redraw(&view, cx);
    assert_eq!(sizes(&view, cx), [(320., height - 132.)]);
    redraw(&view, cx);
    assert_eq!(sizes(&view, cx), []);
}

/// The width a mod is told is the width its `w` draws, at each app zoom.
fn told_width_is_drawn(cx: &mut TestAppContext, percents: &[u16]) {
    let (view, cx) = terminal(cx);
    let mut session = Session::new().unwrap_or_else(|e| panic!("{e}"));
    let mut rev = 0;
    for &percent in percents {
        // Over 100% the window has fewer, larger points; under it only text
        // is smaller (`text_scale.rs`).
        let scale = (f32::from(percent) / 100.).max(1.);
        view.update(cx, |this, _| this.text_scale.platform = scale);
        cx.simulate_resize(size(px(1376. / scale), px(1032. / scale)));
        redraw(&view, cx);
        redraw(&view, cx);
        if rev > 0 {
            // The zoom alone changed the size of the region.
            assert_eq!(sizes(&view, cx).len(), 1, "at {percent}%");
        }
        rev += 1;
        let scene = sized(&mut session, rev, 10.);
        view.update(cx, |this, _| {
            // Tell it again, as to a mod that starts now.
            this.shell.mod_view = Default::default();
            this.install_mod_scene(Ok(scene));
        });
        redraw(&view, cx);
        let told = sizes(&view, cx);
        let region = dock(cx);
        assert_eq!(told.len(), 1);
        assert!((told[0].0 - f32::from(region.size.width)).abs() < 0.5);
        assert_eq!(told[0].0, M2_RANGE.default);
        rev += 1;
        let scene = sized(&mut session, rev, told[0].0);
        view.update(cx, |this, _| this.install_mod_scene(Ok(scene)));
        redraw(&view, cx);
        let bar = cx
            .debug_bounds("mod-node-1")
            .unwrap_or_else(|| panic!("no bar"));
        assert_eq!((bar.left(), bar.right()), (region.left(), region.right()));
        // The same size over a new publication is no news.
        assert_eq!(sizes(&view, cx), []);
    }
}

#[gpui::test]
fn issue_1372_a_told_width_is_the_width_that_is_drawn(cx: &mut TestAppContext) {
    told_width_is_drawn(cx, &[100, 125, 80]);
}

#[gpui::test]
fn issue_1123_a_zoom_alone_tells_the_size_again(cx: &mut TestAppContext) {
    told_width_is_drawn(cx, &[100, 110]);
}

#[gpui::test]
fn issue_1155_a_mod_is_told_when_nobody_sees_it(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    assert_eq!(kinds(&view, cx), []);
    for (width, visible) in [(605., false), (1376., true)] {
        cx.simulate_resize(size(px(width), px(834.)));
        redraw(&view, cx);
        redraw(&view, cx);
        assert_eq!(m2(&view, cx).is_some(), visible);
        assert_eq!(kinds(&view, cx), [EventKind::Visible(visible)]);
    }
    let lifecycle = |phase, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.lifecycle(phase, cx);
            // The iPad draws no frame in the background.
            let told = this.shell.mod_view.events.len();
            let away = matches!(
                phase,
                AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected
            );
            assert_eq!(told, usize::from(away), "{phase:?}");
        });
        cx.run_until_parked();
    };
    lifecycle(AppLifecyclePhase::Inactive, cx);
    assert_eq!(kinds(&view, cx), [], "a mod beside another app is seen");
    lifecycle(AppLifecyclePhase::Background, cx);
    lifecycle(AppLifecyclePhase::Disconnected, cx);
    assert_eq!(kinds(&view, cx), [EventKind::Visible(false)]);
    lifecycle(AppLifecyclePhase::Active, cx);
    redraw(&view, cx);
    assert_eq!(kinds(&view, cx), [EventKind::Visible(true)]);
}
