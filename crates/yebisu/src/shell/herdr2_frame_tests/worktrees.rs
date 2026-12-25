//! herdr-app issue 857 on Herdr 2: linked worktrees stand under their
//! repository's space, once the host said which folder is which.
use super::{
    doc_rows::{readable, session, space, tab},
    *,
};
use crate::{
    app::Smoke,
    core::{Session, SessionInfo, herdr_doc_sync},
    core_mock::Host,
    shell::{
        herdr2_frame::{
            names::{Answer, Names, Tree, answer},
            sidebar::herdr2_hosts,
        },
        sidebar::tests::agent_menu::wait_for,
        single_pane::Mailbox,
    },
};
use gpui::{TestAppContext, px, size};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

const DIGEST: &str = "0123456789abcdef0123456789abcdef";

fn tree(repository: &str, linked: bool) -> Option<Tree> {
    Some(Tree {
        repository: repository.into(),
        linked,
    })
}

/// The rows of document spaces of `(name, repository and linked)`.
fn rows_of(spaces: &[(&str, Option<Tree>)]) -> Vec<(String, bool)> {
    let spaces = spaces.iter().map(|(name, tree)| {
        let mut space = space(&format!("sp-{name}"), name, vec![tab("tb", &["t1"])]);
        space.tree = tree.clone();
        space
    });
    let doc = readable(spaces.collect(), None, &["t9"]);
    let catalog: [SessionInfo; 1] = [session("default", vec![tab("t9", &["t9"])], Some(doc))];
    let state = SidebarState::default();
    let (rows, _) = rows::catalog_content("pro-dev", 1, "default", &catalog, &[], &state);
    rows.into_iter().map(|row| (row.name, row.nested)).collect()
}

fn pairs(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
    let rows = rows.iter();
    rows.map(|(name, nested)| ((*name).to_owned(), *nested))
        .collect()
}

#[test]
fn issue_857_herdr2_worktrees_stand_under_their_repository() {
    let rows = rows_of(&[
        ("wt1", tree("r", true)),
        ("notes", None),
        ("main", tree("r", false)),
        ("other", tree("s", false)),
        ("wt2", tree("r", true)),
    ]);
    // The iPad-only tabs stay last.
    let expected = [
        ("notes", false),
        ("main", false),
        ("wt1", true),
        ("wt2", true),
        ("other", false),
        ("default", false),
    ];
    assert_eq!(rows, pairs(&expected));
}

#[test]
fn issue_857_herdr2_rows_stay_without_one_known_repository_space() {
    let plain = pairs(&[
        ("wt", false),
        ("a", false),
        ("b", false),
        ("default", false),
    ]);
    for trees in [
        [None, None, None],
        [tree("r", true), None, None],
        [tree("r", true), tree("r", false), tree("r", false)],
    ] {
        let [wt, a, b] = trees;
        assert_eq!(rows_of(&[("wt", wt), ("a", a), ("b", b)]), plain);
    }
}

#[test]
fn issue_857_a_note_that_is_not_one_says_nothing() {
    let output = |note: &str| format!("/h\0\0{note}\0/w/a\0/w/a\0/w/b\0/w/b\0").into_bytes();
    let good = answer(&output(&format!("l{DIGEST}")));
    assert_eq!(
        good.trees,
        [(
            "/w/a".into(),
            Tree {
                repository: DIGEST.into(),
                linked: true
            }
        )]
        .into()
    );
    assert!(answer(&output("?")).unsure.contains("/w/a"));
    let long = format!("m{DIGEST}0");
    let odd = format!("m{}", "x".repeat(32));
    for bad in ["m", "", "x\u{1b}[31m", &long, &odd, DIGEST] {
        let answer = answer(&output(bad));
        assert!(
            answer.trees.is_empty() && answer.unsure.is_empty(),
            "{bad:?}"
        );
        assert_eq!(answer.names.len(), 2, "{bad:?}: the names stay");
    }
}

/// One folder whose git hangs is asked about again, and one that takes the
/// whole call down does not keep the others from their answers.
#[test]
fn issue_857_a_folder_that_hangs_costs_the_others_little() {
    let folders = (0..40)
        .map(|n| format!("/w/{n:02}"))
        .collect::<BTreeSet<_>>();
    let hung = "/w/03";
    let mut now = Instant::now();
    let mut names = Names::default();
    let mut calls = 0;
    while names.known().len() < 39 && calls < 20 {
        names.step(&folders, now, |chunk| {
            calls += 1;
            let named = chunk.iter().map(|f| (f.clone(), "n".to_owned()));
            let named = named.collect::<BTreeMap<_, _>>();
            (!named.contains_key(hung)).then_some(named)
        });
        now += Duration::from_secs(31);
    }
    assert_eq!(names.known().len(), 39, "after {calls} calls");
    // Unsure: the name shows, and the repository comes with a later call.
    let one = BTreeSet::from(["/w/a".to_owned()]);
    let named = || BTreeMap::from([("/w/a".to_owned(), "a".to_owned())]);
    let mut names = Names::default();
    names.step(&one, now, |_| {
        let mut answer = Answer::from(named());
        answer.unsure.insert("/w/a".into());
        Some(answer)
    });
    assert_eq!((names.known().len(), names.trees().len()), (1, 0));
    names.step(&one, now, |_| -> Option<Answer> { panic!("too soon") });
    names.step(&one, now + Duration::from_secs(31), |_| {
        let mut answer = Answer::from(named());
        answer
            .trees
            .extend(tree("r", true).map(|tree| ("/w/a".into(), tree)));
        Some(answer)
    });
    assert_eq!(names.trees().len(), 1);
}

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("git: {error}"));
    assert!(done.status.success(), "{args:?}: {done:?}");
}

