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
    sync::Arc,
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
        std::fs::create_dir_all(&home).unwrap_or_else(|e| panic!("{e}"));
        // As git and the script say it: a Mac's temporary folder is a link.
        let home = home.canonicalize().unwrap_or_else(|e| panic!("{e}"));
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

    fn plan(&self, folder: &str, branch: &str) -> Result<Planned, String> {
        parse_plan(&self.run(&command(folder, branch, None)), branch)
    }

    /// Asks, then makes what was answered.
    fn make_in(&self, folder: &str, branch: &str) -> Made {
        match self.plan(folder, branch) {
            Ok(planned) => parse(&self.run(&command(folder, branch, Some(&planned)))),
            Err(why) => Made::Refused(why),
        }
    }

    fn make(&self, branch: &str) -> Made {
        self.make_in(&self.repo().to_string_lossy(), branch)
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
    let made = host.make_in(&folder, "new");
    let Made::Worktree { folder: second, .. } = made else {
        panic!("{made:?}");
    };
    assert_eq!(read(&second, ".env").as_deref(), Some("A=1"));
    assert_eq!(read(&second, ".env.local").as_deref(), Some("MINE"));
    // A name in use, no branch name, and a folder that is no repository.
    for made in [
        host.make("new"),
        host.make("-f"),
        host.make_in(&host.home.to_string_lossy(), "x"),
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
    let hostile = command("/it's $(x)", "`y`", None);
    assert!(!hostile.contains("$(x)") && !hostile.contains("`y`"));
}

/// The question makes nothing, the answer is what is then made, and a
/// repository that changed in between is asked about again.
#[test]
fn issue_1107_the_host_says_what_it_would_make_and_makes_only_that() {
    let host = Host::new("plan");
    let repo = host.repo().to_string_lossy().into_owned();
    let made = host.home.join(".herdr");
    let known = host
        .plan(&repo, "fix/ime")
        .unwrap_or_else(|e| panic!("{e}"));
    let new = host.plan(&repo, "new").unwrap_or_else(|e| panic!("{e}"));
    assert!(!made.exists(), "a question makes no folder");
    let at = |name: &str| {
        let at = made.join("worktrees/app").join(name);
        at.to_string_lossy().into_owned()
    };
    assert_eq!(known.folder, at("fix-ime"));
    let git = format!("git -C {repo} worktree add");
    assert_eq!(known.line(), format!("{git} {} fix/ime", at("fix-ime")));
    assert_eq!(new.line(), format!("{git} -b new {}", at("new")));
    // Someone makes the branch meanwhile: the command shown is not the one
    // that would run.
    host.git(&["branch", "new"]);
    let refused = parse(&host.run(&command(&repo, "new", Some(&new))));
    assert_eq!(
        refused,
        Made::Refused("The repository changed; check again".into())
    );
    assert!(!made.exists());
    // What the sheet could not show whole is no plan.
    for answer in [
        "plan\0/src/app\0/w/\u{202e}ppa\0new\0",
        "plan\0/src/app\0/w/a\nb\0new\0",
        "plan\0src\0/w/a\0new\0",
        "plan\0/src/app\0/w/a\0",
        "ok\0/w/a\0",
        "",
    ] {
        assert!(parse_plan(answer.as_bytes(), "new").is_err(), "{answer:?}");
    }
    assert!(parse_plan(b"plan\0/src\0/w/a\0new\0", "a\u{200b}b").is_err());
}

type Asked = Arc<std::sync::Mutex<Vec<(String, String)>>>;

const MADE: &str = "/home/me/.herdr/worktrees/app/fix";

fn planned() -> Planned {
    let answer = format!("plan\0/src/app\0{MADE}\0new\0");
    parse_plan(answer.as_bytes(), "fix").unwrap_or_else(|e| panic!("{e}"))
}

/// A window on the space `app`, its host answering `made` when asked to
/// make, and New worktree… open from the space's menu.
fn sheet<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    made: Result<Vec<u8>, String>,
) -> (Shared, Asked, &'a mut gpui::VisualTestContext) {
    let doc = json!({"spaces": [{"id": "s1", "name": "app", "folder": "/src/app",
        "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1"]);
    let asked = Asked::default();
    let record = asked.clone();
    shared.view.update(cx, |this, cx| {
        this.shell.worktree.run = Some(Arc::new(move |host, line| {
            let mut asked = record.lock().map_err(|e| e.to_string())?;
            asked.push((host.to_owned(), line.to_owned()));
            if line == command("/src/app", "fix", Some(&planned())) {
                return made.clone();
            }
            Ok(format!("plan\0/src/app\0{MADE}\0new\0").into_bytes())
        }));
        let row = PressedRow::Space {
            host: host.into(),
            id: "default\0s1".into(),
            name: "app".into(),
        };
        this.sidebar_long_press(row, point(px(60.), px(60.)));
        cx.notify();
    });
    click(cx, "space-new-worktree");
    (shared, asked, cx)
}

fn click(cx: &mut gpui::VisualTestContext, id: &'static str) {
    redraw(cx);
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
    redraw(cx);
}

fn count(asked: &Asked) -> usize {
    asked.lock().map(|asked| asked.len()).unwrap_or_default()
}

/// From the space's menu to the open space, with what was not copied. The
/// command and the folder are shown first, and only the button makes them.
#[gpui::test]
fn issue_1107_new_worktree_opens_as_a_space(cx: &mut TestAppContext) {
    let host = "worktree-host";
    let made = format!("ok\0{MADE}\0.env\0").into_bytes();
    let (shared, asked, cx) = sheet(cx, host, Ok(made));
    click(cx, "prompt-done");
    assert_eq!(count(&asked), 0, "a branch is needed");
    let kind = |cx: &mut gpui::VisualTestContext, branch: &str| {
        shared
            .view
            .update(cx, |this, cx| this.type_in_prompt(0, branch, cx));
        redraw(cx);
    };
    kind(cx, "fix");
    assert!(cx.debug_bounds("prompt-runs").is_none());
    click(cx, "prompt-done");
    let question = (host.to_owned(), command("/src/app", "fix", None));
    assert_eq!(
        asked.lock().map(|a| a.clone()).unwrap_or_default(),
        std::slice::from_ref(&question)
    );
    // Both are on the sheet, whole.
    for id in ["prompt-folder", "prompt-runs"] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    assert_eq!(planned().folder, MADE);
    assert_eq!(
        planned().line(),
        format!("git -C /src/app worktree add -b fix {MADE}")
    );
    // Another branch is another question; Return makes nothing.
    kind(cx, "fixes");
    assert!(cx.debug_bounds("prompt-runs").is_none(), "not for this one");
    kind(cx, "fix");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(count(&asked), 1);
    assert!(shared.view.read_with(cx, |this, _| this.input_modal()));
    click(cx, "prompt-done");
    assert!(!shared.view.read_with(cx, |this, _| this.input_modal()));
    let make = command("/src/app", "fix", Some(&planned()));
    assert_eq!(
        asked.lock().map(|a| a.clone()).unwrap_or_default(),
        [question, (host.to_owned(), make)]
    );
    shared.until(cx, "the space", |_| {
        shared.doc()["spaces"].as_array().map(Vec::len) == Some(2)
    });
    assert_eq!(shared.doc()["spaces"][1]["folder"], json!(MADE));
    shared.view.read_with(cx, |this, _| {
        let said = this
            .notifications
            .visible_status_at(std::time::Instant::now());
        assert!(said.contains("not copied: .env"), "{said}");
    });
}

/// A failed or lost answer is told; the host is never asked again for it,
/// and nothing opens after a reconnect.
#[gpui::test]
fn issue_1107_a_worktree_is_never_made_again_on_its_own(cx: &mut TestAppContext) {
    let (shared, asked, cx) = sheet(cx, "worktree-once", Err("The connection ended".into()));
    let check = |cx: &mut gpui::VisualTestContext| {
        shared
            .view
            .update(cx, |this, cx| this.type_in_prompt(0, "fix", cx));
        click(cx, "prompt-done");
        assert!(cx.debug_bounds("prompt-runs").is_some());
    };
    check(cx);
    click(cx, "prompt-done");
    let said = |cx: &mut gpui::VisualTestContext| {
        shared.view.read_with(cx, |this, _| {
            let now = std::time::Instant::now();
            this.notifications.visible_status_at(now).to_string()
        })
    };
    assert!(said(cx).contains("The connection ended"));
    let after = |cx: &mut gpui::VisualTestContext, count_before: usize| {
        std::thread::sleep(Duration::from_millis(300));
        shared.until(cx, "a read", |_| true);
        cx.run_until_parked();
        assert_eq!(count(&asked), count_before);
        assert_eq!(shared.doc()["spaces"].as_array().map(Vec::len), Some(1));
    };
    after(cx, 2);
    // The connection is another one before the answer is there.
    shared.view.update(cx, |this, _| {
        let origin = Origin {
            host: "worktree-once".into(),
            generation: this.terminal.link.generation.wrapping_sub(1),
            source: Source::Folder("/src/app".into()),
        };
        let made = Made::Worktree {
            folder: MADE.into(),
            missing: Vec::new(),
        };
        this.worktree_made(&origin, made);
    });
    assert!(said(cx).contains(MADE), "it says where the worktree is");
    after(cx, 2);
    // What was shown for the old connection is not made on the new one.
    shared.view.update_in(cx, |this, window, cx| {
        let origin = Origin {
            host: "worktree-once".into(),
            generation: this.terminal.link.generation.wrapping_sub(1),
            source: Source::Folder("/src/app".into()),
        };
        this.ask_worktree(origin, cx);
        this.type_in_prompt(0, "fix", cx);
        if let Some(prompt) = &mut this.shell.prompt {
            prompt.plan = Plan::Shown(planned());
        }
        this.submit_prompt(true, window, cx);
        let error = this.shell.prompt.as_ref().and_then(|p| p.error.clone());
        assert_eq!(error.as_deref(), Some(LOST));
    });
    after(cx, 2);
}

/// A branch in any script gets a folder that says what it is.
#[test]
fn issue_1044_a_branch_in_any_script_has_a_folder_of_its_own() {
    // The same Hangul composed and, as macOS returns it, in parts.
    let parts =
        "\u{110b}\u{1173}\u{11b7}\u{110b}\u{1161}\u{11a8}\u{1109}\u{116e}\u{1112}\u{1162}\u{11bc}";
    for (branch, folder) in [
        ("음악수행", "음악수행"),
        (parts, "음악수행"),
        ("쪼지학", "쪼지학"),
        ("機能/日本語入力", "機能-日本語入力"),
        ("か\u{3099}/ひらがな", "が-ひらがな"),
        // Vowel signs are marks, not letters.
        ("हिन्दी", "हिन्दी"),
        ("feat/..x", "feat-x"),
    ] {
        assert_eq!(folder_name(branch), folder, "{branch}");
    }
    let names = ["///", "***", "../..", "🦀"].map(folder_name);
    for (index, name) in names.iter().enumerate() {
        let hex = name.strip_prefix("branch-").unwrap_or_default();
        let digits = hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(digits, "{name}");
        assert!(!names[..index].contains(name), "{names:?}");
    }
}

/// On the host: each such branch has its checkout, under the repository's
/// folder and never on it.
#[test]
fn issue_1044_two_branches_without_ascii_letters_both_get_a_checkout() {
    let host = Host::new("scripts");
    let folders = ["쪼지학", "음악수행"].map(|branch| {
        let made = host.make(branch);
        let Made::Worktree { folder, .. } = made else {
            panic!("{branch}: {made:?}");
        };
        folder
    });
    let root = host.home.join(".herdr/worktrees/app");
    for (folder, name) in folders.iter().zip(["쪼지학", "음악수행"]) {
        assert_eq!(Path::new(folder), root.join(name));
        assert!(read(folder, ".gitignore").is_some());
    }
}

/// herdr-app's setting for worktrees, read on the host.
#[test]
fn issue_855_a_worktree_goes_where_the_hosts_settings_say() {
    let host = Host::new("directory");
    let config = host.home.join(".config/herdr-app");
    std::fs::create_dir_all(&config).unwrap_or_else(|e| panic!("{e}"));
    let trees = host.home.join("trees");
    for (index, (settings, root)) in [
        (
            json!({"worktrees": {"directory": trees}}).to_string(),
            "trees",
        ),
        (
            json!({"worktrees": {"directory": "~/mine"}}).to_string(),
            "mine",
        ),
        (
            json!({"worktrees": {"directory": "relative"}}).to_string(),
            ".herdr/worktrees",
        ),
        (json!({"worktrees": 7}).to_string(), ".herdr/worktrees"),
        ("not json".to_owned(), ".herdr/worktrees"),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(config.join("settings.json"), &settings).unwrap_or_else(|e| panic!("{e}"));
        let branch = format!("b{index}");
        let made = host.make(&branch);
        let Made::Worktree { folder, .. } = made else {
            panic!("{settings}: {made:?}");
        };
        let expected = host.home.join(root).join("app").join(&branch);
        assert_eq!(Path::new(&folder), expected, "{settings}");
    }
}

/// On Herdr 1 the sheet says where the checkout goes, and the host makes it.
#[gpui::test]
fn issue_855_herdr1_makes_the_worktree_in_its_own_directory(cx: &mut TestAppContext) {
    use sheprd_client::protocol::ClientMessage;
    let (client, receipts) =
        crate::mock_peer::connect_quiet_scroll().unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("worktree-herdr1");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(std::time::Instant::now() < deadline, "the peer");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        let mut shown = this.terminal.live.snapshot.clone();
        let shown = shown.as_mut().unwrap_or_else(|| panic!("snapshot"));
        let next = Arc::make_mut(shown);
        next.worktree_directory = "/srv/trees".into();
        if let Some(tree) = &mut next.workspaces[0].worktree {
            tree.label = "yebisu".into();
        }
        let mut inbox = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("{e}"));
        for live in [&mut this.terminal.live, &mut *inbox] {
            live.snapshot = Some(shown.clone());
        }
        drop(inbox);
        this.run_command(sheprd_commands::Command::NewWorktree, cx)
            .unwrap_or_else(|e| panic!("New Worktree: {e}"));
        this.type_in_prompt(0, "fix/ime", cx);
    });
    redraw(cx);
    assert!(cx.debug_bounds("prompt-place").is_some());
    view.update_in(cx, |this, window, cx| {
        let place = this.prompt_place(cx);
        assert_eq!(place.as_deref(), Some("/srv/trees/yebisu/fix-ime"));
        this.submit_prompt(false, window, cx);
        assert!(this.prompt_open(), "Return makes nothing");
        this.submit_prompt(true, window, cx);
        assert!(!this.prompt_open(), "{:?}", this.shell.prompt);
    });
    loop {
        let message = receipts.recv_timeout(Duration::from_secs(20));
        let message = message.unwrap_or_else(|e| panic!("no request: {e}"));
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            let request: serde_json::Value =
                serde_json::from_str(&request).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(request["method"], json!("worktree.create"));
            assert_eq!(request["params"]["workspace_id"], json!("w1"));
            assert_eq!(request["params"]["branch"], json!("fix/ime"));
            break;
        }
    }
}
