//! The small maps: a tab's real layout or an honest count, the panes that
//! wait in red, and one map before each tab's name on every surface.
use super::*;
use model::{Layouts, Marks, herdr1_map, herdr2_map};
use sheprd_client::protocol::{ClientShellSnapshot, PaneSurfaceFrame, SurfaceRect};
use std::sync::Arc;

fn tab(panes: &[&str], tree: Option<Node>) -> TabInfo {
    TabInfo {
        id: "tb1".into(),
        label: "1".into(),
        panes: panes.iter().map(|pane| (*pane).to_owned()).collect(),
        active: true,
        focused_pane: 1,
        vertical: false,
        auto_name: true,
        tree,
        zoomed: false,
        protected: false,
        blocks: Default::default(),
    }
}

/// `a` beside `b` over `c`.
fn nested() -> Node {
    let child = |node| Child {
        extent: crate::core::pane_tree::Extent::Weight(1.0),
        node,
    };
    Node::Split {
        id: "row".into(),
        axis: Axis::Row,
        children: vec![
            child(Node::leaf("a")),
            child(Node::Split {
                id: "column".into(),
                axis: Axis::Column,
                children: vec![child(Node::leaf("b")), child(Node::leaf("c"))],
            }),
        ],
    }
}

fn marks(states: &[(&str, &str)]) -> Marks {
    let statuses = states
        .iter()
        .map(|(address, state)| CoreStatus {
            address: (*address).into(),
            status: serde_json::from_value(serde_json::json!({"app": "claude", "state": state}))
                .unwrap_or_else(|e| panic!("status: {e}")),
        })
        .collect::<Vec<_>>();
    Marks::of(&statuses)
}

#[test]
fn a_herdr2_map_is_the_tabs_own_tree_with_its_statuses() {
    let tab = tab(&["a", "b", "c"], Some(nested()));
    let map = herdr2_map(&tab, &marks(&[("c", "blocked")]), None, MapSpec::MINI);
    let Drawn::Panes(panes) = &map.drawn else {
        panic!("{map:?}");
    };
    assert_eq!(panes.len(), 3);
    assert!(panes[0].h > 15. && panes[0].w < 13., "a is half the width");
    assert!(panes[1].h < 9. && panes[1].x > 11., "b is a quarter");
    assert!(panes[1].focused && !panes[0].focused);
    assert_eq!(panes[2].mark, Mark::NeedsYou);
    assert_eq!(spoken(&map), "3 panes, pane 2 current, pane 3 needs you");
}

/// A layout yebisu cannot draw is a number, never an invented row.
#[test]
fn a_protected_tab_shows_how_many_panes_it_has() {
    let mut tab = tab(&["a", "b", "c"], None);
    tab.protected = true;
    let map = herdr2_map(&tab, &marks(&[("b", "error")]), None, MapSpec::MINI);
    assert_eq!(
        map.drawn,
        Drawn::Unknown {
            count: 3,
            mark: Mark::Error
        }
    );
}

fn herdr1() -> ClientShellSnapshot {
    let mut snapshot: ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    let mut second = snapshot.panes[0].clone();
    second.pane_id = "w1:p9".into();
    second.focused = false;
    snapshot.panes.insert(1, second);
    snapshot
}

fn surface(snapshot: &ClientShellSnapshot, rects: &[(&str, [u16; 4])]) -> Arc<PaneSurfaceFrame> {
    let pane = |id: &str, [x, y, width, height]: [u16; 4]| {
        let rect = SurfaceRect {
            x,
            y,
            width,
            height,
        };
        sheprd_client::protocol::PaneSurfacePane {
            pane_id: id.into(),
            content_revision: 1,
            rect,
            inner_rect: rect,
            scrollbar_rect: None,
            scroll: None,
            focused: false,
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            alternate_screen_active: false,
            pixel_width: 0,
            pixel_height: 0,
        }
    };
    Arc::new(PaneSurfaceFrame {
        boot_id: snapshot.boot_id.clone(),
        projection_revision: 1,
        surface_revision: 1,
        frame: sheprd_client::protocol::FrameData {
            width: 80,
            height: 24,
            cells: Vec::new(),
            cursor: None,
            hyperlinks: Vec::new(),
            graphics: Vec::new(),
        },
        panes: rects.iter().map(|(id, rect)| pane(id, *rect)).collect(),
        splits: Vec::new(),
        popup: None,
        graphics: Default::default(),
    })
}

