//! The iPad's layout file with N panes (T3/T12 of the N-pane plan): version
//! 3 keeps any number of panes and their tree; versions 1 and 2 still load,
//! and the first version 3 write keeps a copy of the older file.
use super::{
    pane_tree::{Axis, Node},
    store::{self, Saved, Tab, Workspace},
};
use sheprd_backend::TerminalId;
use std::path::PathBuf;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/pane-store-{name}-{}",
        std::process::id()
    ))
}

fn id(name: &str) -> TerminalId {
    TerminalId::new(name.to_owned()).unwrap_or_else(|e| panic!("id {name}: {e}"))
}

/// A tab grown by `count - 1` splits of alternating axes.
fn grown(count: usize) -> Saved {
    let mut saved = Saved {
        ids: vec![id("t0")],
        ..Saved::default()
    };
    for i in 1..count {
        saved.active = i / 2;
        assert!(saved.split(
            id(&format!("t{i}")),
            if i % 2 == 0 { Axis::Row } else { Axis::Column }
        ));
    }
    saved
}

fn workspace(tabs: Vec<Saved>) -> Workspace {
    Workspace {
        tabs: tabs
            .into_iter()
            .enumerate()
            .map(|(index, layout)| Tab {
                id: format!("tab{index}"),
                label: String::new(),
                layout,
            })
            .collect(),
        ..Workspace::default()
    }
}

