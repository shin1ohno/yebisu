//! The saved groups: what a restart of the app reads back.
use super::*;
use crate::{Result, app::Smoke};
use gpui::{AppContext as _, TestAppContext};
use identity::{MAX_TEXT, Mark, Seen};
use std::{fs, path::PathBuf};

const FILE: &str = "yebisu-space-groups.json";

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-groups-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

fn sample() -> Book {
    let mut members = herdr1_spaces(&shown("b", &[("w1", "api", true), ("w2", "main", false)]));
    members.push(space("b", "w3"));
    members.push(Member {
        id: "default\0sp1".into(),
        mark: Mark::Herdr2 { core: None },
    });
    members.push(Member {
        id: "setup".into(),
        mark: Mark::Herdr2 {
            core: Some("core".into()),
        },
    });
    let (groups, _) = work(members);
    groups.book.into_inner()
}

#[test]
fn issue_1136_groups_names_and_folds_survive_an_app_restart() -> Result<()> {
    let root = root("restart");
    assert_eq!(Book::load(&root)?, Book::default(), "no file yet");
    let mut book = sample();
    let demo = yebisu_parity::demo::HOST;
    assert!(book.create(demo, space("b", "w1")).is_ok());
    book.save(&root)?;
    let read = Book::load(&root)?;
    assert!(read.groups(demo).is_empty(), "the demo leaves nothing");
    let [group] = read.groups(HOST) else {
        panic!("one group was saved");
    };
    assert_eq!((group.name.as_str(), group.folded), ("Work", true));
    assert_eq!(group.members, book.groups(HOST)[0].members);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn issue_1136_an_unreadable_file_is_kept_aside() -> Result<()> {
    let root = root("broken");
    fs::create_dir_all(&root)?;
    for broken in ["{", "[]", r#"{"version":9,"hosts":[]}"#] {
        fs::write(root.join(FILE), broken)?;
        assert_eq!(Book::load(&root)?, Book::default());
        let aside = root.join("yebisu-space-groups.unreadable.json");
        assert_eq!(fs::read_to_string(&aside)?, broken);
        fs::remove_file(aside)?;
        sample().save(&root)?;
        assert_eq!(Book::load(&root)?.groups(HOST).len(), 1);
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn issue_1136_no_older_unreadable_copy_is_overwritten() -> Result<()> {
    let root = root("copies");
    fs::create_dir_all(&root)?;
    for broken in ["first", "second", "third", "fourth", "fifth"] {
        fs::write(root.join(FILE), broken)?;
        assert_eq!(Book::load(&root)?, Book::default());
    }
    let mut kept = Vec::new();
    for file in fs::read_dir(&root)? {
        let path = file?.path();
        if path != root.join(FILE) {
            kept.push(fs::read_to_string(path)?);
        }
    }
    kept.sort();
    assert_eq!(kept, ["first", "second", "third"]);
    sample().save(&root)?;
    assert_eq!(
        Book::load(&root)?.groups(HOST).len(),
        1,
        "groups still work"
    );
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn issue_1136_one_bad_record_costs_only_itself() -> Result<()> {
    let root = root("record");
    fs::create_dir_all(&root)?;
    let good = |id: &str| serde_json::json!({"herdr": 1, "id": id, "boot": "b"});
    let document = serde_json::json!({"version": 1, "hosts": [
        {"host": HOST, "groups": [
            {"name": "Work", "folded": true, "spaces": [good("w1"), {"herdr": 7}, good("w2")]},
            {"name": 5, "spaces": [good("w3")]},
            {"name": "Lost", "spaces": [{"herdr": 1, "id": "w4"}]},
            "group",
        ]},
        {"host": "other", "groups": 3},
        {"groups": []},
        {"host": "mini", "groups": [{"name": "Play", "spaces": [good("w9")]}]},
    ]});
    fs::write(root.join(FILE), document.to_string())?;
    let book = Book::load(&root)?;
    let read = |host: &str| {
        let groups = book.groups(host).iter();
        let ids = |g: &Group| g.members.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        groups.map(|g| (g.name.clone(), ids(g))).collect::<Vec<_>>()
    };
    assert_eq!(
        read(HOST),
        [("Work".into(), vec!["w1".into(), "w2".into()])]
    );
    assert_eq!(read("mini"), [("Play".into(), vec!["w9".into()])]);
    assert_eq!(book.hosts.len(), 2);
    assert!(root.join(FILE).exists(), "the file was not set aside");
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn issue_1136_the_longest_groups_still_fit_the_file() -> Result<()> {
    let root = root("longest");
    let long = "\"".repeat(MAX_TEXT);
    let mut book = Book::default();
    for n in 0..MAX_MEMBERS {
        let id = format!("{n:03}{}", "\"".repeat(MAX_TEXT - 3));
        let member = Member {
            id,
            mark: Mark::Herdr1 {
                boot: long.clone(),
                seen: Some(Seen::Checkout {
                    repo: long.clone(),
                    branch: long.clone(),
                }),
            },
        };
        let host = format!("host-{}", n % 16);
        assert!(book.create(&host, member).is_ok());
    }
    book.save(&root)?;
    assert_eq!(Book::load(&root)?.members(), MAX_MEMBERS);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[gpui::test]
fn issue_1136_changes_are_written_and_a_deleted_host_takes_its_groups(cx: &mut TestAppContext) {
    let root = root("app");
    sample().save(&root).unwrap_or_else(|e| panic!("{e}"));
    let saved = || {
        let book = Book::load(&root).unwrap_or_else(|e| panic!("{e}"));
        let groups = book.groups(HOST).iter();
        groups
            .map(|g| (g.name.clone(), g.folded))
            .collect::<Vec<_>>()
    };
    let start = |cx: &mut TestAppContext| {
        let view = cx.new(Smoke::new);
        view.update(cx, |this, cx| {
            this.load_space_groups(Some(root.clone()), cx)
        });
        view
    };
    let view = start(cx);
    // Before the file is read nothing can change.
    assert!(!view.read_with(cx, |this, _| this.shell.sidebar.groups.store.editable()));
    cx.run_until_parked();
    let id = view.read_with(cx, |this, _| {
        assert!(this.shell.sidebar.groups.store.editable());
        this.shell.sidebar.groups.book.borrow().groups(HOST)[0].id
    });
    // Two changes before the first write ends: the newest is on disk.
    view.update(cx, |this, cx| {
        this.toggle_space_group(id, false, cx);
        this.commit_group_name(id, "Play", cx);
    });
    cx.run_until_parked();
    assert_eq!(saved(), [("Play".to_owned(), false)]);

    // Deleted while the file is still being read, then never seen again.
    let view = start(cx);
    view.update(cx, |this, cx| this.forget_sidebar_host(HOST, cx));
    cx.run_until_parked();
    assert_eq!(saved(), []);
    let _ = fs::remove_dir_all(&root);
}
