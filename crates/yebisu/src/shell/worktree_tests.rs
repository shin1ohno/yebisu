use super::*;
use crate::shell::{
    shared_doc_rig::{Shared, block, redraw, tab},
    sidebar::long_press::PressedRow,
};
use gpui::{Modifiers, TestAppContext, point, px};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::Command as Process,
};

/// A home folder with the repository `src/app`: it ignores `.env`,
/// `.env.local`, `secret/` and `build/`, and `.worktreeinclude` names the
/// first three. The branch `fix/ime` has an `.env.local` of its own.
struct Host {
    home: PathBuf,
}

impl Host {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("yebisu-tree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let host = Self { home };
        std::fs::create_dir_all(host.repo().join("secret")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(host.repo().join("build")).unwrap_or_else(|e| panic!("{e}"));
        host.write(".gitignore", ".env\n.env.local\nsecret/\nbuild/\n");
        host.write(
            ".worktreeinclude",
            "# for new checkouts\n.env\n.env.local\nsecret/\nnotes\n",
        );
        host.git(&["init", "-q", "-b", "main"]);
        host.git(&["add", ".gitignore", ".worktreeinclude"]);
        host.git(&["commit", "-q", "-m", "first"]);
        host.git(&["checkout", "-q", "-b", "fix/ime"]);
        host.write(".env.local", "KEEP");
        host.git(&["add", "-f", ".env.local"]);
        host.git(&["commit", "-q", "-m", "its own"]);
        host.git(&["checkout", "-q", "main"]);
        host.write(".env.local", "MINE");
        host.write(".env", "A=1");
        host.write("secret/k'ey \u{2019}.json", "{}");
        host.write("build/big", "x");
        host.write("notes", "named, but git would show it");
        host
    }

    fn repo(&self) -> PathBuf {
        self.home.join("src/app")
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.repo().join(file), text).unwrap_or_else(|e| panic!("{file}: {e}"));
    }

