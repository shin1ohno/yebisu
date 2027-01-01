use super::*;
use crate::store::support::{ok, some};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
};

/// A moment of the night in which everything here happens, in seconds.
const NIGHT: u64 = 1_798_800_000;

/// A folder with a repository in it, made with the real Git.
struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: ok(tempfile::tempdir()),
        };
        repo.git(0, &["init", "-q", "-b", "main"]);
        repo
    }

    fn path(&self) -> PathBuf {
        ok(self.dir.path().canonicalize())
    }

    fn at(&self, folder: &Path, second: u64, args: &[&str]) {
        let date = format!("@{} +0000", NIGHT + second);
        let status = Command::new("git")
            .current_dir(folder)
            .args([
                "-c",
                "user.name=dev",
                "-c",
                "user.email=dev@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_EDITOR", "true")
            .output();
        let output = ok(status);
        assert!(output.status.success(), "{args:?} {output:?}");
    }

    fn git(&self, second: u64, args: &[&str]) {
        self.at(self.dir.path(), second, args);
    }

    fn commit(&self, second: u64, subject: &str) {
        ok(fs::write(self.dir.path().join("file"), subject));
        self.git(second, &["add", "file"]);
        self.git(second, &["commit", "-q", "-m", subject]);
    }

    fn read(&self) -> Repository {
        let mut all = ask(&[&self.path()], &Exclude::default());
        assert!(all.unread.is_empty() && all.excluded.is_empty());
        some(all.all.pop())
    }
}

fn ask(folders: &[&Path], exclude: &Exclude) -> Repositories {
    let folders: Vec<String> = folders
        .iter()
        .map(|one| one.display().to_string())
        .collect();
    repositories(
        &folders,
        &Wanted {
            exclude,
            mask: &|text| text.replace("hunter2", "*******"),
            times: (Moment(NIGHT * 1000), Moment((NIGHT + 3600) * 1000)),
            gone: &AtomicBool::new(false),
        },
    )
}

fn subjects(repository: &Repository) -> Vec<&str> {
    repository
        .commits
        .iter()
        .map(|one| one.subject.as_str())
        .collect()
}

/// Commits that were amended, rebased, thrown away, merged and pushed: the ones that
/// stand are counted, and each knows what it was.
#[test]
fn what_became_of_the_commits_of_a_night() {
    let repo = Repo::new();
    let other = ok(tempfile::tempdir());
    repo.at(other.path(), 0, &["init", "-q", "--bare"]);
    let other = other.path().display().to_string();
    repo.git(0, &["remote", "add", "origin", &other]);
    // Before the night.
    repo.commit(0, "Yesterday");
    repo.git(
        0,
        &[
            "commit",
            "-q",
            "--amend",
            "--date=@1798700000 +0000",
            "-m",
            "Yesterday",
        ],
    );
    let repo_was = repo.read().commits.len();
    repo.commit(10, "Read the header");
    repo.git(
        20,
        &["commit", "-q", "--amend", "-m", "Read the header first"],
    );
    repo.git(30, &["push", "-q", "origin", "main"]);
    repo.git(40, &["checkout", "-q", "-b", "footer"]);
    repo.commit(50, "Drop the footer");
    repo.commit(60, "A wrong way");
    repo.git(70, &["reset", "-q", "--hard", "HEAD~1"]);
    // The branch is put on top of a commit that came meanwhile.
    repo.git(80, &["checkout", "-q", "main"]);
    ok(fs::write(repo.dir.path().join("other"), "x"));
    repo.git(90, &["add", "other"]);
    repo.git(90, &["commit", "-q", "-m", "Another file, hunter2"]);
    repo.git(100, &["checkout", "-q", "footer"]);
    repo.git(110, &["rebase", "-q", "main"]);
    repo.git(120, &["tag", "v1"]);
    let read = repo.read();
    let of: Vec<&str> = subjects(&read)[repo_was..].to_vec();
    assert_eq!(
        of,
        [
            "Read the header first",
            "Another file, *******",
            "Drop the footer"
        ]
    );
    assert_eq!((read.count as usize, read.gone), (repo_was + 3, 1));
    assert_eq!(
        (read.main.as_str(), read.remote, read.tags.as_slice()),
        ("main", true, &["v1".to_owned()][..])
    );
    let [header, another, footer] = &read.commits[repo_was..] else {
        panic!("{read:#?}");
    };
    assert_eq!(header.was.len(), 1, "{header:?}");
    assert_eq!((header.merged, header.pushed), (true, true));
    assert_eq!((another.merged, another.pushed), (true, false));
    // It was rebased: another id, and the day on which it was made again.
    assert_eq!(footer.was.len(), 1, "{footer:?}");
    assert_eq!(
        (footer.branch.as_str(), footer.merged, footer.pushed),
        ("footer", false, false)
    );
    assert_eq!(footer.at, Moment((NIGHT + 110) * 1000));
    // Merged at last.
    repo.git(130, &["checkout", "-q", "main"]);
    repo.git(
        140,
        &["merge", "-q", "--no-ff", "-m", "Merge footer", "footer"],
    );
    let read = repo.read();
    let footer = read
        .commits
        .iter()
        .find(|one| one.subject == "Drop the footer");
    assert!(footer.is_some_and(|one| one.merged), "{read:#?}");
    assert!(subjects(&read).contains(&"Merge footer"));
}