/// Herdr 1 sends rects for the tab on the screen only: another tab is a
/// number until it was opened once, and then keeps its layout.
#[test]
fn a_herdr1_tab_keeps_the_layout_it_had_on_the_screen() {
    let mut snapshot = herdr1();
    let tab = snapshot
        .focused_tab_id
        .clone()
        .unwrap_or_else(|| panic!("focused tab"));
    let first = snapshot.panes[0].pane_id.clone();
    let mut layouts = Layouts::default();
    let count = herdr1_map(&snapshot, &layouts, &tab, MapSpec::MINI);
    assert!(matches!(count.drawn, Drawn::Unknown { count: 2, .. }));

    let both = surface(
        &snapshot,
        &[(&first, [0, 0, 80, 12]), ("w1:p9", [0, 13, 80, 11])],
    );
    layouts.note(&snapshot, &both);
    let map = herdr1_map(&snapshot, &layouts, &tab, MapSpec::MINI);
    let Drawn::Panes(panes) = &map.drawn else {
        panic!("{map:?}");
    };
    assert!(panes[0].w > 23. && panes[1].y > 7., "stacked: {panes:?}");

    // Zoomed, the frame holds one pane; the map stays the tab's layout.
    if let Some(known) = snapshot.tabs.iter_mut().find(|known| known.tab_id == tab) {
        known.zoomed = true;
    }
    layouts.note(&snapshot, &surface(&snapshot, &[(&first, [0, 0, 80, 24])]));
    let map = herdr1_map(&snapshot, &layouts, &tab, MapSpec::MINI);
    assert!(map.zoomed);
    assert!(matches!(&map.drawn, Drawn::Panes(panes) if panes.len() == 2));

    // Another boot numbers its panes anew: nothing is remembered for it.
    snapshot.boot_id = "another boot".into();
    let map = herdr1_map(&snapshot, &layouts, &tab, MapSpec::MINI);
    assert!(matches!(map.drawn, Drawn::Unknown { count: 2, .. }));
}

/// One map per tab before its name, and the space rows end with theirs.
#[gpui::test]
fn every_tab_and_space_row_draws_its_map(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    wait(&view, cx, "the sidebar", |this| {
        !this.sidebar_rows("").rows.is_empty()
    });
    let tabs = view.read_with(cx, |this, _| (this.row_tabs().len(), this.tab_maps()));
    assert_eq!(tabs.0, tabs.1.len());
    assert!(tabs.0 > 0);
    let map = cx
        .debug_bounds("shell-tab-map-0")
        .unwrap_or_else(|| panic!("the tab's map"));
    let tab = cx
        .debug_bounds("shell-tab-0")
        .unwrap_or_else(|| panic!("the tab"));
    // The target is the tab's height, its own padding included.
    assert_eq!(map.size.width, px(MapSpec::MINI.width + 12.));
    assert_eq!(map.size.height, tab.size.height);
    assert!(tab.contains(&map.center()) && map.center().x < tab.center().x);
    assert!(cx.debug_bounds("sidebar-space-maps").is_some());
    let maps = view.read_with(cx, |this, _| this.space_maps());
    assert!(
        maps.keys()
            .any(|(host, kind, space)| host == "A" && *kind == HerdrKind::Herdr1 && space == "w1"),
        "{maps:?}"
    );

    // The narrow layout draws the same map in its header and in its list.
    cx.simulate_resize(size(px(340.), px(844.)));
    cx.run_until_parked();
    let header = cx
        .debug_bounds("shell-compact-tab-switcher")
        .unwrap_or_else(|| panic!("the narrow header"));
    let map = cx
        .debug_bounds("shell-mini-map")
        .unwrap_or_else(|| panic!("the header's map"));
    assert!(header.contains(&map.center()));
}