    fn env<'a>(&self, process: &'a mut Process) -> &'a mut Process {
        process
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
    }

    fn git(&self, words: &[&str]) {
        let mut process = Process::new("git");
        let process = self.env(process.arg("-C").arg(self.repo()).args(words));
        let done = process.output().unwrap_or_else(|e| panic!("git: {e}"));
        assert!(done.status.success(), "{words:?}: {done:?}");
    }

    /// The command as SSH gives it to the login shell.
    fn run(&self, command: &str) -> Vec<u8> {
        let mut process = Process::new("sh");
        let done = self.env(process.args(["-c", command])).output();
        done.unwrap_or_else(|e| panic!("sh: {e}")).stdout
    }

    fn make(&self, branch: &str) -> Made {
        parse(&self.run(&command(&self.repo().to_string_lossy(), branch)))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn read(folder: &str, file: &str) -> Option<String> {
    std::fs::read_to_string(Path::new(folder).join(file)).ok()
}

#[test]
fn issue_1107_a_new_worktree_gets_the_ignored_files_it_names() {
    let host = Host::new("copies");
    let Made::Worktree { folder, missing } = host.make("fix/ime") else {
        panic!("no worktree");
    };
    assert!(missing.is_empty(), "{missing:?}");
    let tail = Path::new(&folder).strip_prefix(&host.home);
    assert_eq!(tail.ok(), Some(Path::new(".herdr/worktrees/app/fix-ime")));
    assert_eq!(read(&folder, ".env").as_deref(), Some("A=1"));
    let key = "secret/k'ey \u{2019}.json";
    assert_eq!(read(&folder, key).as_deref(), Some("{}"));
    // What the checkout has is kept; what is not named, or not ignored, or
    // not both, stays behind.
    assert_eq!(read(&folder, ".env.local").as_deref(), Some("KEEP"));
    assert_eq!(read(&folder, "build/big"), None);
    assert_eq!(read(&folder, "notes"), None);
    // From inside a worktree the main checkout is still the source, and a
    // branch that is not there yet is made.
    let made = parse(&host.run(&command(&folder, "new")));
    let Made::Worktree { folder: second, .. } = made else {
        panic!("{made:?}");
    };
    assert_eq!(read(&second, ".env").as_deref(), Some("A=1"));
    assert_eq!(read(&second, ".env.local").as_deref(), Some("MINE"));
    // A name in use, no branch name, and a folder that is no repository.
    for made in [
        host.make("new"),
        host.make("-f"),
        parse(&host.run(&command(&host.home.to_string_lossy(), "x"))),
    ] {
        assert!(
            matches!(&made, Made::Refused(why) if !why.is_empty()),
            "{made:?}"
        );
    }
}

#[test]
fn issue_1107_a_file_that_cannot_be_copied_is_named_and_the_worktree_stays() {
    let host = Host::new("unreadable");
    // Root reads any file, so the copy fails on its other side: the branch
    // has a file where the main checkout now has a folder.
    host.write("local", "a file");
    host.git(&["add", "local"]);
    host.git(&["commit", "-q", "-m", "second"]);
    std::fs::remove_file(host.repo().join("local")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir(host.repo().join("local")).unwrap_or_else(|e| panic!("{e}"));
    host.write("local/token", "x");
    host.write(".gitignore", ".env\nsecret/\nlocal/\n");
    host.write(".worktreeinclude", ".env\nsecret/\nlocal/\n");
    let Made::Worktree { folder, missing } = host.make("copy") else {
        panic!("no worktree");
    };
    assert_eq!(missing, ["local/token"]);
    assert_eq!(read(&folder, "local").as_deref(), Some("a file"));
    assert_eq!(read(&folder, ".env").as_deref(), Some("A=1"));
    assert!(
        read(&folder, "secret/k'ey \u{2019}.json").is_some(),
        "the rest is copied"
    );
}

/// Someone else's branch may hold a link where the main checkout has a
/// folder of ignored files: nothing is written through it.
#[test]
fn issue_1107_no_file_is_copied_out_of_the_new_checkout() {
    let host = Host::new("links");
    let outside = host.home.join("outside");
    std::fs::create_dir(&outside).unwrap_or_else(|e| panic!("{e}"));
    host.git(&["checkout", "-q", "-b", "theirs"]);
    let link = |to: &Path, name: &str| {
        std::os::unix::fs::symlink(to, host.repo().join(name)).unwrap_or_else(|e| panic!("{e}"));
    };
    link(&outside, "local");
    link(Path::new("../../../../outside"), "near");
    host.git(&["add", "local", "near"]);
    host.git(&["commit", "-q", "-m", "links"]);
    host.git(&["checkout", "-q", "main"]);
    for folder in ["local/deep", "near"] {
        std::fs::create_dir_all(host.repo().join(folder)).unwrap_or_else(|e| panic!("{e}"));
    }
    for file in ["local/token", "local/deep/token", "near/token"] {
        host.write(file, "x");
    }
    host.write(".gitignore", ".env\nlocal/\nnear/\n");
    host.write(".worktreeinclude", ".env\nlocal/\nnear/\n");
    let Made::Worktree { folder, missing } = host.make("theirs") else {
        panic!("no worktree");
    };
    assert_eq!(missing, ["local/deep/token", "local/token", "near/token"]);
    let mut left = std::fs::read_dir(&outside).unwrap_or_else(|e| panic!("{e}"));
    assert!(left.next().is_none(), "written outside the checkout");
    assert_eq!(read(&folder, ".env").as_deref(), Some("A=1"));
}

#[test]
fn an_answer_that_is_no_answer_is_a_refusal() {
    for output in [
        "",
        "ok\0",
        "ok\0relative\0",
        "ok\0/a",
        "error\0",
        "motd\0ok\0/a\0",
        "ok\0/a\u{1b}]0;x\0",
    ] {
        assert!(
            matches!(parse(output.as_bytes()), Made::Refused(_)),
            "{output:?}"
        );
    }
    assert_eq!(folder_name("feat/a b"), "feat-a-b");
    assert_eq!(folder_name("機能/日本語入力"), "機能-日本語入力");
    assert_eq!(folder_name("../.."), "branch");
    let hostile = command("/it's $(x)", "`y`");
    assert!(!hostile.contains("$(x)") && !hostile.contains("`y`"));
}

/// From the space's menu to the open space, with what was not copied.
#[gpui::test]
fn issue_1107_new_worktree_opens_as_a_space(cx: &mut TestAppContext) {
    let host = "worktree-host";
    let doc = json!({"spaces": [{"id": "s1", "name": "app", "folder": "/src/app",
        "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1"]);
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = asked.clone();
    shared.view.update(cx, |this, cx| {
        this.shell.worktree.run = Some(Arc::new(move |host, command| {
            let mut asked = record.lock().map_err(|e| e.to_string())?;
            asked.push((host.to_owned(), command.to_owned()));
            Ok(b"ok\0/home/me/.herdr/worktrees/app/fix\0.env\0".to_vec())
        }));
        let row = PressedRow::Space {
            host: host.into(),
            id: "default\0s1".into(),
            name: "app".into(),
        };
        this.sidebar_long_press(row, point(px(60.), px(60.)));
        cx.notify();
    });
    redraw(cx);
    let item = cx.debug_bounds("space-new-worktree");
    let item = item.unwrap_or_else(|| panic!("New worktree is not in the menu"));
    cx.simulate_click(item.center(), Modifiers::none());
    cx.run_until_parked();
    shared.view.update_in(cx, |this, window, cx| {
        this.submit_prompt(window, cx);
        assert!(this.input_modal(), "a branch is needed");
        this.type_in_prompt(0, "fix", cx);
        this.submit_prompt(window, cx);
        assert!(!this.input_modal());
    });
    cx.run_until_parked();
    let sent = asked.lock().map(|asked| asked.clone()).unwrap_or_default();
    assert_eq!(sent, [(host.to_owned(), command("/src/app", "fix"))]);
    shared.until(cx, "the space", |_| {
        shared.doc()["spaces"].as_array().map(Vec::len) == Some(2)
    });
    assert_eq!(
        shared.doc()["spaces"][1]["folder"],
        json!("/home/me/.herdr/worktrees/app/fix")
    );
    shared.view.read_with(cx, |this, _| {
        let said = this
            .notifications
            .visible_status_at(std::time::Instant::now());
        assert!(said.contains("not copied: .env"), "{said}");
    });
}
