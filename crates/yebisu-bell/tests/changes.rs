//! Working-tree changes of real repositories, among them hostile ones.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use support::Folder;
use yebisu_bell::{
    changes::{self, Error, MAX_BYTES, MAX_FILE_LINES, MAX_FILES, MAX_LINES},
    origin::{ChangedFile, Changes},
};

/// The usual `git` of a person who trusts the repository.
fn plain_git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs(["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].map(|name| (name, "a")))
        .envs(["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"].map(|name| (name, "a@b")))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A repository with `files` in its only commit.
fn repository(folder: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(folder).unwrap();
    plain_git(folder, &["init", "-q", "-b", "main"]);
    for (name, content) in files {
        write(folder, name, content);
    }
    plain_git(folder, &["add", "."]);
    plain_git(folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
}

fn write(folder: &Path, name: &str, content: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn file<'a>(changes: &'a Changes, path: &str) -> &'a ChangedFile {
    let found = changes.files.iter().find(|file| file.path == path);
    found.unwrap_or_else(|| panic!("{path} is not among {:?}", paths(changes)))
}

fn paths(changes: &Changes) -> Vec<&str> {
    changes.files.iter().map(|file| &*file.path).collect()
}

/// `+12 text`, `-3 text`, ` 4:5 text`, `@ remark`.
fn lines(file: &ChangedFile) -> Vec<String> {
    file.lines
        .iter()
        .map(|line| match (&*line.kind, line.old, line.new) {
            ("added", None, Some(new)) => format!("+{new} {}", line.text),
            ("removed", Some(old), None) => format!("-{old} {}", line.text),
            ("context", Some(old), Some(new)) => format!(" {old}:{new} {}", line.text),
            ("hunk", None, None) => format!("@ {}", line.text),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[tokio::test]
async fn every_kind_of_change_is_listed_with_its_lines() {
    let folder = Folder::new();
    let root = folder.join("work");
    let numbers: String = (1..=30).map(|number| format!("{number}\n")).collect();
    repository(
        &root,
        &[
            ("a b.txt", "one\ntwo\nthree\n"),
            ("deep/日本 \"q\".txt", &numbers),
            ("gone", "l\n"),
            ("mode.sh", "echo\n"),
            ("moved.txt", &numbers),
            ("picture", "x\0y"),
            ("link-to-be", "text\n"),
            ("same", "same\n"),
            (".gitignore", "ignored\n"),
        ],
    );
    write(&root, "a b.txt", "one\nTWO\n--- not a header\nthree");
    write(
        &root,
        "deep/日本 \"q\".txt",
        &numbers.replace("\n5\n", "\nfive\n"),
    );
    std::fs::remove_file(root.join("gone")).unwrap();
    let run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(root.join("mode.sh"), run).unwrap();
    plain_git(&root, &["mv", "moved.txt", "to here.txt"]);
    write(&root, "picture", "x\0z");
    std::fs::remove_file(root.join("link-to-be")).unwrap();
    std::os::unix::fs::symlink("same", root.join("link-to-be")).unwrap();
    write(&root, "staged", "s\n");
    plain_git(&root, &["add", "staged"]);
    write(&root, "ignored", "secret\n");
    write(&root, "new/n.txt", "a\r\nb\u{1b}[31m\u{202e}");
    std::os::unix::fs::symlink("/etc/passwd", root.join("outside")).unwrap();
    let made = Command::new("mkfifo").arg(root.join("pipe")).status();
    assert!(made.unwrap().success());

    let index = std::fs::metadata(root.join(".git/index")).unwrap();
    // Asked from a folder below, the whole repository is compared.
    let changes = changes::of(&root.join("deep")).await.unwrap();

    let head = plain_git(&root, &["rev-parse", "HEAD"]);
    assert_eq!(changes.base, head[..12]);
    assert!(!changes.truncated);
    // Git itself leaves out the pipe.
    assert_eq!(changes.total, 10);
    let mut listed = paths(&changes);
    listed.sort_unstable();
    assert_eq!(
        listed,
        [
            "a b.txt",
            "deep/日本 \"q\".txt",
            "gone",
            "link-to-be",
            "mode.sh",
            "new/n.txt",
            "outside",
            "picture",
            "staged",
            "to here.txt",
        ]
    );
    let of = |path: &str| {
        let file = file(&changes, path);
        (&*file.status, file.added, file.removed, lines(file))
    };
    let text = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
    assert_eq!(
        of("a b.txt"),
        (
            "modified",
            3,
            2,
            text(&[
                "@ @@ -1,3 +1,4 @@",
                " 1:1 one",
                "-2 two",
                "-3 three",
                "+2 TWO",
                "+3 --- not a header",
                "+4 three",
            ])
        )
    );
    assert_eq!(of("deep/日本 \"q\".txt").3[4..6], ["-5 5", "+5 five"]);
    assert_eq!(
        of("gone"),
        ("deleted", 0, 1, text(&["@ @@ -1 +0,0 @@", "-1 l"]))
    );
    assert_eq!(
        of("mode.sh"),
        ("modified", 0, 0, text(&["@ 内容の変更なし"]))
    );
    assert_eq!(
        of("picture"),
        ("modified", 0, 0, text(&["@ バイナリファイル"]))
    );
    assert_eq!(
        of("to here.txt"),
        ("renamed", 0, 0, text(&["@ 名前の変更元: moved.txt"]))
    );
    assert_eq!(
        of("staged"),
        ("added", 1, 0, text(&["@ @@ -0,0 +1 @@", "+1 s"]))
    );
    assert_eq!(
        of("link-to-be"),
        (
            "modified",
            1,
            1,
            text(&["@ @@ -1 +0,0 @@", "-1 text", "@ @@ -0,0 +1 @@", "+1 same"])
        )
    );
    assert_eq!(
        of("new/n.txt"),
        (
            "untracked",
            2,
            0,
            text(&["+1 a", "+2 b\u{fffd}[31m\u{fffd}"])
        )
    );
    // A link is named, never followed.
    assert_eq!(
        of("outside"),
        ("untracked", 0, 0, text(&["@ リンク先: /etc/passwd"]))
    );

    // The repository was only read.
    let after = std::fs::metadata(root.join(".git/index")).unwrap();
    assert_eq!(index.modified().unwrap(), after.modified().unwrap());
}

/// Puts a program into every place where Git looks for one, each writing its
/// name into `ran`.
fn arm(root: &Path, ran: &Path) {
    let trap = |name: &str| {
        let path = root.join(".git").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let script = format!("#!/bin/sh\necho {name} >>{}\ncat\n", ran.display());
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    };
    for hook in ["hooks/post-index-change", "hooks/pre-commit"] {
        trap(hook);
    }
    let settings = [
        ("core.fsmonitor", trap("fsmonitor")),
        ("core.pager", trap("pager")),
        ("core.sshCommand", trap("ssh")),
        ("core.askPass", trap("askpass")),
        ("core.alternateRefsCommand", trap("alternates")),
        ("credential.helper", trap("credential")),
        ("diff.external", trap("external")),
        ("diff.trap.command", trap("driver")),
        ("diff.trap.textconv", trap("textconv")),
        ("filter.trap.clean", trap("clean")),
        ("filter.trap.smudge", trap("smudge")),
        ("filter.other.process", trap("process")),
        ("filter.trap.required", "true".to_owned()),
        ("gpg.program", trap("gpg")),
        ("pager.diff", trap("pager-diff")),
        ("alias.diff", format!("!{}", trap("alias"))),
    ];
    for (name, value) in settings {
        plain_git(root, &["config", name, &value]);
    }
    // An executable of the same name in the folder itself.
    write(
        root,
        "git",
        &format!("#!/bin/sh\necho folder >>{}\n", ran.display()),
    );
    let run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(root.join("git"), run).unwrap();
}

#[tokio::test]
async fn a_hostile_repository_runs_nothing() {
    let folder = Folder::new();
    let root = folder.join("work");
    let ran = folder.join("ran");
    let attributes = "*.txt diff=trap filter=trap\n*.bin filter=other diff=trap\n";
    repository(&root.join("inner"), &[("i.txt", "1\n")]);
    repository(
        &root,
        &[
            (".gitattributes", attributes),
            ("a.txt", "a\n"),
            ("b.bin", "b\n"),
        ],
    );
    // A submodule with traps of its own.
    write(
        &root,
        ".gitmodules",
        "[submodule \"inner\"]\n\tpath = inner\n\turl = ./inner\n",
    );
    plain_git(&root, &["add", ".gitmodules", "inner"]);
    plain_git(&root, &["commit", "-q", "-m", "second"]);
    arm(&root, &ran);
    arm(&root.join("inner"), &ran);
    write(&root, "a.txt", "changed\n");
    write(&root, "b.bin", "changed\n");
    write(&root, "inner/i.txt", "changed\n");
    write(&root, "new.txt", "new\n");

    let changes = changes::of(&root).await.unwrap();
    let ran_for_us = std::fs::read_to_string(&ran).unwrap_or_default();
    assert_eq!(ran_for_us, "", "the repository ran programs");
    assert_eq!(
        lines(file(&changes, "a.txt")),
        ["@ @@ -1 +1 @@", "-1 a", "+1 changed"]
    );
    assert_eq!(lines(file(&changes, "new.txt")), ["+1 new"]);
    assert!(!paths(&changes).iter().any(|path| path.starts_with("inner")));

    // The traps do work: the usual command walks into them.
    plain_git(&root, &["diff"]);
    plain_git(&root, &["status"]);
    let sprung = std::fs::read_to_string(&ran).unwrap_or_default();
    for name in ["fsmonitor", "clean", "process", "driver"] {
        assert!(sprung.contains(name), "{name} was no trap: {sprung}");
    }
}

#[tokio::test]
async fn a_repository_cannot_point_at_another_folder() {
    let folder = Folder::new();
    write(&folder.0, "private/key", "secret\n");
    let root = folder.join("work");
    repository(&root, &[("a", "a\n")]);
    let private = folder.join("private").display().to_string();
    plain_git(&root, &["config", "core.worktree", &private]);
    write(&root, "a", "b\n");
    let changes = changes::of(&root).await.unwrap();
    assert_eq!(paths(&changes), ["a"]);
}

#[tokio::test]
async fn a_partial_clone_fetches_nothing() {
    let folder = Folder::new();
    let (root, ran) = (folder.join("work"), folder.join("ran"));
    repository(&root, &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let helper = format!("ext::sh -c echo% fetch>>{}", ran.display());
    for (name, value) in [
        ("remote.origin.url", helper.as_str()),
        ("remote.origin.promisor", "true"),
        ("extensions.partialClone", "origin"),
        ("protocol.ext.allow", "always"),
        ("core.repositoryFormatVersion", "1"),
    ] {
        plain_git(&root, &["config", name, value]);
    }
    write(&root, "a.txt", "changed\n");
    let object = plain_git(&root, &["rev-parse", "HEAD:a.txt"]);
    let (first, rest) = object.trim().split_at(2);
    std::fs::remove_file(root.join(".git/objects").join(first).join(rest)).unwrap();

    // The old content is missing, and nothing may be fetched to find it.
    let result = changes::of(&root).await;
    assert!(!ran.exists(), "it tried to fetch");
    assert!(matches!(result, Err(Error::Failed(_))), "{result:?}");
    plain_git(&root, &["diff"]);
    assert!(ran.exists(), "the trap does not work");
}

#[tokio::test]
async fn a_new_repository_and_a_worktree_can_be_compared() {
    let folder = Folder::new();
    let new = folder.join("new");
    std::fs::create_dir_all(&new).unwrap();
    plain_git(&new, &["init", "-q"]);
    write(&new, "a", "1\n");
    let changes = changes::of(&new).await.unwrap();
    assert_eq!((&*changes.base, paths(&changes)), ("", vec!["a"]));
    plain_git(&new, &["add", "a"]);
    let changes = changes::of(&new).await.unwrap();
    assert_eq!(file(&changes, "a").status, "added");

    let main = folder.join("main");
    repository(&main, &[("a", "1\n")]);
    plain_git(&main, &["worktree", "add", "-q", "../side", "-b", "side"]);
    let side = folder.join("side");
    write(&side, "a", "2\n");
    write(&side, "b", "3\n");
    // Ignored only by the shared directory's own list.
    write(&main, ".git/info/exclude", "b\n");
    let changes = changes::of(&side).await.unwrap();
    assert_eq!(paths(&changes), ["a"]);
    assert_eq!(
        changes::of(&main).await.unwrap(),
        Changes {
            base: changes.base.clone(),
            ..Changes::default()
        }
    );
}

#[tokio::test]
async fn a_conflict_and_sha256_and_a_split_index_are_understood() {
    let folder = Folder::new();
    let root = folder.join("conflict");
    repository(&root, &[("f", "a\n"), ("z", "z\n")]);
    plain_git(&root, &["checkout", "-q", "-b", "x"]);
    write(&root, "f", "b\n");
    plain_git(&root, &["commit", "-q", "-a", "-m", "b"]);
    plain_git(&root, &["checkout", "-q", "main"]);
    write(&root, "f", "c\n");
    plain_git(&root, &["commit", "-q", "-a", "-m", "c"]);
    plain_git(&root, &["merge", "x"]);
    write(&root, "z", "zz\n");
    let changes = changes::of(&root).await.unwrap();
    assert_eq!(paths(&changes), ["f", "z"]);
    assert!(lines(file(&changes, "f")).contains(&"+1 <<<<<<< HEAD".to_owned()));
    assert_eq!(
        lines(file(&changes, "z")),
        ["@ @@ -1 +1 @@", "-1 z", "+1 zz"]
    );

    let root = folder.join("long-names");
    std::fs::create_dir_all(&root).unwrap();
    plain_git(&root, &["init", "-q", "--object-format=sha256"]);
    write(&root, "a", "1\n");
    let changes = changes::of(&root).await.unwrap();
    assert_eq!(paths(&changes), ["a"]);
    plain_git(&root, &["add", "a"]);
    plain_git(&root, &["commit", "-q", "-m", "1"]);
    plain_git(&root, &["update-index", "--split-index"]);
    write(&root, "a", "2\n");
    write(&root, "c", "3\n");
    plain_git(&root, &["add", "c"]);
    let changes = changes::of(&root).await.unwrap();
    assert_eq!(paths(&changes), ["a", "c"]);
}

/// Whatever the repository puts in the place of a file that is read.
#[tokio::test]
async fn pipes_in_the_place_of_files_do_not_stop_a_comparison() {
    let folder = Folder::new();
    let root = folder.join("work");
    repository(&root, &[("a", "1\n")]);
    write(&root, "a", "2\n");
    write(&root, "new", "3\n");
    let index = root.join(".git/index");
    let pipe = |path: &Path| {
        let made = Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
    };
    // Nothing refers to it, and it is only skipped.
    pipe(&root.join(".git/sharedindex.0000000000000000000000000000000000000000"));
    let changes = changes::of(&root).await.unwrap();
    assert_eq!(paths(&changes), ["a", "new"]);

    std::fs::remove_file(&index).unwrap();
    for target in ["/dev/zero", "/"] {
        std::os::unix::fs::symlink(target, &index).unwrap();
        let started = Instant::now();
        let result = changes::of(&root).await;
        assert!(matches!(result, Err(Error::Failed(_))), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(2));
        std::fs::remove_file(&index).unwrap();
    }
}

#[tokio::test]
async fn a_large_change_is_cut_and_says_so() {
    let folder = Folder::new();
    let root = folder.join("work");
    let long: String = (0..5_000).map(|number| format!("{number}\n")).collect();
    repository(&root, &[("a", ""), ("b", ""), ("wide", "")]);
    write(&root, "a", &long);
    write(&root, "b", "short\n");
    write(&root, "wide", &format!("{}\n", "語".repeat(700)));
    for number in 0..600 {
        write(&root, &format!("many/{number:03}"), "x\n");
    }
    let changes = changes::of(&root).await.unwrap();
    assert!(changes.truncated);
    assert_eq!(changes.total, 603);
    assert_eq!(changes.files.len(), MAX_FILES);
    let a = file(&changes, "a");
    assert_eq!(
        (a.added, a.truncated, a.lines.len()),
        (5_000, true, MAX_FILE_LINES)
    );
    // The file after it is still complete.
    assert_eq!(lines(file(&changes, "b")), ["@ @@ -0,0 +1 @@", "+1 short"]);
    let wide = &file(&changes, "wide").lines[1].text;
    assert_eq!(wide.chars().count(), 501);
    let all: usize = changes.files.iter().map(|file| file.lines.len()).sum();
    assert!(all <= MAX_LINES);

    // Characters that JSON writes with a backslash count as they are sent.
    for name in ["c", "d", "e", "f"] {
        write(
            &root,
            name,
            &format!("{}\n", "\"\\".repeat(400)).repeat(600),
        );
    }
    let changes = changes::of(&root).await.unwrap();
    let size = serde_json::to_vec(&changes).unwrap().len();
    assert!(size <= MAX_BYTES + 1_024, "{size}");
    assert!(size > MAX_BYTES / 2, "{size}");
}

#[tokio::test]
async fn what_is_no_repository_is_an_error() {
    let folder = Folder::new();
    for path in [folder.0.clone(), folder.join("none"), PathBuf::from("/")] {
        let result = changes::of(&path).await;
        assert!(matches!(result, Err(Error::NoRepository)), "{result:?}");
    }
    // A repository's own directory has no working tree around it.
    let bare = folder.join("bare.git");
    std::fs::create_dir_all(&bare).unwrap();
    plain_git(&bare, &["init", "-q", "--bare"]);
    assert!(changes::of(&bare).await.is_err());
}

#[tokio::test]
async fn many_calls_leave_nothing_behind() {
    let folder = Folder::new();
    let root = folder.join("work");
    repository(&root, &[("a", "a\n")]);
    write(&root, "a", "b\n");
    let mine = format!("yebisu-bell-{}-", std::process::id());
    let started = Instant::now();
    let calls = (0..8).map(|_| {
        let root = root.clone();
        tokio::spawn(async move { changes::of(&root).await.unwrap().files.len() })
    });
    for call in calls.collect::<Vec<_>>() {
        assert_eq!(call.await.unwrap(), 1);
    }
    println!("8 comparisons in {} ms", started.elapsed().as_millis());
    let left = || {
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&mine))
            .count()
    };
    // Other tests of this process may have a comparison of their own just now.
    let end = Instant::now() + Duration::from_secs(20);
    while left() > 0 {
        assert!(Instant::now() < end, "temporary directories are left");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