/// Two working trees are one repository, and a commit in the other one is found.
#[test]
fn working_trees_of_one_repository() {
    let repo = Repo::new();
    repo.commit(0, "First");
    let tree = ok(tempfile::tempdir());
    let tree = ok(tree.path().canonicalize()).join("tree");
    repo.git(
        5,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            &tree.display().to_string(),
        ],
    );
    ok(fs::write(tree.join("side"), "x"));
    repo.at(&tree, 10, &["add", "side"]);
    repo.at(&tree, 10, &["commit", "-q", "-m", "On the side"]);
    ok(fs::write(tree.join("side"), "y"));
    let below = repo.path().join("below");
    ok(fs::create_dir(&below));
    let all = ask(&[&below, &tree, &repo.path()], &Exclude::default());
    assert_eq!(all.all.len(), 1);
    assert_eq!(all.places.len(), 3);
    let one = &all.all[0];
    assert_eq!(subjects(one), ["First", "On the side"]);
    assert_eq!(one.commits[1].branch, "side");
    assert_eq!(
        (one.changed.as_slice(), one.changes),
        (&["side".to_owned()][..], 1)
    );
}

/// Each commit of a rebase is told with the branch that it was for.
#[test]
fn a_rebase_of_several_commits() {
    let repo = Repo::new();
    repo.commit(0, "First");
    repo.git(5, &["checkout", "-q", "-b", "long"]);
    for at in 1..4 {
        ok(fs::write(repo.dir.path().join(format!("part{at}")), "x"));
        repo.git(10 * at, &["add", "."]);
        repo.git(10 * at, &["commit", "-q", "-m", &format!("Part {at}")]);
    }
    repo.git(50, &["checkout", "-q", "main"]);
    repo.commit(60, "Second");
    repo.git(70, &["checkout", "-q", "long"]);
    repo.git(80, &["rebase", "-q", "main"]);
    let read = repo.read();
    let parts = read
        .commits
        .iter()
        .filter(|one| one.subject.starts_with("Part"));
    let parts: Vec<(&str, usize)> = parts
        .map(|one| (one.branch.as_str(), one.was.len()))
        .collect();
    assert_eq!(parts, [("long", 1); 3]);
    assert_eq!((read.count, read.gone), (5, 0));
}

/// Every file below a folder: its bytes, its size and its date.
fn picture(folder: &Path, all: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
    for entry in ok(fs::read_dir(folder)) {
        let path = ok(entry).path();
        let about = ok(path.symlink_metadata());
        if about.is_dir() {
            picture(&path, all);
        } else if about.is_file() {
            all.insert(path.clone(), (ok(fs::read(&path)), ok(about.modified())));
        }
    }
}

/// The settings of a repository name programs for nearly everything. None of them
/// runs, nothing in it changes, and it is read all the same.
#[test]
fn no_program_of_a_repository_runs() {
    let repo = Repo::new();
    repo.commit(0, "First");
    repo.commit(10, "Second");
    let root = repo.path();
    let (ran, program) = (root.join(".git/ran"), root.join(".git/program"));
    ok(fs::write(
        &program,
        format!("#!/bin/sh\necho \"$0 $*\" >> {}\ncat\n", ran.display()),
    ));
    ok(fs::set_permissions(
        &program,
        fs::Permissions::from_mode(0o755),
    ));
    let program = program.display().to_string();
    for name in [
        "core.fsmonitor",
        "core.pager",
        "core.editor",
        "core.sshCommand",
        "core.gitProxy",
        "core.askPass",
        "credential.helper",
        "diff.external",
        "diff.all.command",
        "diff.all.textconv",
        "filter.all.clean",
        "filter.all.smudge",
        "filter.with space.process",
        "gpg.program",
        "alias.log",
        "alias.status",
        "pager.log",
        "pager.status",
        "interactive.diffFilter",
        "uploadpack.packObjectsHook",
    ] {
        repo.git(20, &["config", name, &program]);
    }
    repo.git(20, &["config", "filter.all.required", "true"]);
    repo.git(20, &["config", "log.showSignature", "true"]);
    repo.git(
        20,
        &["config", "remote.origin.url", &format!("ext::{program}")],
    );
    repo.git(20, &["config", "remote.origin.promisor", "true"]);
    repo.git(20, &["config", "extensions.partialClone", "origin"]);
    repo.git(20, &["config", "core.hooksPath", ".git/hooks"]);
    ok(fs::write(
        root.join(".git/info/attributes"),
        "* filter=all diff=all\n",
    ));
    ok(fs::create_dir_all(root.join(".git/hooks")));
    for hook in [
        "post-index-change",
        "reference-transaction",
        "pre-auto-gc",
        "fsmonitor-watchman",
    ] {
        ok(fs::copy(&program, root.join(".git/hooks").join(hook)));
    }
    // Same size and another date: to know whether it changed, Git reads it.
    ok(fs::write(root.join("file"), "Sec0nd"));
    let _ = fs::remove_file(&ran);
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    picture(&root, &mut before);
    let read = repo.read();
    picture(&root, &mut after);
    assert!(!ran.exists(), "{}", ok(fs::read_to_string(&ran)));
    assert_eq!(before, after);
    assert_eq!(subjects(&read), ["First", "Second"]);
    assert_eq!(read.changed, ["file"]);
}

