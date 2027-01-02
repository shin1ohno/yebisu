//! The drawn tabs of a `default` session reading `herdr-app` (#144 D2,
//! AC1 and AC13, owner answer D2-1): the selected space's tabs, the
//! iPad-only tabs, every terminal of a tree (as its tree, or protected when
//! yebisu cannot draw it), and the iPad file's own view of the document.
use super::{
    DocRows,
    doc_tabs::DocTabs,
    herdr_doc::{Applied, Intent, apply, check_write, parse_view},
    herdr_doc_sync::{DocSnapshot, Listed, Read},
    pane_tree::Axis,
    store::{self, DocView, Saved, Tab, Workspace},
};
use serde_json::Value;
use sheprd_backend::TerminalId;
use std::collections::BTreeMap;

/// The space of `tree-three-panes.json`.
const SP1: &str = "sp00000000000000000000000000000005";
/// The two spaces of `two-spaces.json`.
const B1: &str = "sp00000000000000000000000000000015";
const B2: &str = "sp00000000000000000000000000000016";

macro_rules! fixture {
    ($name:literal) => {
        serde_json::from_str::<Value>(include_str!(concat!(
            "../../fixtures/herdr-app/",
            $name,
            ".json"
        )))
        .unwrap_or_else(|e| panic!("{}: {e}", $name))
    };
}

fn snapshot(value: &Value, live: &[&str]) -> DocSnapshot {
    DocSnapshot {
        listed: Listed(std::time::Instant::now()),
        version: 3,
        read: Read::Readable(parse_view(value).unwrap_or_else(|e| panic!("view: {e}"))),
        live: live.iter().map(|t| (*t).to_owned()).collect(),
        busy: Vec::new(),
        names: BTreeMap::new(),
        stats: Default::default(),
        seen: Default::default(),
        stranded: Vec::new(),
        unlabelled: Vec::new(),
    }
}

fn id(address: &str) -> TerminalId {
    TerminalId::new(address.to_owned()).unwrap_or_else(|e| panic!("{address}: {e}"))
}

fn local(tab: &str, ids: &[&str]) -> Tab {
    Tab {
        id: tab.into(),
        label: tab.into(),
        layout: Saved {
            ids: ids.iter().map(|t| id(t)).collect(),
            ..Saved::default()
        },
    }
}

fn drawn(workspace: &Workspace) -> Vec<(String, Vec<String>)> {
    workspace
        .tabs
        .iter()
        .map(|tab| {
            let ids = tab.layout.ids.iter().map(|id| id.as_str().to_owned());
            (tab.label.clone(), ids.collect())
        })
        .collect()
}

fn pair(label: &str, ids: &[&str]) -> (String, Vec<String>) {
    (label.into(), ids.iter().map(|t| (*t).to_owned()).collect())
}

#[test]
fn tab_strip_is_selected_space_tabs() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    assert!(doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2"]),
        &mut workspace
    ));
    // No iPad-only tabs: the first document space (owner answer D2-1 (4)).
    assert!(doc.drawing_space());
    assert_eq!(workspace.doc_view.space.as_deref(), Some(B1));
    assert_eq!(
        drawn(&workspace),
        [pair("1", &["t1"]), pair("logs", &["t2"])]
    );
    let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
    assert_eq!(catalog.selected.as_deref(), Some(B1));
    assert!(catalog.local.is_empty());
    let DocRows::Readable(spaces) = catalog.state else {
        panic!("readable");
    };
    let rows = spaces
        .iter()
        .map(|s| (s.name.as_str(), s.auto_name, s.tabs.len()))
        .collect::<Vec<_>>();
    // An unnamed space shows its folder's last component until the host
    // names it (decision 9).
    assert_eq!(rows, [("Build", false, 2), ("beta", true, 1)]);
}

#[test]
fn ipad_only_tabs_are_drawn_first_when_there_are_any() {
    let mut workspace = Workspace {
        tabs: vec![local("t9", &["t9"])],
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2", "t9"]),
        &mut workspace,
    );
    assert!(!doc.drawing_space());
    assert_eq!(drawn(&workspace), [pair("t9", &["t9"])]);
    assert_eq!(doc.catalog(&workspace).map(|c| c.selected), Some(None));
}

#[test]
fn document_terminals_leave_the_ipad_only_tabs() {
    // R4: a terminal the document names is never also an iPad-only tab.
    let mut workspace = Workspace {
        tabs: vec![local("t1", &["t1", "t9"]), local("t2", &["t2"])],
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2", "t9"]),
        &mut workspace,
    );
    assert_eq!(drawn(&workspace), [pair("t1", &["t9"])]);
    let local = doc.catalog(&workspace).map(|c| c.local);
    assert_eq!(local, Some(vec![vec!["t9".to_owned()]]));
}

