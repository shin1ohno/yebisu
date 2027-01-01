use super::*;
use crate::shell::{
    herdr2_frame::new_space::{Chooser, HostName, make_host},
    shared_doc_rig::{Shared, block, redraw, tab},
};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// What the host answers, in turn, and each command it got.
type Fake = Arc<Mutex<(VecDeque<Result<Vec<u8>, String>>, Vec<String>)>>;

fn ok(path: &str, folders: &[&str]) -> Result<Vec<u8>, String> {
    let fields = ["ok", path, "/home/u"]
        .into_iter()
        .chain(folders.iter().copied());
    Ok(fields
        .flat_map(|field| format!("{field}\0").into_bytes())
        .collect())
}

/// New space open on the connected host, with a host that answers `answers`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    answers: Vec<Result<Vec<u8>, String>>,
) -> (Shared, Fake, &'a mut VisualTestContext) {
    let doc = json!({"spaces": [{"id": "s1", "name": "One", "folder": "/src/api",
        "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, name, doc, &["t1"]);
    let fake: Fake = Arc::new(Mutex::new((answers.into(), Vec::new())));
    let asked = fake.clone();
    shared.view.update(cx, |this, cx| {
        this.shell.worktree.run = Some(Arc::new(move |_, command| {
            let mut fake = asked.lock().map_err(|e| e.to_string())?;
            fake.1.push(command.to_owned());
            fake.0
                .pop_front()
                .unwrap_or_else(|| Err("asked too often".into()))
        }));
        this.open_new_space(cx);
        let mut chooser = Chooser::new(vec![make_host(
            HostName::new(name),
            vec![HerdrKind::Herdr1, HerdrKind::Herdr2],
        )]);
        chooser.focus = Some(cx.focus_handle());
        chooser.select_host(0);
        this.shell.herdr2.new_space = Some(chooser);
        cx.notify();
    });
    redraw(cx);
    (shared, fake, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
    redraw(cx);
}

fn shown(
    shared: &Shared,
    cx: &mut VisualTestContext,
) -> (Option<String>, Vec<String>, Option<String>) {
    shared.view.read_with(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref();
        let folders = &chooser.unwrap_or_else(|| panic!("closed")).folders;
        let rows = folders.at.as_ref().map(|at| at.folders.clone());
        (
            folders.chosen().map(str::to_owned),
            rows.unwrap_or_default(),
            folders.error.clone(),
        )
    })
}

#[gpui::test]
fn issue_1260_browse_lists_folders_and_says_when_there_are_none(cx: &mut TestAppContext) {
    let (shared, fake, cx) = open(
        cx,
        "browse",
        vec![
            ok("/home/u", &["src", "docs"]),
            Ok(b"error\0permission denied\0".to_vec()),
            ok("/home/u/src", &[]),
        ],
    );
    assert!(
        cx.debug_bounds("new-space-in-0").is_none(),
        "only when asked"
    );
    click(cx, "new-space-folder-0");
    let rows = vec!["src".to_owned(), "docs".to_owned()];
    assert_eq!(
        shown(&shared, cx),
        (Some("/home/u".into()), rows.clone(), None)
    );
    for id in ["new-space-in-0", "new-space-in-1", "new-space-recent-0"] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    click(cx, "new-space-in-1");
    let denied = Some("permission denied".to_owned());
    assert_eq!(shown(&shared, cx), (Some("/home/u".into()), rows, denied));
    assert!(cx.debug_bounds("new-space-folder-error").is_some());
    assert!(cx.debug_bounds("new-space-empty").is_none());
    click(cx, "new-space-in-0");
    assert_eq!(
        shown(&shared, cx),
        (Some("/home/u/src".into()), vec![], None)
    );
    assert!(cx.debug_bounds("new-space-empty").is_some());
    let asked = fake.lock().map(|fake| fake.1.clone()).unwrap_or_default();
    assert_eq!(
        asked,
        ["", "/home/u/docs", "/home/u/src"].map(|path| LIST.command(&[path]))
    );
    click(cx, "new-space-create-0");
    shared.until(cx, "the space", |_| {
        shared.doc()["spaces"].as_array().map(Vec::len) == Some(2)
    });
    assert_eq!(shared.doc()["spaces"][1]["folder"], json!("/home/u/src"));
}

/// A folder of another space, a typed path, and no choice again.
#[gpui::test]
fn issue_1901_a_new_space_takes_a_recent_or_a_typed_folder(cx: &mut TestAppContext) {
    let (shared, fake, cx) = open(
        cx,
        "recent",
        vec![
            ok("/home/u", &[]),
            ok("/src/api", &["v1"]),
            ok("/srv/app", &[]),
        ],
    );
    click(cx, "new-space-folder-0");
    click(cx, "new-space-recent-0");
    assert_eq!(shown(&shared, cx).0.as_deref(), Some("/src/api"));
    let field = shared.view.update(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref();
        chooser.and_then(|chooser| chooser.folders.path.clone())
    });
    let field = field.unwrap_or_else(|| panic!("no path field"));
    cx.update(|window, cx| {
        field.update(cx, |field, _| field.set_text("/srv/app".into()));
        let focus = field.read(cx).focus_handle();
        focus.focus(window, cx);
    });
    redraw(cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(shown(&shared, cx).0.as_deref(), Some("/srv/app"));
    let last = fake.lock().map(|fake| fake.1.last().cloned());
    assert_eq!(last.ok().flatten(), Some(LIST.command(&["/srv/app"])));
    redraw(cx);
    click(cx, "new-space-folder-0");
    shared.view.read_with(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref();
        let command = chooser.map(|chooser| chooser.command(7));
        assert!(matches!(
            command,
            Some(crate::core::Command::NewDocSpace(7))
        ));
    });
}

/// Create after a path was typed without Return: that folder is read and
/// shown first, and nothing starts in the one shown before.
#[gpui::test]
fn issue_1901_a_typed_folder_is_shown_before_a_space_starts_in_it(cx: &mut TestAppContext) {
    let (shared, fake, cx) = open(
        cx,
        "typed",
        vec![
            ok("/home/u", &["src"]),
            Ok(b"error\0No such file or directory\0".to_vec()),
            ok("/srv/app", &[]),
        ],
    );
    click(cx, "new-space-folder-0");
    let kind = |cx: &mut VisualTestContext, text: &str| {
        shared.view.update(cx, |this, cx| {
            let chooser = this.shell.herdr2.new_space.as_ref();
            let field = chooser.and_then(|chooser| chooser.folders.path.clone());
            let field = field.unwrap_or_else(|| panic!("no path field"));
            field.update(cx, |field, _| field.set_text(text.into()));
        });
        redraw(cx);
    };
    let spaces = |shared: &Shared| shared.doc()["spaces"].as_array().map(Vec::len);
    kind(cx, "/srv/ap");
    click(cx, "new-space-create-0");
    let gone = Some("No such file or directory".to_owned());
    assert_eq!(shown(&shared, cx).2, gone, "the sheet stays and says why");
    kind(cx, "/srv/app");
    click(cx, "new-space-create-0");
    assert_eq!(shown(&shared, cx).0.as_deref(), Some("/srv/app"));
    assert!(shared.host.doc().runs().is_empty());
    assert_eq!(spaces(&shared), Some(1));
    click(cx, "new-space-create-0");
    shared.until(cx, "the space", |_| spaces(&shared) == Some(2));
    assert_eq!(shared.doc()["spaces"][1]["folder"], json!("/srv/app"));
    let asked = fake.lock().map(|fake| fake.1.len());
    assert_eq!(asked.ok(), Some(3));
}

/// The script on a real shell.
#[test]
fn issue_1260_the_host_lists_its_folders() {
    let home = std::env::temp_dir().join(format!("yebisu-folders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for folder in ["src/b c", "src/A'$(x)", "src/.hidden", "empty"] {
        std::fs::create_dir_all(home.join(folder)).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(home.join("src/file"), "").unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink(home.join("empty"), home.join("src/link"))
        .unwrap_or_else(|e| panic!("{e}"));
    let list = |path: &str| {
        let mut process = std::process::Command::new("sh");
        process
            .args(["-c", &LIST.command(&[path])])
            .env("HOME", &home);
        let done = process.output().unwrap_or_else(|e| panic!("sh: {e}"));
        listing(LIST.answer(&done.stdout))
    };
    let at = home.to_string_lossy().into_owned();
    for asked in ["src", "~/src/", &format!("{at}/empty/../src")] {
        let found = list(asked).unwrap_or_else(|e| panic!("{asked}: {e}"));
        assert_eq!((found.path, found.home), (format!("{at}/src"), at.clone()));
        assert_eq!(found.folders, ["A'$(x)", "b c", "link"]);
    }
    assert_eq!(list("").map(|found| found.path), Ok(at.clone()));
    assert_eq!(list("empty").map(|found| found.folders), Ok(Vec::new()));
    assert_eq!(list("gone"), Err("No such file or directory".into()));
    assert_eq!(list("src/file"), Err("Not a directory".into()));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn paths_are_shown_and_followed_as_a_person_reads_them() {
    assert_eq!(short("/home/u/src", "/home/u"), "~/src");
    assert_eq!(short("/home/user", "/home/u"), "/home/user");
    assert_eq!(short("/etc", "/"), "/etc");
    let long = format!("/srv/{}", "deep/".repeat(60));
    assert_eq!(short(&long, "/home/u"), long);
    assert_eq!(parent("/home/u").as_deref(), Some("/home"));
    assert_eq!(parent("/home").as_deref(), Some("/"));
    assert_eq!(parent("/"), None);
    assert_eq!(join("/", "etc"), "/etc");
}