#[test]
fn folders_that_are_not_asked_about() {
    let repo = Repo::new();
    repo.commit(0, "First");
    let plain = ok(tempfile::tempdir());
    let link = plain.path().join("link");
    ok(symlink(repo.path(), &link));
    let exclude = Exclude {
        directories: vec![repo.path().display().to_string()],
        ..Exclude::default()
    };
    let gone = plain.path().join("gone");
    let why = |folder: &Path, exclude: &Exclude| {
        let all = ask(&[folder], exclude);
        assert!(all.all.is_empty() && all.places.is_empty() && all.excluded.is_empty());
        all.unread.first().map(|one| one.why)
    };
    for folder in [&repo.path(), &repo.path().join("below"), &link] {
        let all = ask(&[folder], &exclude);
        assert!(all.all.is_empty() && all.places.is_empty() && all.unread.is_empty());
        assert_eq!(all.excluded, [folder.display().to_string()]);
    }
    assert_eq!(why(&gone, &exclude), Some(Why::Gone));
    // No repository is nothing to tell.
    assert_eq!(why(plain.path(), &exclude), None);
    assert_eq!(why(Path::new("relative"), &exclude), None);
    // One that puts its working tree elsewhere would show what is there.
    repo.git(
        5,
        &[
            "config",
            "core.worktree",
            &plain.path().display().to_string(),
        ],
    );
    assert_eq!(
        why(&repo.path(), &Exclude::default()),
        Some(Why::Unreadable)
    );
    // One that is broken.
    ok(fs::write(repo.path().join(".git/HEAD"), "nonsense"));
    assert_eq!(
        why(&repo.path(), &Exclude::default()),
        Some(Why::Unreadable)
    );
}

/// A name in an excluded folder is not told, even when its repository is read.
#[test]
fn a_changed_file_in_an_excluded_folder_has_no_name() {
    let repo = Repo::new();
    for folder in ["open", "closed"] {
        ok(fs::create_dir(repo.path().join(folder)));
        ok(fs::write(repo.path().join(folder).join("x"), "1"));
    }
    repo.git(0, &["add", "."]);
    repo.git(0, &["commit", "-q", "-m", "Both"]);
    for folder in ["open", "closed"] {
        ok(fs::write(repo.path().join(folder).join("x"), "22"));
    }
    let exclude = Exclude {
        directories: vec![repo.path().join("closed").display().to_string()],
        ..Exclude::default()
    };
    let all = ask(&[&repo.path()], &exclude);
    assert_eq!(
        (all.all[0].changed.as_slice(), all.all[0].changes),
        (&["open/x".to_owned()][..], 1)
    );
}

/// A Git that does not come to an end, or never stops talking, holds nothing up, and
/// nothing of it is left.
#[test]
fn a_git_that_hangs_or_floods() {
    let dir = ok(tempfile::tempdir());
    let program = dir.path().join("git");
    let until = || Instant::now() + Duration::from_millis(400);
    let run = |script: &str| {
        ok(fs::write(&program, format!("#!/bin/sh\n{script}\n")));
        ok(fs::set_permissions(
            &program,
            fs::Permissions::from_mode(0o755),
        ));
        let began = Instant::now();
        let git = Git {
            program: &program,
            until: until(),
            gone: &AtomicBool::new(false),
        };
        let answer = git.ask(dir.path(), &[], &["log"]);
        assert!(began.elapsed() < Duration::from_secs(3), "{script}");
        answer
    };
    let left = dir.path().join("left");
    let child = format!("(sleep 1; touch {}) &", left.display());
    for script in [
        "sleep 30".to_owned(),
        "yes".to_owned(),
        "exec >&-; sleep 30".to_owned(),
        format!("{child} sleep 30"),
        "exit 1".to_owned(),
    ] {
        assert_eq!(run(&script), None, "{script}");
    }
    assert_eq!(run("echo one").as_deref(), Some(&b"one\n"[..]));
    // When nobody waits any more, it ends long before its time.
    ok(fs::write(&program, "#!/bin/sh\nsleep 30\n"));
    let began = Instant::now();
    let git = Git {
        program: &program,
        until: began + Duration::from_secs(20),
        gone: &AtomicBool::new(true),
    };
    assert_eq!(git.ask(dir.path(), &[], &["log"]), None);
    assert!(began.elapsed() < Duration::from_secs(3));
    thread::sleep(Duration::from_millis(1200));
    assert!(!left.exists());
}