#[test]
fn selecting_a_space_and_back_keeps_the_ipad_only_tabs() {
    let mut workspace = Workspace {
        tabs: vec![local("a", &["t8"]), local("b", &["t9"])],
        active: 1,
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2", "t8", "t9"]),
        &mut workspace,
    );
    doc.select(Some(B1.into()), &mut workspace);
    assert_eq!(
        drawn(&workspace),
        [pair("1", &["t1"]), pair("logs", &["t2"])]
    );
    workspace.active = 1;
    doc.note_tab(&mut workspace);
    // The file keeps the iPad-only tabs and the iPad's choice of tab.
    let saved = doc.saved(&workspace);
    assert_eq!(drawn(&saved), [pair("a", &["t8"]), pair("b", &["t9"])]);
    assert_eq!(saved.doc_view.space.as_deref(), Some(B1));
    assert_eq!(
        saved.doc_view.tabs.get(B1).map(String::as_str),
        Some("tb00000000000000000000000000000016")
    );
    doc.select(None, &mut workspace);
    assert_eq!(drawn(&workspace), [pair("a", &["t8"]), pair("b", &["t9"])]);
    assert_eq!(workspace.active, 1);
    // Back in the space, the tab chosen before is drawn again.
    doc.select(Some(B1.into()), &mut workspace);
    assert_eq!(workspace.active, 1);
}

#[test]
fn a_tab_without_a_live_terminal_is_not_drawn() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2"]),
        &mut workspace,
    );
    doc.select(Some(B2.into()), &mut workspace);
    assert!(doc.drawing_space());
    assert!(workspace.tabs.is_empty());
}

#[test]
fn three_pane_tab_shows_every_pane_as_its_tree() {
    // N panes (G7): every live terminal in depth-first order, drawn as the
    // document's own tree; the tree is not changed (a read writes nothing).
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("tree-three-panes"), &["t1", "t2", "t3"]),
        &mut workspace,
    );
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t2", "t3"])]);
    let layout = &workspace.tabs[0].layout;
    assert!(!layout.protected);
    let tree = layout.tree.as_ref().unwrap_or_else(|| panic!("tree"));
    assert_eq!(tree.parent_axis("t3"), Some(Axis::Column));
    assert_eq!(tree.parent_axis("t1"), Some(Axis::Row));
    // The third is already drawn: focusing it changes no tab.
    assert!(!doc.reveal("t3", &mut workspace));
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t2", "t3"])]);
    // A pane that ended leaves the drawn tree, its neighbour takes its room.
    doc.take(
        snapshot(&fixture!("tree-three-panes"), &["t1", "t3"]),
        &mut workspace,
    );
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t3"])]);
    assert_eq!(
        workspace.tabs[0]
            .layout
            .layout()
            .and_then(|tree| tree.parent_axis("t3")),
        Some(Axis::Row)
    );
}

#[test]
fn many_live_terminals_all_attach() {
    let live = (1..=17).map(|n| format!("m{n}")).collect::<Vec<_>>();
    let live = live.iter().map(String::as_str).collect::<Vec<_>>();
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("tree-many-panes"), &live),
        &mut workspace,
    );
    assert_eq!(drawn(&workspace), [pair("1", &live)]);
    // A high focused pane survives a read of the same tree.
    workspace.tabs[0].layout.active = 16;
    doc.take(
        snapshot(&fixture!("tree-many-panes"), &live),
        &mut workspace,
    );
    assert_eq!(workspace.tabs[0].layout.active, 16);
    let nested = fixture!("tree-nested-panes");
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(snapshot(&nested, &["t1", "t2", "t3", "t4"]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t2", "t3", "t4"])]);
    assert!(workspace.tabs[0].layout.tree.is_some());
}

#[test]
fn stack_mod_float_tabs_show_every_terminal_protected() {
    for (value, want) in [
        (fixture!("tree-stack"), vec!["t1", "t2"]),
        (fixture!("tree-float"), vec!["t1", "t2"]),
        (fixture!("tree-mod"), vec!["t1"]),
        (fixture!("tree-tab-agent"), vec!["t1"]),
    ] {
        let mut workspace = Workspace::default();
        let mut doc = DocTabs::default();
        doc.take(snapshot(&value, &["t1", "t2"]), &mut workspace);
        assert_eq!(drawn(&workspace), [pair("1", &want)], "{value}");
        let layout = &workspace.tabs[0].layout;
        assert!(layout.protected && layout.tree.is_none(), "{value}");
    }
    // Past the second terminal too: the navigator reaches the last one.
    let block = |id: &str, t: &str| serde_json::json!({"id": id, "type": "block", "content": {"terminal": t}});
    let stacked = serde_json::json!({"spaces": [{"id": SP1, "tabs": [{"id": "tbs", "root":
        {"id": "tbs", "type": "row", "children": [block("a", "t1"), {"id": "st", "type": "stack",
        "children": [block("b", "t2"), block("c", "t3"), block("d", "t4")]}]}}]}]});
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&stacked, &["t1", "t2", "t3", "t4"]),
        &mut workspace,
    );
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t2", "t3", "t4"])]);
    assert!(workspace.tabs[0].layout.protected);
}