/// The script's answer for `folders`, with `path` as PATH.
fn asked(folders: &[&Path], path: &str) -> Answer {
    let folders = folders.iter().map(|f| f.display().to_string());
    let script = crate::shell::herdr2_frame::names::command(&folders.collect::<Vec<_>>());
    let done = Command::new("/bin/sh")
        .args(["-c", &script])
        .env("PATH", path)
        .output()
        .unwrap_or_else(|error| panic!("sh: {error}"));
    assert!(done.status.success(), "{done:?}");
    answer(&done.stdout)
}

/// `names.py` itself, on real checkouts and with a git that hangs.
#[test]
fn issue_857_the_script_tells_a_linked_worktree_from_its_main_checkout() -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("yebisu-worktrees-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (main, plain, bin) = (root.join("main"), root.join("plain"), root.join("bin"));
    let (sub, linked) = (main.join("sub"), root.join("linked"));
    for folder in [&sub, &plain, &bin] {
        std::fs::create_dir_all(folder)?;
    }
    git(&main, &["init", "-q"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let at = linked.display().to_string();
    git(&main, &["worktree", "add", "-q", &at]);
    let path = std::env::var("PATH").unwrap_or_default();
    let folders = [main.as_path(), &sub, &linked, &plain, &root.join("gone")];
    let said = asked(&folders, &path);
    assert_eq!(said.names.len(), folders.len());
    assert!(said.unsure.is_empty());
    let of = |folder: &Path| said.trees.get(&folder.display().to_string()).cloned();
    let repository = of(&main).unwrap_or_else(|| panic!("{said:?}")).repository;
    assert_eq!(of(&main), tree(&repository, false));
    assert_eq!(of(&sub), tree(&repository, false));
    assert_eq!(of(&linked), tree(&repository, true));
    assert_eq!((of(&plain), of(&root.join("gone"))), (None, None));
    assert_eq!(said.names[&sub.display().to_string()], "main", "as before");
    // A git that hangs: the script ends in time and says it is not sure.
    let slow = bin.join("git");
    std::fs::write(&slow, "#!/bin/sh\nexec sleep 30\n")?;
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755))?;
    let start = Instant::now();
    let hung = asked(&[main.as_path(); 12], &format!("{}:{path}", bin.display()));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(hung.trees.is_empty());
    assert!(hung.unsure.contains(&main.display().to_string()));
    std::fs::remove_dir_all(&root)
}

/// The whole way: while the host hangs the rows are the document's, input
/// and commands go on, and the answer nests the row; the keyboard follows.
#[gpui::test]
fn issue_857_the_list_does_not_wait_for_the_hosts_folders(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-doc-trees-{}", std::process::id()));
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    let mut doc: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}"));
    // The worktree (beta) stands before its main checkout (alpha).
    if let Some(spaces) = doc["spaces"].as_array_mut() {
        spaces.reverse();
    }
    host.doc().set_silent(doc);
    let (entered, asked) = mpsc::channel();
    let (release, wait) = mpsc::channel::<()>();
    let ask = Box::new(move |_: &str, folders: &[String], _: &dyn Fn() -> bool| {
        let _ = entered.send(folders.to_vec());
        let _ = wait.recv();
        let names = folders.iter().map(|f| (f.clone(), "beta".to_owned()));
        let mut answer = Answer::from(names.collect::<BTreeMap<_, _>>());
        for folder in folders {
            let tree = tree("r", folder.ends_with("beta"));
            answer.trees.extend(tree.map(|tree| (folder.clone(), tree)));
        }
        Some(answer)
    });
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        this.terminal.live = crate::live::Live::default();
        let session = Session::start_doc(
            "pro-dev".into(),
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            Some(root.clone()),
            Mailbox::detached(),
            herdr_doc_sync::DocPlan {
                source: herdr_doc_sync::DocSource::CoreAsking(ask),
                period: Duration::from_millis(200),
            },
        );
        this.terminal.core = Some(session.unwrap_or_else(|e| panic!("start: {e}")));
    });
    let rows = |this: &Smoke| {
        let hosts = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden);
        let spaces = hosts.into_iter().flat_map(|host| host.spaces);
        spaces.map(|row| (row.name, row.nested)).collect::<Vec<_>>()
    };
    let folders = asked.recv_timeout(Duration::from_secs(10));
    let folders = folders.unwrap_or_else(|e| panic!("asked: {e}"));
    assert_eq!(folders.len(), 2, "a named space's folder too: {folders:?}");
    wait_for(&view, cx, "the rows before any answer", |this| {
        rows(this) == pairs(&[("beta", false), ("Build", false)])
    });
    // The document's own thread writes while the host still hangs.
    view.update(cx, |this, _| {
        this.try_core_command(crate::core::Command::NewTab)
            .unwrap_or_else(|e| panic!("send: {e}"));
    });
    wait_for(&view, cx, "a new tab", |this| this.core_tabs().len() == 2);
    drop(release);
    wait_for(&view, cx, "the worktree under its repository", |this| {
        rows(this) == pairs(&[("Build", false), ("beta", true)])
    });
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let (build, beta) = (
        "sidebar-core-space-pro-dev-default\0sp00000000000000000000000000000015",
        "sidebar-core-space-pro-dev-default\0sp00000000000000000000000000000016",
    );
    cx.simulate_keystrokes("cmd-shift-l up");
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("sidebar-cursor"), cx.debug_bounds(build));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let on = cx.debug_bounds("sidebar-cursor");
    assert!(on.is_some());
    assert_eq!(on, cx.debug_bounds(beta), "the row below is the drawn one");
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
    let _ = std::fs::remove_dir_all(root);
}
