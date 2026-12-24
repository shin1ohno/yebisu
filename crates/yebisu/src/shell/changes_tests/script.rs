//! The real `changes.py` against real repositories in a temporary folder:
//! what it finds, that it writes nothing, and that nothing a repository
//! configures runs. No network. Skipped where git, Python or a shell is
//! missing.
use super::super::{
    diff::{self, Kind},
    host::{MAX_COMMAND, Wanted, diff_command, list_command},
    listing::{self, Listing, Status},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Option<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let there = |program: &str| {
            Command::new(program)
                .arg("--version")
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        if !there("git") || !there("python3") || !Path::new("/bin/sh").exists() {
            return None;
        }
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("yebisu-changes-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        let path = fs::canonicalize(path).unwrap_or_else(|error| panic!("{error}"));
        Some(Self(path))
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
    }

    fn git(&self, repo: &str, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(self.0.join(repo))
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        assert!(status.is_ok_and(|status| status.success()), "git {args:?}");
    }

    fn repo(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap_or_else(|error| panic!("{error}"));
        self.git(name, &["init", "-q", "-b", "main"]);
    }

    fn commit(&self, repo: &str) {
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "-q", "-m", "x"]);
    }

    fn text(&self) -> &str {
        self.0.to_str().unwrap_or_else(|| panic!("{:?}", self.0))
    }

    fn list(&self) -> Listing {
        listing::parse(&run(&list_command(self.text()))).unwrap_or_else(|error| panic!("{error}"))
    }

    fn diff(&self, repo: &str, path: &str, untracked: bool) -> Vec<(Kind, String)> {
        let wanted = Wanted {
            top: self.0.join(repo).to_string_lossy().into_owned().into(),
            path: path.into(),
            old: None,
            untracked,
        };
        diff::parse(&run(&diff_command(&wanted)), path.as_bytes())
            .unwrap_or_else(|error| panic!("{error}"))
            .lines
            .into_iter()
            .map(|line| (line.kind, line.text))
            .collect()
    }

    /// Every file's path, bytes and time, git's own included.
    fn state(&self) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut found = Vec::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap_or_else(|error| panic!("{error}")) {
                let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
                let about = fs::symlink_metadata(&path).unwrap_or_else(|error| panic!("{error}"));
                if about.is_dir() {
                    folders.push(path);
                } else {
                    let time = about.modified().unwrap_or_else(|error| panic!("{error}"));
                    found.push((path.clone(), fs::read(path).unwrap_or_default(), time));
                }
            }
        }
        found.sort();
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// As sshd does: the command text goes to the user's shell.
fn run(command: &Result<String, super::super::Error>) -> Vec<u8> {
    let command = command.as_ref().unwrap_or_else(|error| panic!("{error}"));
    let output = Command::new("/bin/sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn files(listing: &Listing) -> Vec<(String, Vec<(String, Status)>)> {
    listing
        .repos
        .iter()
        .map(|repo| {
            let files = repo.files.iter().map(|file| {
                let path = String::from_utf8_lossy(&file.path).into_owned();
                (path, file.status)
            });
            (repo.name.clone(), files.collect())
        })
        .collect()
}

fn list(items: &[(&str, Status)]) -> Vec<(String, Status)> {
    items
        .iter()
        .map(|(path, status)| ((*path).to_owned(), *status))
        .collect()
}

#[test]
fn issue_1600_the_host_script_finds_repositories_below_the_folder() {
    let Some(folder) = Folder::new() else { return };
    folder.repo("api");
    folder.write("api/src/a.rs", "let a = 0;\n");
    folder.commit("api");
    folder.write("api/src/a.rs", "let a = 1;\n");
    folder.repo("group/deep/web");
    // A name every shell would read as more than a name.
    let odd = "it's $(touch hit) \"x\" 日本.ts";
    folder.write(&format!("group/deep/web/{odd}"), "one\ntwo\n");
    // A linked worktree's `.git` is a file.
    folder.git("api", &["worktree", "add", "-q", "--detach", "../tree"]);
    folder.write("tree/new.rs", "x");
    folder.repo("a/b/c/too-deep");
    folder.repo("node_modules/pkg");
    folder.write("plain/readme", "x");
    let listing = folder.list();
    assert_eq!(
        files(&listing),
        [
            ("api".to_owned(), list(&[("src/a.rs", Status::Modified)])),
            ("tree".to_owned(), list(&[("new.rs", Status::Untracked)])),
            (
                "group/deep/web".to_owned(),
                list(&[(odd, Status::Untracked)])
            ),
        ]
    );
    assert_eq!(
        folder.diff("api", "src/a.rs", false),
        [
            (Kind::Hunk, "Line 1".to_owned()),
            (Kind::Removed, "let a = 0;".to_owned()),
            (Kind::Added, "let a = 1;".to_owned()),
        ]
    );
    assert_eq!(
        folder.diff("group/deep/web", odd, true),
        [
            (Kind::Added, "one".to_owned()),
            (Kind::Added, "two".to_owned()),
        ]
    );
    assert!(!folder.0.join("hit").exists());
}

/// The folder may sit inside a checkout, and a new repository has no commit.
#[test]
fn the_checkout_around_the_folder_and_a_new_repository_are_read() {
    let Some(folder) = Folder::new() else { return };
    folder.repo("");
    folder.write("sub/new.txt", "first\n");
    folder.git("", &["add", "-A"]);
    let sub = format!("{}/sub", folder.text());
    let listing = listing::parse(&run(&list_command(&sub))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        files(&listing)[0].1,
        list(&[("sub/new.txt", Status::Added)])
    );
    assert_eq!(
        folder.diff("", "sub/new.txt", false),
        [
            (Kind::Hunk, "Line 1".to_owned()),
            (Kind::Added, "first".to_owned()),
        ]
    );
}

/// Whatever program a repository's settings name, looking runs none of them
/// and leaves every byte and time as it was.
#[test]
fn looking_runs_no_configured_program_and_writes_nothing() {
    let Some(folder) = Folder::new() else { return };
    folder.repo("r");
    folder.write("r/a.txt", "one\n");
    folder.write("r/b.txt", "same\n");
    folder.commit("r");
    folder.write("r/.gitattributes", "*.txt filter=evil diff=evil\n");
    folder.write("r/a.txt", "two\n");
    // Same bytes under a new time: git would like to refresh its index.
    folder.write("r/b.txt", "same\n");
    folder.write("hook", "");
    let ran = folder.0.join("ran");
    let evil = format!("touch '{}'; cat", ran.display());
    for key in [
        "core.fsmonitor",
        "core.pager",
        "diff.external",
        "diff.evil.command",
        "diff.evil.textconv",
        "filter.evil.clean",
        "filter.evil.smudge",
        "filter.evil.process",
    ] {
        folder.git("r", &["config", key, &evil]);
    }
    folder.git("r", &["config", "filter.evil.required", "true"]);
    let hooks = folder.0.join("r/.git/hooks/post-index-change");
    folder.write(
        "r/.git/hooks/post-index-change",
        &format!("#!/bin/sh\n{evil}\n"),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(hooks, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("{error}"));
    }
    let _ = fs::remove_file(&ran);
    let before = folder.state();
    let listing = folder.list();
    assert_eq!(
        files(&listing),
        [(
            "r".to_owned(),
            list(&[
                ("a.txt", Status::Modified),
                (".gitattributes", Status::Untracked)
            ])
        )]
    );
    let shown = folder.diff("r", "a.txt", false);
    assert!(
        shown.contains(&(Kind::Added, "two".to_owned())),
        "{shown:?}"
    );
    folder.diff("r", "b.txt", false);
    folder.diff("r", ".gitattributes", true);
    assert!(!ran.exists(), "a configured program ran");
    assert_eq!(before, folder.state(), "looking changed a file");
}

/// A partial clone lacks old file texts, and git would fetch them through
/// whatever program its settings name. The difference is refused instead.
#[test]
fn a_partial_clone_fetches_nothing() {
    let Some(folder) = Folder::new() else { return };
    folder.repo("full");
    folder.write("full/a.txt", "one\n");
    folder.commit("full");
    folder.git("full", &["config", "uploadpack.allowFilter", "true"]);
    folder.git("full", &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let url = format!("file://{}/full", folder.text());
    let clone = ["clone", "-q", "--no-checkout", "--filter=blob:none", &url];
    folder.git("", &[&clone[..], &["part"]].concat());
    folder.git("part", &["read-tree", "HEAD"]);
    folder.write("part/a.txt", "two\n");
    let ran = folder.0.join("ran");
    let evil = format!("touch '{}'; git-upload-pack", ran.display());
    folder.git("part", &["config", "remote.origin.uploadpack", &evil]);
    let before = folder.state();
    assert_eq!(folder.list().repos.len(), 2);
    let wanted = Wanted {
        top: folder.0.join("part").to_string_lossy().into_owned().into(),
        path: b"a.txt".to_vec(),
        old: None,
        untracked: false,
    };
    assert_eq!(
        diff::parse(&run(&diff_command(&wanted)), b"a.txt"),
        Err(super::super::Error::Unreadable)
    );
    assert!(!ran.exists(), "a configured program ran");
    assert_eq!(before, folder.state(), "looking changed a file");
}

#[test]
fn a_missing_folder_and_a_link_are_told_apart() {
    let Some(folder) = Folder::new() else { return };
    let gone = format!("{}/gone", folder.text());
    assert_eq!(
        listing::parse(&run(&list_command(&gone))),
        Err(super::super::Error::NoFolder)
    );
    folder.repo("r");
    // An untracked link shows where it points, never that file's text.
    folder.write("secret", "secret text");
    #[cfg(unix)]
    std::os::unix::fs::symlink("../secret", folder.0.join("r/l"))
        .unwrap_or_else(|error| panic!("{error}"));
    let shown = folder.diff("r", "l", true);
    assert_eq!(shown[1], (Kind::Added, "../secret".to_owned()));
}

/// The program sits in one single-quoted word of a command of any shell.
#[test]
fn the_command_carries_host_text_only_as_hex() {
    let program = include_str!("../changes/changes.py");
    assert!(!program.contains(['\'', '\\']));
    let command = list_command("/w/'; rm -rf ~ #").unwrap_or_else(|error| panic!("{error}"));
    assert!(!command.contains("rm -rf"));
    assert!(command.len() < MAX_COMMAND * 3 / 4, "{}", command.len());
    let long = format!("/{}", "x".repeat(MAX_COMMAND));
    assert_eq!(list_command(&long), Err(super::super::Error::PathTooLong));
}