#[test]
fn a_two_pane_tree_keeps_its_direction() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("tree-px"), &["t1", "t2", "t3", "t4"]),
        &mut workspace,
    );
    let vertical = workspace
        .tabs
        .iter()
        .map(|tab| tab.layout.vertical)
        .collect::<Vec<_>>();
    assert_eq!(vertical, [true, false]);
}

#[test]
fn reveal_draws_the_space_that_holds_the_address() {
    let mut workspace = Workspace {
        tabs: vec![local("a", &["t9"])],
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2", "t9"]),
        &mut workspace,
    );
    assert!(doc.reveal("t2", &mut workspace));
    assert_eq!(workspace.doc_view.space.as_deref(), Some(B1));
    assert_eq!(workspace.tabs[workspace.active].label, "logs");
    // An iPad-only terminal draws the iPad-only tabs again.
    assert!(doc.reveal("t9", &mut workspace));
    assert!(!doc.drawing_space());
    assert!(
        !doc.reveal("t7", &mut workspace),
        "an unknown terminal changes nothing"
    );
}

#[test]
fn unreadable_document_draws_the_ipad_only_tabs() {
    let mut workspace = Workspace {
        tabs: vec![local("a", &["t1"])],
        doc_view: DocView {
            space: Some(B1.into()),
            tabs: BTreeMap::new(),
        },
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    let unreadable = DocSnapshot {
        read: Read::Unreadable,
        ..snapshot(&Value::Null, &["t1"])
    };
    assert!(doc.take(unreadable, &mut workspace));
    assert!(!doc.drawing_space());
    assert_eq!(drawn(&workspace), [pair("a", &["t1"])]);
    let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
    assert_eq!(catalog.state, DocRows::Unreadable);
}

#[test]
fn a_failed_read_keeps_what_is_drawn() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(
        snapshot(&fixture!("two-spaces"), &["t1", "t2"]),
        &mut workspace,
    );
    let failed = DocSnapshot {
        read: Read::Unavailable("lost".into()),
        ..snapshot(&Value::Null, &[])
    };
    assert!(!doc.take(failed, &mut workspace));
    assert_eq!(drawn(&workspace).len(), 2);
}

#[test]
fn a_space_removed_elsewhere_falls_back() {
    let mut workspace = Workspace {
        doc_view: DocView {
            space: Some("spgone".into()),
            tabs: BTreeMap::new(),
        },
        ..Workspace::default()
    };
    let mut doc = DocTabs::default();
    doc.take(snapshot(&fixture!("tree-mod"), &["t1"]), &mut workspace);
    assert_eq!(
        workspace.doc_view.space.as_deref(),
        Some("sp00000000000000000000000000000007")
    );
}

