use super::GESTURES;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// What a file names when it listens for a touch itself.
fn listens(source: &str) -> bool {
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    ["LongPressEvent", "TouchDragEvent", "PinchEvent"]
        .iter()
        .any(|event| code.contains(event))
        || (code.contains("yebisu_parity") && code.contains("gesture"))
}

fn listeners(root: &Path, directory: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).unwrap_or_else(|e| panic!("{e}")) {
        let path: PathBuf = entry.unwrap_or_else(|e| panic!("{e}")).path();
        let name = path.strip_prefix(root).unwrap_or(&path);
        let name = name.to_string_lossy().into_owned();
        if path.is_dir() {
            if !name.ends_with("tests") && name != "settings_spike" {
                listeners(root, &path, found);
            }
            continue;
        }
        let checks = ["tests.rs", "_qa.rs", "_fixture.rs"];
        if name.ends_with(".rs") && !checks.iter().any(|end| name.ends_with(end)) {
            let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
            if listens(&source) {
                found.insert(name);
            }
        }
    }
}

#[test]
fn review_10764749991_every_touch_gesture_has_a_help_row() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    listeners(&root, &root, &mut found);
    assert!(found.len() >= 7, "the scan finds the handlers: {found:?}");
    let named: BTreeSet<_> = GESTURES.iter().map(|row| row.handled_in.into()).collect();
    let missing: Vec<_> = found.difference(&named).collect();
    assert!(missing.is_empty(), "add a row to GESTURES for {missing:?}");
    for file in &named {
        assert!(root.join(file).is_file(), "{file} is gone, and its gesture");
    }
}

#[test]
fn review_10764749991_each_row_says_what_to_do_and_what_happens_once() {
    let mut rows = BTreeSet::new();
    let mut places: Vec<&str> = Vec::new();
    for row in GESTURES {
        for text in [row.place, row.gesture, row.result] {
            assert!(!text.trim().is_empty());
        }
        assert!(rows.insert((row.place, row.gesture)), "{}", row.gesture);
        if places.last() != Some(&row.place) {
            assert!(!places.contains(&row.place), "{} is split", row.place);
            places.push(row.place);
        }
    }
}
