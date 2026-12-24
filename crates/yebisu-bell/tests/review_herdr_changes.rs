//! Findings of the review of the working-tree comparison. An ignored test
//! shows a defect and fails until it is repaired.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::{
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use support::Folder;
use yebisu_bell::changes;

fn git(folder: &Path, arguments: &[&str]) -> String {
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

/// A repository whose only commit holds `a` with the line `old`.
fn repository(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main"]);
    std::fs::write(folder.join("a"), "old\n").unwrap();
    git(folder, &["add", "."]);
    git(folder, &["commit", "-q", "-m", "first"]);
}

fn pipe(path: &Path) {
    let made = Command::new("mkfifo").arg(path).status();
    assert!(made.unwrap().success());
}

async fn paths(folder: &Path) -> Vec<String> {
    let changes = changes::of(folder).await.unwrap();
    changes.files.into_iter().map(|file| file.path).collect()
}

/// Git looks into a file whose times agree with the index only when the index
/// is not younger than the file. The bench copies the index and gives the copy
/// the present time, so a change of equal length made in the second of the last
/// `git add` or `commit` is never seen: the owner is shown a diff without it.
#[tokio::test]
#[ignore = "finding: a change made in the second of the last commit is missing"]
async fn a_change_right_after_a_commit_is_shown() {
    let folder = Folder::new();
    let root = folder.join("work");
    // Near the start of a second, so that all of this fits into it.
    let part = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_millis();
    tokio::time::sleep(Duration::from_millis(u64::from(1_010 - part))).await;
    repository(&root);
    std::fs::write(root.join("a"), "new\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(git(&root, &["diff", "--name-only"]), "a\n");
    assert_eq!(paths(&root).await, ["a"]);
}

/// `.git/index` may be anything, also a pipe nobody writes to. Copying it waits
/// in a thread that no time limit ends. Tokio has 512 of them for the whole
/// program: the host record and every file of the state directory need one too,
/// and a program that waits for them at its end never ends.
#[test]
#[ignore = "finding: a pipe as .git/index holds one thread for good at each call"]
fn a_pipe_as_index_holds_no_thread() {
    let folder = Folder::new();
    let root = folder.join("work");
    repository(&root);
    std::fs::remove_file(root.join(".git/index")).unwrap();
    pipe(&root.join(".git/index"));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let after = runtime.block_on(async {
        let (first, second) = tokio::join!(changes::of(&root), changes::of(&root));
        assert!(first.is_err() && second.is_err());
        tokio::time::timeout(Duration::from_secs(2), tokio::fs::metadata("/")).await
    });
    // Waiting for the threads would never end.
    runtime.shutdown_background();
    assert!(after.is_ok(), "both threads are still held after the calls");
}

/// Missing new files are meant to be a hint only. While listing them takes its
/// time, or never ends, the finished comparison of the others is lost with it.
#[tokio::test]
#[ignore = "finding: a slow list of new files loses the finished comparison"]
async fn a_slow_list_of_new_files_does_not_lose_the_others() {
    let folder = Folder::new();
    let root = folder.join("work");
    repository(&root);
    std::fs::write(root.join("a"), "changed\n").unwrap();
    std::fs::create_dir(root.join("new")).unwrap();
    pipe(&root.join("new/.gitignore"));
    assert_eq!(git(&root, &["diff", "--name-only"]), "a\n");
    let started = Instant::now();
    let changes = changes::of(&root).await;
    let took = started.elapsed();
    let changes = changes.unwrap_or_else(|error| panic!("{error} after {took:?}"));
    assert!(changes.truncated);
    assert_eq!(changes.files[0].path, "a");
}

/// The setting is taken from the repository too, where an agent can write it.
/// New files are then missing without any mark.
#[tokio::test]
#[ignore = "finding: the repository's own setting hides new files without a mark"]
async fn a_repository_cannot_hide_new_files_unmarked() {
    let folder = Folder::new();
    let root = folder.join("work");
    repository(&root);
    git(&root, &["config", "status.showUntrackedFiles", "no"]);
    std::fs::write(root.join("backdoor.sh"), "x\n").unwrap();
    let changes = changes::of(&root).await.unwrap();
    assert!(
        changes.truncated || !changes.files.is_empty(),
        "{changes:?}"
    );
}

/// `rev-parse HEAD^{commit}` runs with the repository's configuration in place
/// and reads an object. If that is missing, git fetches it, and only
/// GIT_NO_LAZY_FETCH stands against it: `protocol.ext.allow` of the repository
/// goes before `protocol.allow` of the command line. Git before 2.45 without
/// the security update (Apple's 2.39.3, for example) does not know that
/// variable. A `git` that forgets it stands for one here.
#[test]
#[ignore = "finding: only GIT_NO_LAZY_FETCH keeps an older git from running a fetch helper"]
fn an_older_git_runs_nothing_either() {
    const INSIDE: &str = "YEBISU_BELL_REVIEW_REPOSITORY";
    if let Some(root) = std::env::var_os(INSIDE) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _ = runtime.block_on(changes::of(Path::new(&root)));
        return;
    }
    let folder = Folder::new();
    let (root, ran) = (folder.join("work"), folder.join("ran"));
    repository(&root);
    let helper = format!("ext::sh -c echo% fetch>>{}", ran.display());
    for (name, value) in [
        ("remote.origin.url", helper.as_str()),
        ("remote.origin.promisor", "true"),
        ("extensions.partialClone", "origin"),
        ("protocol.ext.allow", "always"),
        ("core.repositoryFormatVersion", "1"),
    ] {
        git(&root, &["config", name, value]);
    }
    let commit = git(&root, &["rev-parse", "HEAD"]);
    let (first, rest) = commit.trim().split_at(2);
    std::fs::remove_file(root.join(".git/objects").join(first).join(rest)).unwrap();

    let older = folder.join("bin/git");
    std::fs::create_dir(folder.join("bin")).unwrap();
    std::fs::write(
        &older,
        "#!/bin/sh\nunset GIT_NO_LAZY_FETCH\nexec /usr/bin/git \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&older, std::fs::Permissions::from_mode(0o755)).unwrap();
    // PATH belongs to the process, so the comparison runs in another one.
    let name = "an_older_git_runs_nothing_either";
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--include-ignored"])
        .env(INSIDE, &root)
        .env("PATH", folder.join("bin"))
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!ran.exists(), "a program of the repository ran");
}