#[test]
fn version_three_keeps_any_number_of_panes_and_their_tree() -> Outcome {
    let root = root("v3");
    for count in [3, 17, 64] {
        let mut saved = grown(count);
        saved.zoomed = true;
        let session = format!("space-{count}");
        store::save_workspace(
            Some(&root),
            "pro",
            &session,
            &workspace(vec![saved.clone()]),
        )?;
        let loaded = store::load_workspace(Some(&root), "pro", &session)?;
        let tab = &loaded.tabs[0].layout;
        assert_eq!(tab.ids, saved.ids, "{count}");
        assert_eq!(tab.active, saved.active, "{count}");
        assert_eq!(tab.tree, saved.tree, "{count}");
        assert!(tab.zoomed, "{count}");
        assert_eq!(tab.layout().map(|t| t.terminals().len()), Some(count));
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(format!(
                "core-70726f-{}.json",
                session.bytes().map(|b| format!("{b:02x}")).collect::<String>()
            )))?)?;
        assert_eq!(raw["version"], 3);
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn older_files_load_as_flat_tabs_and_are_kept_once_before_the_upgrade() -> Outcome {
    let root = root("legacy");
    std::fs::create_dir_all(&root)?;
    let path = root.join("core-70726f-default.json");
    let v2 = r#"{"version":2,"host":"pro","session":"default","created":1,"tabs":[{"id":"a","label":"a","ids":["t1","t2"],"active":1,"vertical":true}],"active":0}"#;
    std::fs::write(&path, v2)?;
    let mut loaded = store::load_workspace(Some(&root), "pro", "default")?;
    let tab = &loaded.tabs[0].layout;
    assert_eq!(tab.ids, [id("t1"), id("t2")]);
    assert!(tab.tree.is_none());
    assert_eq!(tab.layout(), Some(Node::flat(&["t1", "t2"], true)));
    // A third pane, saved as version 3; the version 2 file is kept once.
    assert!(loaded.tabs[0].layout.split(id("t3"), Axis::Row));
    store::save_workspace(Some(&root), "pro", "default", &loaded)?;
    let backup = root.join("core-70726f-default.pre-v3.json");
    assert_eq!(std::fs::read_to_string(&backup)?, v2);
    store::save_workspace(Some(&root), "pro", "default", &loaded)?;
    assert_eq!(std::fs::read_to_string(&backup)?, v2, "never overwritten");
    let again = store::load_workspace(Some(&root), "pro", "default")?;
    assert_eq!(again.tabs[0].layout.ids, [id("t1"), id("t2"), id("t3")]);
    assert_eq!(
        again.tabs[0]
            .layout
            .tree
            .as_ref()
            .and_then(|t| t.parent_axis("t3")),
        Some(Axis::Row)
    );
    // The backup is not listed as a session of its own.
    assert_eq!(store::sessions(Some(&root), "pro")?, ["default"]);
    // Version 1 still loads.
    std::fs::write(
        &path,
        r#"{"version":1,"host":"pro","session":"default","ids":["t9","t8","t7"],"active":2,"vertical":false}"#,
    )?;
    let v1 = store::load_workspace(Some(&root), "pro", "default")?;
    assert_eq!(v1.tabs[0].layout.ids.len(), 3, "no pane cap on old files");
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_tree_that_disagrees_with_its_panes_is_refused_not_truncated() -> Outcome {
    let root = root("bad");
    std::fs::create_dir_all(&root)?;
    let path = root.join("core-70726f-default.json");
    let tree = Node::flat(&["t1", "t2", "t3"], false).to_json();
    for (ids, tree) in [
        // Leaves other than the panes.
        (serde_json::json!(["t1", "t2"]), tree.clone()),
        // A pane twice.
        (
            serde_json::json!(["t1", "t1", "t3"]),
            Node::flat(&["t1", "t1", "t3"], false).to_json(),
        ),
        // Not a tree.
        (
            serde_json::json!(["t1", "t2", "t3"]),
            serde_json::json!({"id": "x", "type": "stack"}),
        ),
    ] {
        let file = serde_json::json!({"version": 3, "host": "pro", "session": "default",
            "created": 1, "active": 0, "tabs": [{"id": "a", "label": "", "ids": ids,
            "active": 0, "vertical": false, "tree": tree}]});
        std::fs::write(&path, serde_json::to_vec(&file)?)?;
        assert!(
            store::load_workspace(Some(&root), "pro", "default").is_err(),
            "{file}"
        );
    }
    // Too large a file is refused whatever its version.
    let many = (0..12000).map(|i| format!("t{i}")).collect::<Vec<_>>();
    let mut saved = Saved {
        ids: many.iter().map(|name| id(name)).collect(),
        ..Saved::default()
    };
    saved.tree = None;
    assert!(store::save_workspace(Some(&root), "pro", "default", &workspace(vec![saved])).is_err());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn removing_panes_prunes_the_tree() {
    let mut saved = grown(4);
    let before = saved.layout().unwrap_or_else(|| panic!("tree"));
    let last = saved.ids.len() - 1;
    let gone = saved.ids[last].clone();
    assert_eq!(saved.remove(last), Some(gone.clone()));
    let after = saved.layout().unwrap_or_else(|| panic!("tree"));
    assert_eq!(after.terminals().len(), 3);
    assert!(!after.terminals().contains(&gone.as_str()));
    assert_ne!(before, after);
    saved.retain(|pane| pane.as_str() == "t0");
    assert_eq!(saved.ids, [id("t0")]);
    assert!(saved.tree.is_none() && !saved.zoomed);
}

/// Whether the tab draws one pane alone in a 200 x 50 frame.
fn single(saved: &Saved) -> bool {
    let size = sheprd_backend::Size::new(200, 50).unwrap_or_else(|e| panic!("size: {e}"));
    super::screen::arrange(size, saved, None).single
}

#[test]
fn issue_1423_zoom_ends_when_the_other_panes_are_gone() {
    let mut saved = grown(2);
    saved.active = 0;
    saved.zoomed = true;
    assert!(single(&saved));
    // t1's program exits.
    super::ended::remove_pane(&mut saved, 1);
    assert_eq!(saved.ids, [id("t0")]);
    assert!(!saved.zoomed, "one pane is left and it is still zoomed");
    // A pane that joins later is drawn.
    assert!(saved.split(id("t2"), Axis::Row));
    assert_eq!(saved.ids.len(), 2);
    assert!(!single(&saved), "the new pane is hidden");
    // While two are left the user's Zoom stays, and one toggle ends it.
    let mut saved = grown(3);
    saved.active = 0;
    saved.zoomed = true;
    let last = saved.ids.len() - 1;
    super::ended::remove_pane(&mut saved, last);
    assert!(saved.zoomed && single(&saved));
    saved.zoomed ^= true;
    assert!(!single(&saved));
}

/// herdr-app #2135: only a file that is not JSON is set aside. One that a
/// newer build wrote, or that names another host, is refused and stays.
#[test]
fn issue_2135_a_layout_of_a_newer_build_is_refused_and_kept() -> Outcome {
    let root = root("newer");
    std::fs::create_dir_all(&root)?;
    let file = root.join("core-70726f-default.json");
    for text in [
        r#"{"version":99,"host":"pro","session":"default","created":1,"tabs":[],"active":0}"#,
        r#"{"version":3,"host":"other","session":"default","created":1,"tabs":[],"active":0}"#,
    ] {
        std::fs::write(&file, text)?;
        assert!(store::open_workspace(Some(&root), "pro", "default").is_err());
        assert_eq!(std::fs::read_to_string(&file)?, text);
        assert!(!file.with_extension("damaged").exists());
    }
    std::fs::remove_dir_all(root)?;
    Ok(())
}