#[test]
fn doc_view_round_trips_through_the_file() {
    let root = std::env::temp_dir().join(format!("yebisu-doc-view-{}", std::process::id()));
    let workspace = Workspace {
        created: 5,
        tabs: vec![local("a", &["t9"])],
        active: 0,
        doc_view: DocView {
            space: Some(B1.into()),
            tabs: BTreeMap::from([(B1.to_owned(), "tbx".to_owned())]),
        },
        ..Workspace::default()
    };
    store::save_workspace(Some(&root), "pro-dev", "default", &workspace)
        .unwrap_or_else(|e| panic!("save: {e}"));
    let loaded = store::load_workspace(Some(&root), "pro-dev", "default")
        .unwrap_or_else(|e| panic!("load: {e}"));
    assert_eq!(loaded.doc_view, workspace.doc_view);
    assert_eq!(drawn(&loaded), [pair("a", &["t9"])]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_file_without_or_with_a_broken_doc_view_still_loads() {
    let root = std::env::temp_dir().join(format!("yebisu-doc-view-old-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("root: {e}"));
    let path = root.join("core-70726f2d646576-default.json");
    for doc_view in [
        "",
        r#","doc_view":7"#,
        r#","doc_view":{"space":3,"tabs":[]}"#,
    ] {
        let text = format!(
            r#"{{"version":2,"host":"pro-dev","session":"default","created":1,"tabs":[{{"id":"a","label":"a","ids":["t9"],"active":0,"vertical":false}}],"active":0{doc_view}}}"#
        );
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("write: {e}"));
        let loaded = store::load_workspace(Some(&root), "pro-dev", "default")
            .unwrap_or_else(|e| panic!("{doc_view}: {e}"));
        assert_eq!(loaded.doc_view, DocView::default(), "{doc_view}");
        assert_eq!(loaded.tabs.len(), 1);
    }
    let _ = std::fs::remove_dir_all(root);
}

/// #231: the terminals a read found running a program or an agent reach the
/// catalog on their own space, so Close Space asks there and nowhere else.
#[test]
fn busy_terminals_mark_their_space() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    let read = DocSnapshot {
        busy: vec!["t2".into(), "t99".into()],
        ..snapshot(&fixture!("two-spaces"), &["t1", "t2", "t30"])
    };
    doc.take(read, &mut workspace);
    let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
    let DocRows::Readable(spaces) = catalog.state else {
        panic!("unreadable");
    };
    let busy: Vec<_> = spaces.iter().map(|s| s.busy.clone()).collect();
    assert_eq!(busy, [vec!["t2".to_owned()], Vec::new()]);
}

#[test]
fn a_document_tab_of_any_terminal_tree_splits_and_a_protected_one_does_not() {
    // N panes (G5): a two- or three-pane tree takes a split with the
    // official labels; the old rule took only a one-pane tree.
    for (value, live) in [
        (fixture!("tree-three-panes"), vec!["t1", "t2", "t3"]),
        (fixture!("tree-px"), vec!["t1", "t2", "t3", "t4"]),
        (fixture!("tree-nested-panes"), vec!["t1", "t2", "t3", "t4"]),
    ] {
        let mut workspace = Workspace::default();
        let mut doc = DocTabs::default();
        doc.take(snapshot(&value, &live), &mut workspace);
        let spawn = doc
            .split_spawn(&workspace)
            .unwrap_or_else(|e| panic!("{value}: {e}"));
        assert_eq!(spawn.labels.len(), 3, "{value}");
    }
    for value in [fixture!("tree-stack"), fixture!("tree-float")] {
        let mut workspace = Workspace::default();
        let mut doc = DocTabs::default();
        doc.take(snapshot(&value, &["t1", "t2"]), &mut workspace);
        assert!(doc.split_spawn(&workspace).is_err(), "{value}");
    }
}

/// A new tab the document does not have yet: reads until then keep drawing
/// the tab it was opened from, and the new tab once it is there.
#[test]
fn issue_1536_a_new_tab_on_its_way_leaves_its_opener_drawn() {
    let live = ["t1", "t2"];
    let value = fixture!("two-spaces");
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(snapshot(&value, &live), &mut workspace);
    workspace.active = 1;
    doc.opened("tbnew", &workspace);
    workspace.doc_view.tabs.insert(B1.into(), "tbnew".into());
    doc.take(snapshot(&value, &live), &mut workspace);
    assert_eq!(workspace.active, 1, "the opener stays");
    let mut added = value;
    let mut tab = added["spaces"][0]["tabs"][1].clone();
    tab["id"] = "tbnew".into();
    tab["root"]["id"] = "tbnew".into();
    tab["root"]["children"][0]["id"] = "pnew".into();
    tab["root"]["children"][0]["content"]["terminal"] = "t3".into();
    if let Some(tabs) = added["spaces"][0]["tabs"].as_array_mut() {
        tabs.push(tab);
    }
    doc.take(snapshot(&added, &["t1", "t2", "t3"]), &mut workspace);
    assert_eq!(workspace.active, 2, "the new tab once it is there");
}

/// herdr-app #1392: an agent adds a worker pane to the tab on screen. The
/// focus stays on the terminal the user types to, wherever it now is.
#[test]
fn issue_1392_a_pane_added_elsewhere_keeps_the_focused_terminal() {
    let value = fixture!("tree-three-panes");
    let focused = |workspace: &Workspace| {
        let layout = &workspace.tabs[0].layout;
        (layout.ids[layout.active].as_str().to_owned(), layout.zoomed)
    };
    // Live before, focused; live after, focused then, still zoomed.
    type Case = (&'static [&'static str], usize, &'static [&'static str]);
    let cases: [(Case, &str, bool); 5] = [
        ((&["t1", "t2"], 1, &["t1", "t2", "t3"]), "t2", true),
        ((&["t2", "t3"], 1, &["t1", "t2", "t3"]), "t3", true),
        ((&["t1", "t2", "t3"], 1, &["t2", "t3"]), "t2", true),
        // The focused pane itself went: the pane in its place, and the
        // panes it hid are drawn again.
        ((&["t1", "t2", "t3"], 1, &["t1", "t3"]), "t3", false),
        ((&["t1", "t2", "t3"], 2, &["t1", "t2"]), "t2", false),
    ];
    for ((before, active, after), want, zoomed) in cases {
        let mut workspace = Workspace::default();
        let mut doc = DocTabs::default();
        doc.take(snapshot(&value, before), &mut workspace);
        workspace.tabs[0].layout.active = active;
        workspace.tabs[0].layout.zoomed = true;
        doc.take(snapshot(&value, after), &mut workspace);
        assert_eq!(drawn(&workspace), [pair("1", after)]);
        assert_eq!(
            focused(&workspace),
            (want.to_owned(), zoomed),
            "{before:?} at {active}, then {after:?}"
        );
    }
}

