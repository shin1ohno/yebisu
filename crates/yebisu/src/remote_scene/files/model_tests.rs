use super::*;
use yebisu_scene_wire::FolderEntry;

fn files(pick: Pick) -> Files {
    Files::new(3, Purpose::Choose(pick), "")
}

fn any(multiple: bool) -> Pick {
    Pick {
        files: true,
        folders: true,
        multiple,
        ..Pick::default()
    }
}

fn page(path: &str, offset: u32, total: u32, names: &[&str]) -> FolderPage {
    FolderPage {
        path: path.into(),
        offset,
        total,
        entries: names
            .iter()
            .map(|name| FolderEntry {
                name: name.trim_end_matches('/').into(),
                folder: name.ends_with('/'),
                bytes: 1,
            })
            .collect(),
        ..FolderPage::default()
    }
}

/// Answers the question that waits.
fn answer(files: &mut Files, path: &str, names: &[&str]) {
    assert!(files.next().is_some(), "nothing was asked");
    let total = u32::try_from(names.len()).unwrap_or(0);
    files.hear(page(path, 0, total, names));
}

fn rows(files: &Files) -> Vec<&str> {
    let rows = files.found().into_iter();
    rows.filter_map(|at| Some(files.folder.rows.get(at)?.shown.as_str()))
        .collect()
}

#[test]
fn a_folder_is_read_to_its_end() {
    let mut files = files(any(false));
    let ask = |path: &str, offset| {
        Some(ClientControl::Browse {
            id: 3,
            path: path.into(),
            offset,
        })
    };
    assert_eq!(files.next(), ask("", 0));
    assert_eq!(files.next(), None, "one at a time");
    files.hear(page("/home/a", 0, 3, &["b/", "c"]));
    assert_eq!(files.next(), ask("/home/a", 2));
    files.hear(page("/home/a", 2, 3, &["d"]));
    assert_eq!(files.next(), None);
    assert_eq!(rows(&files), ["b", "c", "d"]);
    assert!(files.folder.is_whole());
}

#[test]
fn a_host_that_promises_more_than_it_sends_is_not_asked_for_ever() {
    let mut files = files(any(false));
    files.next();
    files.hear(page("/a", 0, 9, &["b"]));
    assert!(files.next().is_some());
    files.hear(page("/a", 1, 9, &[]));
    assert_eq!(files.next(), None);
    // And one that never ends is cut.
    files.enter("/b");
    let names = vec!["x"; 500];
    let mut offset = 0;
    while files.next().is_some() {
        files.hear(page("/b", offset, u32::MAX, &names));
        offset += 500;
    }
    assert_eq!(files.folder.rows.len(), MAX_ROWS);
    assert!(files.folder.is_cut());
}

#[test]
fn only_the_folder_that_was_asked_for_last_is_shown() {
    let mut files = files(any(false));
    answer(&mut files, "/home", &["slow/", "fast/"]);
    assert_eq!(files.press(0), Pressed::Entered);
    files.next();
    assert_eq!(files.press(1), Pressed::Entered);
    files.next();
    files.hear(page("/home/slow", 0, 1, &["old"]));
    assert_eq!(files.folder.path, "/home", "nobody waits for it");
    files.hear(page("/elsewhere", 0, 1, &["odd"]));
    files.hear(page("/home/fast", 7, 1, &["odd"]));
    assert_eq!(files.folder.path, "/home");
    files.hear(page("/home/fast", 0, 1, &["new"]));
    assert_eq!(rows(&files), ["new"]);
}

#[test]
fn names_that_lead_elsewhere_are_no_rows() {
    let mut files = files(any(true));
    let names = ["../.ssh", "..", ".", "", "a\0b", "fine", "turn\u{202e}ed"];
    answer(&mut files, "/home", &names);
    assert_eq!(rows(&files), ["fine", "turn\u{fffd}ed"]);
    files.mark(1);
    // What is chosen is the very name, not what is shown for it.
    assert_eq!(
        files.choice(),
        Some(vec!["/home/turn\u{202e}ed".to_owned()])
    );
    for path in ["", "home", "/a/../b", "/a\0"] {
        files.enter("/x");
        files.next();
        files.hear(page(path, 0, 1, &["z"]));
        assert_eq!(files.folder.path, "/home", "{path:?}");
    }
}

