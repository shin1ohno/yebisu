use super::*;
use serde_json::json;
use sheprd_client::protocol::SurfaceRect;

fn apply(board: &mut Board, method: &str, params: Value) -> Changed {
    let done = board.apply(method, &params);
    done.unwrap_or_else(|refusal| panic!("{method}: {refusal}"))
}

fn focus(board: &Board) -> (String, String, String) {
    let shot = board.snapshot("b", 1);
    let own = |id: Option<String>| id.unwrap_or_default();
    (
        own(shot.focused_workspace_id),
        own(shot.focused_tab_id),
        own(shot.focused_pane_id),
    )
}

fn at(space: &str, tab: &str, pane: &str) -> (String, String, String) {
    (space.into(), tab.into(), pane.into())
}

#[test]
fn starts_with_two_workspaces_of_one_pane_each() {
    let board = Board::new();
    assert_eq!(board.panes(), ["p1", "p2"]);
    assert_eq!(focus(&board), at("w1", "t1", "p1"));
}

#[test]
fn focus_moves_across_tabs_and_workspaces_and_comes_back_where_it_was() {
    let mut board = Board::new();
    assert_eq!(
        apply(&mut board, "tab.create", json!({"workspace_id": "w1"})).opened,
        Some("p3".into())
    );
    assert_eq!(focus(&board), at("w1", "t3", "p3"));
    apply(&mut board, "workspace.focus", json!({"workspace_id": "w2"}));
    assert_eq!(focus(&board), at("w2", "t2", "p2"));
    apply(&mut board, "workspace.focus", json!({"workspace_id": "w1"}));
    assert_eq!(focus(&board), at("w1", "t3", "p3"));
    apply(&mut board, "tab.focus", json!({"tab_id": "t1"}));
    assert_eq!(focus(&board), at("w1", "t1", "p1"));
    apply(&mut board, "pane.focus", json!({"pane_id": "p2"}));
    assert_eq!(focus(&board), at("w2", "t2", "p2"));
}

#[test]
fn panes_split_resize_swap_and_close_into_their_neighbour() {
    let mut board = Board::new();
    let split = |pane: &str, direction: &str| json!({"target_pane_id": pane, "direction": direction, "focus": true});
    apply(&mut board, "pane.split", split("p1", "right"));
    apply(&mut board, "pane.split", split("p3", "down"));
    let area = SurfaceRect {
        x: 0,
        y: 0,
        width: 81,
        height: 40,
    };
    let areas = |board: &Board| -> Vec<(String, [u16; 4])> {
        let tab = board.tab().unwrap_or_else(|| panic!("no tab"));
        let areas = tab.root.areas(area);
        let list = areas
            .iter()
            .map(|(id, r)| ((*id).to_owned(), [r.x, r.y, r.width, r.height]));
        list.collect()
    };
    assert_eq!(
        areas(&board),
        [
            ("p1".into(), [0, 0, 41, 40]),
            ("p3".into(), [41, 0, 40, 20]),
            ("p4".into(), [41, 20, 40, 20])
        ]
    );
    let go = |board: &mut Board, direction: &str| {
        let from = focus(board).2;
        let params = json!({"pane_id": from, "direction": direction});
        apply(board, "pane.focus_direction", params);
        focus(board).2
    };
    assert_eq!(go(&mut board, "up"), "p3");
    assert_eq!(go(&mut board, "up"), "p3", "nothing above");
    assert_eq!(go(&mut board, "left"), "p1");
    apply(
        &mut board,
        "pane.resize",
        json!({"pane_id": "p1", "direction": "right"}),
    );
    assert_eq!(areas(&board)[0].1, [0, 0, 45, 40]);
    apply(
        &mut board,
        "pane.swap",
        json!({"pane_id": "p1", "direction": "right"}),
    );
    assert_eq!(areas(&board)[0].0, "p3");
    // A zoom ends when another pane gets the focus.
    apply(
        &mut board,
        "pane.zoom",
        json!({"pane_id": "p1", "mode": "toggle"}),
    );
    assert!(board.tab().is_some_and(|tab| tab.zoomed));
    apply(&mut board, "pane.focus", json!({"pane_id": "p3"}));
    assert!(board.tab().is_some_and(|tab| !tab.zoomed));
    let closed = apply(&mut board, "pane.close", json!({"pane_id": "p3"})).closed;
    assert_eq!(closed, ["p3"]);
    assert_eq!(areas(&board).len(), 2);
    assert_eq!(focus(&board).2, "p1");
}

#[test]
fn the_last_pane_takes_its_tab_and_workspace_and_an_empty_board_stays_one() {
    let mut board = Board::new();
    let closed = apply(&mut board, "pane.close", json!({"pane_id": "p1"})).closed;
    assert_eq!(closed, ["p1"]);
    assert_eq!(focus(&board), at("w2", "t2", "p2"));
    apply(&mut board, "tab.create", json!({"workspace_id": "w2"}));
    let closed = apply(&mut board, "workspace.close", json!({"workspace_id": "w2"})).closed;
    assert_eq!(closed, ["p2", "p3"]);
    assert!(board.tab().is_none() && board.panes().is_empty());
    assert_eq!(board.snapshot("b", 1).focused_pane_id, None);
    // A number is never used again.
    let opened = apply(&mut board, "workspace.create", json!({"focus": true})).opened;
    assert_eq!(opened, Some("p4".into()));
}

#[test]
fn names_move_with_their_objects_and_an_empty_one_is_automatic() {
    let mut board = Board::new();
    apply(&mut board, "tab.create", json!({"workspace_id": "w1"}));
    for (method, id, value) in [
        ("tab.rename", "tab_id", "t1"),
        ("workspace.rename", "workspace_id", "w1"),
        ("pane.rename", "pane_id", "p1"),
    ] {
        apply(&mut board, method, json!({id: value, "label": "名前"}));
    }
    apply(
        &mut board,
        "tab.move",
        json!({"tab_id": "t1", "insert_index": 2}),
    );
    let shot = board.snapshot("b", 1);
    let tabs: Vec<_> = shot.tabs.iter().map(|t| (&*t.tab_id, &*t.label)).collect();
    assert_eq!(tabs[..2], [("t3", "t3"), ("t1", "名前")]);
    assert_eq!(shot.focused_tab_id.as_deref(), Some("t3"));
    assert!(shot.workspaces[0].custom_label && shot.workspaces[0].label == "名前");
    let pane = shot.panes.iter().find(|pane| pane.pane_id == "p1");
    assert_eq!(pane.and_then(|pane| pane.label.as_deref()), Some("名前"));
    apply(
        &mut board,
        "tab.rename",
        json!({"tab_id": "t1", "label": ""}),
    );
    assert_eq!(board.snapshot("b", 1).tabs[1].label, "t1");
}

#[test]
fn unknown_targets_are_refused_and_change_nothing() {
    let mut board = Board::new();
    for (method, params, refusal) in [
        ("pane.focus", json!({"pane_id": "p9"}), "pane_not_found"),
        ("tab.close", json!({"tab_id": "t9"}), "tab_not_found"),
        ("workspace.focus", json!({}), "workspace_not_found"),
        (
            "pane.split",
            json!({"target_pane_id": "p1", "direction": "sideways"}),
            "invalid_params",
        ),
        ("pane.explode", json!({"pane_id": "p1"}), "method_not_found"),
    ] {
        assert_eq!(board.apply(method, &params), Err(refusal), "{method}");
    }
    assert_eq!(board.panes(), ["p1", "p2"]);
}