/// Space `A` twice, first without a name, as in herdr-app #1560.
fn twins() -> Value {
    let block = |tab: &str, t: &str| {
        serde_json::json!({"id": tab, "name": "", "root": {"id": tab, "type": "row",
            "children": [{"id": format!("p{tab}"), "type": "block",
                "content": {"terminal": t}}]}})
    };
    serde_json::json!({"spaces": [
        {"id": "A", "name": "", "folder": "/w/alpha", "tabs": [block("tba", "t1")]},
        {"id": "B", "name": "beta", "folder": "/w/beta", "tabs": [block("tbb", "t2")]},
        {"id": "A", "name": "api", "folder": "/w/alpha",
            "tabs": [block("tba", "t1"), block("tbc", "t3")]}
    ]})
}

fn changed(value: &Value, intent: &Intent) -> Value {
    match apply(value, intent) {
        Ok(Applied::Changed(next)) => {
            check_write(value, &next, intent).unwrap_or_else(|e| panic!("{intent:?}: {e}"));
            next
        }
        other => panic!("{intent:?}: {other:?}"),
    }
}

/// herdr-app #1560: a document that holds a space twice shows it once, with
/// its name and every tab either copy has.
#[test]
fn issue_1560_a_space_the_document_holds_twice_shows_once() {
    let mut workspace = Workspace::default();
    workspace.doc_view.space = Some("A".into());
    let mut doc = DocTabs::default();
    doc.take(snapshot(&twins(), &["t1", "t2", "t3"]), &mut workspace);
    let catalog = doc.catalog(&workspace).unwrap_or_else(|| panic!("catalog"));
    let selected = catalog.selected.clone();
    assert_eq!(selected.as_deref(), Some("A"));
    let DocRows::Readable(spaces) = catalog.state else {
        panic!("readable");
    };
    let rows = spaces
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str(), s.tabs.len()))
        .collect::<Vec<_>>();
    assert_eq!(rows, [("A", "api", 2), ("B", "beta", 1)]);
    let current = spaces.iter().filter(|s| Some(&s.id) == selected.as_ref());
    assert_eq!(current.count(), 1);
    assert_eq!(drawn(&workspace), [pair("1", &["t1"]), pair("2", &["t3"])]);
}

/// herdr-app #1560: what the user does to that one row happens to every
/// copy, and to nothing else in the document.
#[test]
fn issue_1560_rename_and_close_reach_every_copy_of_a_space() {
    let before = twins();
    let ids = |value: &Value| {
        let spaces = value["spaces"].as_array().cloned().unwrap_or_default();
        spaces.iter().map(|s| s["id"].clone()).collect::<Vec<_>>()
    };
    let closed = changed(&before, &Intent::RemoveSpace { id: "A".into() });
    assert_eq!(ids(&closed), ["B"], "a copy outlived Close Space");
    assert_eq!(closed["spaces"][0], before["spaces"][1]);
    // One copy more or less gone than the intent's is refused.
    let mut one = before.clone();
    if let Some(spaces) = one["spaces"].as_array_mut() {
        spaces.remove(0);
    }
    assert!(check_write(&before, &one, &Intent::RemoveSpace { id: "A".into() }).is_err());
    let rename = Intent::RenameSpace {
        id: "A".into(),
        name: "ship".into(),
    };
    let renamed = changed(&before, &rename);
    assert_eq!(renamed["spaces"][0]["name"], "ship");
    assert_eq!(renamed["spaces"][2]["name"], "ship");
    assert_eq!(renamed["spaces"][1], before["spaces"][1]);
    assert!(matches!(apply(&renamed, &rename), Ok(Applied::Unchanged)));
    let tab = Intent::RenameTab {
        id: "tba".into(),
        name: "logs".into(),
    };
    let renamed = changed(&before, &tab);
    assert_eq!(renamed["spaces"][0]["tabs"][0]["name"], "logs");
    assert_eq!(renamed["spaces"][2]["tabs"][0]["name"], "logs");
    // Ended panes leave the copy they were read in.
    let prune = Intent::PruneSpace {
        id: "A".into(),
        space: before["spaces"][2].clone(),
        ended: vec!["t1".into()],
    };
    let pruned = changed(&before, &prune);
    assert_eq!(pruned["spaces"][0], before["spaces"][0]);
    assert_eq!(pruned["spaces"][2]["tabs"][0]["id"], "tbc");
}