#[test]
fn nothing_is_chosen_without_a_mark() {
    let only_files = Pick {
        files: true,
        ..Pick::default()
    };
    let mut files = files(only_files);
    assert_eq!(files.choice(), None);
    answer(&mut files, "/home", &["sub/", "a", "b"]);
    assert_eq!(files.choice(), None, "a folder is not asked for");
    assert_eq!(files.mark(0), Pressed::Nothing);
    assert_eq!(files.press(1), Pressed::Marked);
    assert_eq!(files.press(2), Pressed::Marked);
    assert_eq!(files.choice(), Some(vec!["/home/b".to_owned()]), "only one");
    files.press(2);
    assert_eq!(files.choice(), None, "it was taken back");
    files.press(1);
    // On the way to another folder nothing answers.
    files.press(0);
    assert_eq!(files.choice(), None);
}

#[test]
fn several_come_from_several_folders() {
    let mut files = files(any(true));
    answer(&mut files, "/", &["sub/", "a"]);
    assert_eq!(
        files.choice(),
        Some(vec!["/".to_owned()]),
        "the open folder"
    );
    files.press(1);
    files.press(0);
    answer(&mut files, "/sub", &["b"]);
    files.press(0);
    let both = vec!["/a".to_owned(), "/sub/b".to_owned()];
    assert_eq!(files.choice(), Some(both));
    assert_eq!(files.above(), Some("/"));
    files.unmark_all();
    assert_eq!(files.choice(), Some(vec!["/sub".to_owned()]));
}

#[test]
fn a_new_file_needs_a_good_name() {
    let pick = Pick {
        new_name: Some("../theme.json".into()),
        // These do not count then.
        files: true,
        multiple: true,
        ..Pick::default()
    };
    let mut files = files(pick);
    answer(&mut files, "/home", &["sub/", "old.json"]);
    assert_eq!(files.choice(), Some(vec!["/home/theme.json".to_owned()]));
    assert!(!files.replaces());
    assert_eq!(files.press(1), Pressed::Marked);
    assert_eq!(files.name(), "old.json");
    assert!(files.replaces());
    for wrong in ["", "..", "a/b", "sub", "a\u{202e}b"] {
        files.set_name(wrong);
        assert!(files.wrong_name().is_some(), "{wrong:?}");
        assert_eq!(files.choice(), None, "{wrong:?}");
    }
}

#[test]
fn a_folder_to_look_at_answers_nothing() {
    let marked = Some("b".to_owned());
    let mut files = Files::new(0, Purpose::Look { marked }, "/home");
    answer(&mut files, "/home", &["sub/", "b"]);
    assert_eq!(files.choice(), None);
    let is_marked = |files: &Files, at| {
        files
            .folder
            .rows
            .get(at)
            .is_some_and(|row| files.is_marked(row))
    };
    assert!(is_marked(&files, 1) && !is_marked(&files, 0));
    assert_eq!(files.press(1), Pressed::Opened("/home/b".to_owned()));
    assert_eq!(files.press(0), Pressed::Entered);
}

#[test]
fn the_search_looks_for_every_word() {
    let mut files = files(any(false));
    answer(&mut files, "/home", &["Report May.pdf", "may.txt", "x"]);
    files.search("MAY rep");
    assert_eq!(rows(&files), ["Report May.pdf"]);
    files.search("  ");
    assert_eq!(rows(&files).len(), 3);
}

#[test]
fn an_error_stays_with_its_folder() {
    let mut files = files(any(false));
    answer(&mut files, "/home", &["secret/"]);
    files.press(0);
    files.next();
    files.hear(FolderPage {
        path: "/home/secret".into(),
        error: "Permission denied".into(),
        ..FolderPage::default()
    });
    assert_eq!(files.folder.error.as_deref(), Some("Permission denied"));
    assert_eq!(files.choice(), None, "what cannot be read is not chosen");
    assert_eq!(files.above(), Some("/home"));
}

#[test]
fn places_are_few_and_the_last_is_first() {
    let mut places = Places::default();
    for at in 0..20 {
        places.add(&format!("/{at}"));
    }
    places.add("/15");
    let all: Vec<_> = places.iter().collect();
    assert_eq!(
        all,
        ["/15", "/19", "/18", "/17", "/16", "/14", "/13", "/12"]
    );
}
