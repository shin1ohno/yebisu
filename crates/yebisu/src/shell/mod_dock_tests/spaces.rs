//! #1464: going to another space and back finds the mod as it was.
use super::*;
use crate::mod_view::{
    Scene, Session,
    fixtures::{callback, dim, publication, style, with},
};
use std::sync::Arc;
use yebisu_mod_wire::Component;

/// Makes `space` the one on the screen, as the host's next snapshot does.
pub(super) fn go(view: &Entity<Smoke>, cx: &mut VisualTestContext, space: &str) {
    view.update(cx, |this, _| {
        let snapshot = this
            .terminal
            .live
            .snapshot
            .as_mut()
            .unwrap_or_else(|| panic!("no snapshot"));
        let snapshot = Arc::make_mut(snapshot);
        for tab in &mut snapshot.tabs {
            tab.workspace_id = space.into();
        }
        snapshot.focused_workspace_id = Some(space.into());
    });
    redraw(view, cx);
}

/// Three file rows that take keys, as a review of a space's changes has.
fn files(session: &mut Session, rev: u64) -> Scene {
    let row = |name: &str| {
        let ops = vec![
            dim("h", 44.),
            callback("on_click", 5),
            callback("on_key_down", 6),
        ];
        with(Component::Text, Some(name), &[], ops)
    };
    let full = style("size_full").unwrap_or_else(|e| panic!("{e}"));
    let nodes = vec![
        with(Component::VFlex, None, &[1, 2, 3], vec![full]),
        row("a.rs"),
        row("b.rs"),
        row("c.rs"),
    ];
    publication(rev, rev, nodes)
        .and_then(|publish| session.adopt(publish))
        .unwrap_or_else(|e| panic!("{e}"))
}

#[gpui::test]
fn issue_1464_a_space_comes_back_with_its_scene_and_file(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    go(&view, cx, "w1");
    let mut session = Session::new().unwrap_or_else(|e| panic!("{e}"));
    let mut install = |rev: u64, cx: &mut VisualTestContext| {
        let scene = files(&mut session, rev);
        view.update(cx, |this, _| this.install_mod_scene(Ok(scene)));
        redraw(&view, cx);
    };
    let state = |cx: &mut VisualTestContext| {
        assert!(
            cx.debug_bounds("shell-mod-dock").is_some(),
            "an empty frame"
        );
        view.update(cx, |this, _| {
            let state = &mut this.shell.mod_view;
            assert_eq!(state.events.drain(), [], "the switch told the runner");
            (state.scene.clone(), state.focused)
        })
    };
    install(1, cx);
    panels::tap(cx, "mod-node-3");
    view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let first = state(cx);
    assert_eq!(first.1, Some(3));
    go(&view, cx, "w2");
    let same = state(cx);
    assert_eq!(same.1, None, "a file of another space is selected");
    install(2, cx);
    let second = state(cx);
    go(&view, cx, "w1");
    let back = state(cx);
    let one = |a: &Option<Arc<Scene>>, b: &Option<Arc<Scene>>| {
        a.as_ref()
            .zip(b.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    };
    assert!(one(&back.0, &first.0), "another scene came back");
    assert_eq!(back.1, Some(3));
    go(&view, cx, "w2");
    assert!(one(&state(cx).0, &second.0));
    // A frame older than what the runner drew in another space is late.
    go(&view, cx, "w1");
    install(3, cx);
    assert_eq!(state(cx).1, Some(3), "the new revision lost the file");
}

#[gpui::test]
fn issue_1464_another_host_has_its_own_mods(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    go(&view, cx, "w1");
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt());
    });
    redraw(&view, cx);
    let host = |view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str| {
        view.update(cx, |this, _| this.terminal.reconnect.target = name.into());
        redraw(view, cx);
        cx.debug_bounds("shell-mod-dock").is_some()
    };
    assert!(!host(&view, cx, "other"), "a mod of another host was drawn");
    assert!(view.read_with(cx, |this, _| this.mod_entries().is_empty()));
    assert!(host(&view, cx, "mod-dock"));
}