/// A document of live spaces, each one tab with one terminal.
fn spaces(list: &[(&str, &str)]) -> DocSnapshot {
    let spaces = list
        .iter()
        .map(|(space, terminal)| {
            let tab = format!("tb-{space}");
            serde_json::json!({"id": space, "name": space, "tabs": [{"id": tab, "root":
                {"id": tab, "type": "row", "children": [{"id": format!("p-{space}"),
                "type": "block", "content": {"terminal": terminal}}]}}]})
        })
        .collect::<Vec<_>>();
    let live = list
        .iter()
        .map(|(_, terminal)| *terminal)
        .collect::<Vec<_>>();
    snapshot(&serde_json::json!({ "spaces": spaces }), &live)
}

fn shown(workspace: &Workspace) -> Option<&str> {
    workspace.doc_view.space.as_deref()
}

const LOCAL: (&str, &str) = ("A", "t1");
const BOX_1: (&str, &str) = ("B1", "box/t1");
const BOX_2: (&str, &str) = ("B2", "box/t2");
const BOX_3: (&str, &str) = ("B3", "box/t3");

#[test]
fn issue_467_closing_a_space_stays_on_its_machine() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(spaces(&[LOCAL, BOX_1, BOX_2]), &mut workspace);
    doc.select(Some("B1".into()), &mut workspace);
    doc.take(spaces(&[LOCAL, BOX_2]), &mut workspace);
    assert_eq!(shown(&workspace), Some("B2"));
    assert_eq!(drawn(&workspace), [pair("1", &["box/t2"])]);
    // The machine has no other space: back to this core's.
    doc.take(spaces(&[LOCAL]), &mut workspace);
    assert_eq!(shown(&workspace), Some("A"));
}

#[test]
fn issue_467_closing_a_space_goes_back_to_the_one_used_before() {
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    let all = [LOCAL, ("C", "t9"), BOX_1, BOX_2, BOX_3];
    doc.take(spaces(&all), &mut workspace);
    for space in ["C", "B3", "B1"] {
        doc.select(Some(space.into()), &mut workspace);
    }
    // B2 is the neighbour, B3 was in use before.
    doc.take(spaces(&[LOCAL, ("C", "t9"), BOX_2, BOX_3]), &mut workspace);
    assert_eq!(shown(&workspace), Some("B3"));
    // The last one of a row takes the one before it.
    doc.take(spaces(&[LOCAL, ("C", "t9"), BOX_2]), &mut workspace);
    assert_eq!(shown(&workspace), Some("B2"));
    // Off the machine, the space used last there, not the first one.
    doc.take(spaces(&[LOCAL, ("C", "t9")]), &mut workspace);
    assert_eq!(shown(&workspace), Some("C"));
}

#[test]
fn issue_467_the_ipad_only_tabs_are_on_this_core() {
    let mut workspace = Workspace {
        tabs: vec![local("mine", &["t8"])],
        ..Workspace::default()
    };
    let read = |list: &[(&str, &str)]| {
        let mut read = spaces(list);
        read.live.push("t8".into());
        read
    };
    let mut doc = DocTabs::default();
    doc.take(read(&[LOCAL, BOX_1, BOX_2]), &mut workspace);
    doc.select(Some("B1".into()), &mut workspace);
    // Another machine's space does not fall back to them while it has one...
    doc.take(read(&[LOCAL, BOX_2]), &mut workspace);
    assert_eq!(shown(&workspace), Some("B2"));
    // ... and this core's space goes back to them, though B2 was used later.
    doc.select(None, &mut workspace);
    doc.select(Some("B2".into()), &mut workspace);
    doc.select(Some("A".into()), &mut workspace);
    doc.take(read(&[BOX_2]), &mut workspace);
    assert_eq!(shown(&workspace), None);
    assert_eq!(drawn(&workspace), [pair("mine", &["t8"])]);
}

#[test]
fn issue_467_the_last_ipad_only_tab_closes_to_the_same_machine() {
    let mut workspace = Workspace {
        tabs: vec![local("mine", &["t8"])],
        ..Workspace::default()
    };
    let read = |list: &[(&str, &str)], mine: bool| {
        let mut read = spaces(list);
        read.live.extend(mine.then(|| "t8".into()));
        read
    };
    let all = [BOX_1, LOCAL, ("C", "t9"), BOX_2];
    let mut doc = DocTabs::default();
    doc.take(read(&all, true), &mut workspace);
    for space in [Some("C"), Some("A"), Some("B2"), None] {
        doc.select(space.map(str::to_owned), &mut workspace);
    }
    assert_eq!(drawn(&workspace), [pair("mine", &["t8"])]);
    workspace.tabs.clear();
    doc.take(read(&all, false), &mut workspace);
    // Not B1, the document's first, nor B2, which was used later.
    assert_eq!(shown(&workspace), Some("A"));
}

