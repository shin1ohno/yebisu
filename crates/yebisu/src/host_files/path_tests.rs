use super::{HostPath, PathError, quote};

fn resolved(printed: &str, folder: Option<&str>) -> String {
    HostPath::resolve(printed, folder)
        .unwrap_or_else(|e| panic!("{printed}: {e:?}"))
        .as_str()
        .to_owned()
}

#[test]
fn a_printed_path_starts_where_it_says() {
    let folder = Some("/home/u/proj");
    for (printed, path) in [
        ("docs/plan.md", "/home/u/proj/docs/plan.md"),
        ("./plan.md", "/home/u/proj/plan.md"),
        ("../plan.md", "/home/u/proj/../plan.md"),
        ("/etc//x.md", "/etc/x.md"),
        ("/~/x.md", "/~/x.md"),
        ("~/x.md", "~/x.md"),
        ("~x.md", "/home/u/proj/~x.md"),
    ] {
        assert_eq!(resolved(printed, folder), path);
    }
    assert_eq!(resolved("a.md", Some("~")), "~/a.md");
    assert_eq!(resolved("a.md", Some("/")), "/a.md");
}

#[test]
fn a_relative_path_without_a_known_folder_is_refused() {
    for folder in [None, Some(""), Some("proj")] {
        assert_eq!(
            HostPath::resolve("a.md", folder),
            Err(PathError::NoFolder),
            "{folder:?}"
        );
    }
    let long = "a/".repeat(3000);
    for bad in ["", "a\0b", long.as_str()] {
        assert_eq!(HostPath::resolve(bad, Some("/")), Err(PathError::Invalid));
    }
}

#[test]
fn folders_go_up_and_down() {
    let root = HostPath::resolve("/", None).unwrap_or_else(|e| panic!("{e:?}"));
    let child = root.child("a b").unwrap_or_else(|| panic!("child"));
    assert_eq!((child.as_str(), child.name()), ("/a b", "a b"));
    assert_eq!(child.parent(), Some(root.clone()));
    assert_eq!(root.parent(), None);
    for bad in ["", ".", "..", "a/b", "a\0"] {
        assert_eq!(root.child(bad), None, "{bad:?}");
    }
    let up = |text| {
        HostPath::resolve(text, None)
            .ok()
            .and_then(|path| path.parent())
            .map(|path| path.as_str().to_owned())
    };
    assert_eq!(up("~").as_deref(), Some("~/.."));
    assert_eq!(up("/a/..").as_deref(), Some("/a/../.."));
}

#[test]
fn a_quoted_word_is_one_word() {
    assert_eq!(quote("a'; rm -rf ~ '"), r"'a'\''; rm -rf ~ '\'''");
}
