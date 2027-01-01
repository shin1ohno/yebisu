use super::{Kind, Listing};
use crate::host_files::{Error, HostPath, script, test_support::Host};

fn list(host: &Host, path: &HostPath) -> Listing {
    let output = host.sh(&script::list(path));
    script::answer(output.code, output.bytes)
        .and_then(|bytes| Listing::parse(&bytes))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn names(listing: &Listing) -> Vec<&str> {
    listing
        .entries
        .iter()
        .map(|entry| entry.shown.as_str())
        .collect()
}

#[test]
fn issue_73_names_git_ignores_are_left_out() {
    let host = Host::new("ignored");
    host.git("", &["init", "-q"]);
    host.write(".gitignore", "build/\nnode_modules\n*.log\n!keep.log\n");
    for file in [
        "src/main.rs",
        "build/a.o",
        "node_modules/x/i.js",
        "README.md",
        "a.log",
        "keep.log",
        "src/build/b.o",
        "src/:(glob)x",
    ] {
        host.write(file, "x");
    }
    let root = list(&host, &host.path(""));
    assert_eq!(names(&root), ["src", ".gitignore", "keep.log", "README.md"]);
    assert_eq!((root.ignored, root.cut), (3, false));
    let inner = list(&host, &host.path("src"));
    assert_eq!(names(&inner), [":(glob)x", "main.rs"]);
    // The same names where no repository says what to ignore.
    let plain = Host::new("plain");
    plain.write("build/a.o", "x");
    plain.write(".gitignore", "build/\n");
    assert_eq!(
        names(&list(&plain, &plain.path(""))),
        ["build", ".gitignore"]
    );
}

#[test]
fn hostile_names_are_listed_and_never_run() {
    let host = Host::new("names");
    let odd = [
        "-rf",
        "$(touch pwned)",
        "a\nb",
        "`touch pwned`",
        "*",
        "é'\"",
        "...",
        "!",
        "(",
        "=",
    ];
    for name in odd {
        host.write(name, "x");
    }
    std::os::unix::fs::symlink("nowhere", host.0.join("dangling"))
        .unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink("/", host.0.join("root")).unwrap_or_else(|e| panic!("{e}"));
    let listing = list(&host, &host.path(""));
    assert_eq!(listing.entries.len(), odd.len() + 2);
    let entry = |shown: &str| {
        let found = listing.entries.iter().find(|entry| entry.shown == shown);
        found.unwrap_or_else(|| panic!("{shown}")).clone()
    };
    assert_eq!(entry("a\u{fffd}b").name.as_deref(), Some("a\nb"));
    assert_eq!(entry("dangling").kind, Kind::Other);
    assert_eq!(entry("root").kind, Kind::Folder);
    assert!(!host.0.join("pwned").exists());
}

#[test]
fn a_full_folder_is_cut_and_an_answer_cut_short_is_refused() {
    let host = Host::new("full");
    for index in 0..script::MAX_NAMES + 5 {
        host.write(&format!("f{index}"), "");
    }
    let listing = list(&host, &host.path(""));
    assert_eq!(
        (listing.entries.len(), listing.cut),
        (script::MAX_NAMES, true)
    );
    assert_eq!(Listing::parse(b"fa\0fb"), Err(Error::Host));
    let none = host.sh(&script::list(&host.path("f1")));
    assert_eq!(script::answer(none.code, none.bytes), Err(Error::Special));
}

/// git waits for ever at a FIFO that a repository has for a list of ignored
/// names. The names are there all the same.
#[test]
fn a_fifo_for_the_ignored_names_does_not_hold_the_list() {
    let host = Host::new("fifo-ignore");
    host.git("", &["init", "-q"]);
    host.write("a.md", "a");
    host.write("in/b.md", "b");
    let fifo = std::process::Command::new("mkfifo")
        .arg(host.0.join(".gitignore"))
        .status();
    assert!(fifo.is_ok_and(|status| status.success()));
    for (folder, expected) in [("", &["in", ".gitignore", "a.md"][..]), ("in", &["b.md"])] {
        let started = std::time::Instant::now();
        let listing = list(&host, &host.path(folder));
        assert_eq!(names(&listing), expected);
        assert!(started.elapsed() < std::time::Duration::from_secs(8));
    }
}