/// herdr-app #1423 in a shared document: the other pane of a zoomed tab ends.
#[test]
fn issue_1423_a_document_tab_with_one_pane_left_is_not_zoomed() {
    let value = fixture!("tree-three-panes");
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(snapshot(&value, &["t1", "t2"]), &mut workspace);
    workspace.tabs[0].layout.active = 0;
    workspace.tabs[0].layout.zoomed = true;
    doc.take(snapshot(&value, &["t1"]), &mut workspace);
    assert!(!workspace.tabs[0].layout.zoomed);
    // A pane that joins later is drawn beside it.
    doc.take(snapshot(&value, &["t1", "t3"]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1", "t3"])]);
    assert!(!workspace.tabs[0].layout.zoomed);
}

#[test]
fn issue_1883_a_document_tab_closed_here_stays_closed_until_it_is_opened() {
    let mut value = fixture!("two-spaces");
    let text = value.to_string().replace("\"t2\"", "\"box/t7\"");
    value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("fixture: {e}"));
    let read = || snapshot(&value, &["t1", "box/t7"]);
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(read(), &mut workspace);
    assert_eq!(drawn(&workspace).len(), 2);
    // Its machine did not confirm the close, so the document keeps the tab.
    doc.closed_here("box/t7");
    doc.take(read(), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1"])]);
    assert!(doc.focus("box/t7", &mut workspace));
    assert_eq!(
        drawn(&workspace),
        [pair("1", &["t1"]), pair("logs", &["box/t7"])]
    );
}

/// Space A's only tab is a stack of `t1` and `t2`; space B holds `t3`.
fn stack_and_plain() -> Value {
    let block = |id: &str, t: &str| serde_json::json!({"id": id, "type": "block", "content": {"terminal": t}});
    serde_json::json!({"spaces": [
        {"id": "spa", "tabs": [{"id": "tba", "root": {"id": "tba", "type": "stack",
            "children": [block("p1", "t1"), block("p2", "t2")]}}]},
        {"id": "spb", "tabs": [{"id": "tbb", "root": {"id": "tbb", "type": "row",
            "children": [block("p3", "t3"), block("p4", "t4")]}}]},
    ]})
}

/// herdr-app #1606: each tab remembers which terminal of its stack shows,
/// and Zoom, through another space and a relaunch.
#[test]
fn issue_1606_a_tab_keeps_its_shown_terminal_through_another_space() {
    let live = ["t1", "t2", "t3", "t4"];
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(snapshot(&stack_and_plain(), &live), &mut workspace);
    assert_eq!(workspace.doc_view.space.as_deref(), Some("spa"));
    workspace.tabs[0].layout.active = 1;
    doc.select(Some("spb".into()), &mut workspace);
    workspace.tabs[0].layout.active = 1;
    workspace.tabs[0].layout.zoomed = true;
    doc.select(Some("spa".into()), &mut workspace);
    assert_eq!(workspace.tabs[0].layout.active, 1, "the stack's t2");
    // The app quits here: the layout file brings the same terminals back.
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/doc-panes-{}", std::process::id()));
    store::save_workspace(Some(&root), "pro-dev", "default", &doc.saved(&workspace))
        .unwrap_or_else(|e| panic!("save: {e}"));
    let mut workspace = store::load_workspace(Some(&root), "pro-dev", "default")
        .unwrap_or_else(|e| panic!("load: {e}"));
    let _ = std::fs::remove_dir_all(&root);
    let mut doc = DocTabs::default();
    doc.take(snapshot(&stack_and_plain(), &live), &mut workspace);
    assert_eq!(workspace.tabs[0].layout.active, 1, "after a relaunch");
    doc.select(Some("spb".into()), &mut workspace);
    let layout = &workspace.tabs[0].layout;
    assert_eq!((layout.active, layout.zoomed), (1, true));
    // Its terminal ended meanwhile: the tab's first one, tiled.
    doc.select(Some("spa".into()), &mut workspace);
    doc.take(snapshot(&stack_and_plain(), &live[..3]), &mut workspace);
    doc.select(Some("spb".into()), &mut workspace);
    let layout = &workspace.tabs[0].layout;
    assert_eq!((layout.active, layout.zoomed), (0, false));
}

/// herdr-app #1210: a mod's pane is listed under its tab by name while it
/// is open, a tab with nothing else is a tab too, and the iPad never starts
/// on one it cannot draw.
#[test]
fn issue_1210_mod_panes_are_listed_while_they_are_open() {
    let value = |ask: bool| {
        let mut row = vec![
            serde_json::json!({"id": "p1", "type": "block", "content": {"terminal": "t1"}}),
            serde_json::json!({"id": "p2", "type": "block", "content": {"mod": "ask", "props": {}}}),
        ];
        row.truncate(if ask { 2 } else { 1 });
        serde_json::json!({"spaces": [{"id": SP1, "tabs": [
            {"id": "tb2", "root": {"id": "tb2", "type": "block", "content": {"mod": "notes\u{1b}]0;x"}}},
            {"id": "tb1", "root": {"id": "tb1", "type": "row", "children": row}},
        ]}]})
    };
    let listed = |doc: &DocTabs, workspace: &Workspace| {
        let catalog = doc.catalog(workspace).unwrap_or_else(|| panic!("catalog"));
        let DocRows::Readable(spaces) = catalog.state else {
            panic!("readable");
        };
        let tabs = spaces[0].tabs.iter();
        tabs.map(|tab| tab.blocks.others.iter().map(|pane| pane.name.clone()))
            .map(Iterator::collect)
            .collect::<Vec<Vec<_>>>()
    };
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    doc.take(snapshot(&value(true), &["t1"]), &mut workspace);
    let notes = vec!["notes ]0;x".to_owned()];
    assert_eq!(
        listed(&doc, &workspace),
        [notes.clone(), vec!["ask".into()]]
    );
    assert_eq!(drawn(&workspace), [pair("1", &[]), pair("2", &["t1"])]);
    assert_eq!(workspace.active, 1, "the first tab with a terminal");
    assert!(workspace.tabs.iter().all(|tab| tab.layout.protected));
    // Closed on the computer: gone here at the next read.
    doc.take(snapshot(&value(false), &["t1"]), &mut workspace);
    assert_eq!(listed(&doc, &workspace), [notes, Vec::new()]);
    // A tab whose only terminal ended is no such tab.
    doc.take(snapshot(&value(false), &[]), &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &[])]);
}

