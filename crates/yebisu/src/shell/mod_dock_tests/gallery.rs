//! Pictures, shapes and placeholders of a mod in the dock.
use super::*;
use crate::mod_view::{
    ModViewState, Session,
    fixtures::{publication, with},
};
use yebisu_mod_wire::Component;

#[gpui::test]
fn issue_1984_a_component_yebisu_cannot_draw_leaves_the_rest_of_the_view(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let nodes = vec![
        with(Component::VFlex, None, &[1, 2, 4], vec![]),
        with(Component::Text, Some("Build ok"), &[], vec![]),
        with(Component::Table, None, &[3], vec![]),
        with(Component::TableRow, None, &[], vec![]),
        with(Component::RadioGroup, None, &[], vec![]),
    ];
    let scene = publication(1, 1, nodes).and_then(|publish| Session::new()?.adopt(publish));
    view.update(cx, |this, _| this.install_mod_scene(scene));
    redraw(&view, cx);
    for painted in [
        "shell-mod-dock",
        "mod-node-1",
        "mod-unknown-2",
        "mod-unknown-4",
    ] {
        let bounds = cx.debug_bounds(painted);
        let bounds = bounds.unwrap_or_else(|| panic!("{painted} is not painted"));
        assert!(bounds.size.height > px(0.), "{painted}");
    }
    assert!(cx.debug_bounds("shell-mod-error").is_none());
    let said = |state: &ModViewState, index: usize| {
        let scene = state.scene.as_ref()?;
        Some(scene.node(index)?.spoken()?.1)
    };
    view.update(cx, |this, _| {
        let state = &this.shell.mod_view;
        assert_eq!(said(state, 2).as_deref(), Some("Table is not shown yet"));
        assert_eq!(
            said(state, 4).as_deref(),
            Some("Radio group is not shown yet")
        );
    });
}

#[gpui::test]
fn the_gallery_draws_every_picture_and_says_what_it_cannot_draw(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| this.load_mod_fixture("gallery".into(), cx));
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let state = &this.shell.mod_view;
        assert_eq!(state.error, None);
        for index in [2, 4, 7] {
            assert!(state.pictures.digest(index).is_some(), "picture {index}");
        }
    });
    assert!(cx.debug_bounds("mod-unknown-14").is_some());
}