/// herdr-app#447: spaces and tabs that another app makes, before or after the
/// drawn ones, never move this iPad's choice.
#[test]
fn issue_447_what_another_app_adds_leaves_the_chosen_space_and_tab() {
    let tab = |id: &str, terminal: &str| {
        serde_json::json!({"id": id, "name": "", "root": {"id": id, "type": "row", "children": [
            {"id": format!("p-{terminal}"), "type": "block", "content": {"terminal": terminal}}
        ]}})
    };
    let mut workspace = Workspace::default();
    let mut doc = DocTabs::default();
    let mut value = fixture!("two-spaces");
    let live = ["t1", "t2", "t30", "t40", "t41", "t42"];
    doc.take(snapshot(&value, &live), &mut workspace);
    // The second tab: a move to the first one is seen too.
    workspace.active = 1;
    doc.note_tab(&mut workspace);
    let chosen = |workspace: &Workspace| {
        let tab = workspace.tabs.get(workspace.active);
        (
            workspace.doc_view.space.clone(),
            tab.map(|tab| tab.id.clone()),
        )
    };
    let before = chosen(&workspace);
    assert_eq!(before.0.as_deref(), Some(B1));

    let add = |value: &mut Value, path: &str, at: usize, item: Value| {
        let list = value.pointer_mut(path).and_then(Value::as_array_mut);
        list.unwrap_or_else(|| panic!("{path}")).insert(at, item);
    };
    let third = serde_json::json!({"id": "spcc", "name": "Third", "tabs": [tab("tbcc", "t40")]});
    // At the front, where a choice kept by its place would now point.
    add(&mut value, "/spaces", 0, third);
    add(&mut value, "/spaces/2/tabs", 1, tab("tbdd", "t41"));
    doc.take(snapshot(&value, &live), &mut workspace);
    assert_eq!(chosen(&workspace), before, "a new space took the screen");
    assert_eq!(
        drawn(&workspace),
        [pair("1", &["t1"]), pair("logs", &["t2"])]
    );

    add(&mut value, "/spaces/1/tabs", 0, tab("tbee", "t42"));
    doc.take(snapshot(&value, &live), &mut workspace);
    assert_eq!(chosen(&workspace), before, "a new tab took the screen");
    assert_eq!(workspace.tabs.len(), 3);
    assert_eq!(workspace.active, 2);
}

/// The names of tabs and spaces, and what the document holds that yebisu
/// does not draw.
#[path = "doc_tabs_tests/left.rs"]
mod left;
#[path = "doc_tabs_tests/names.rs"]
mod names;
