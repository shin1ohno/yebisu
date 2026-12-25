//! Automatic space names (#144 decision 9, owner answer Q2): the command
//! carries document folders only as hex data, the answer parses by NUL,
//! and a row shows the checkout's last component or `~` for home.
use crate::shell::herdr2_frame::names::{command, display, parse};
use std::collections::BTreeMap;

#[test]
fn folders_reach_the_script_only_as_hex() {
    let hostile = "/tmp/it's $(touch /tmp/x)\n`id`; rm -rf ~";
    let script = command(&["/Users/owner/src/alpha".into(), hostile.into()]);
    let hex = format!("{}{}{}", hex("/Users/owner/src/alpha"), "00", hex(hostile));
    assert!(script.contains(&format!("FOLDERS = \"{hex}\"")), "{script}");
    // Nothing of the folders is in the text the shell reads.
    for piece in ["it's", "$(touch", "`id`", "rm -rf", "/Users/owner"] {
        assert!(!script.contains(piece), "{piece} reached the command");
    }
    // A quoted here-document: the shell expands nothing inside it.
    assert!(script.contains("<<'YEBISU_CORE_NAMES'"));
    assert!(script.contains("python3 -I -"));
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_answer_parses_by_nul() {
    let answer = b"/Users/owner\0/Users/owner/src/alpha/sub\0/Users/owner/src/alpha\0/Users/owner\0/Users/owner\0/tmp/x\0/tmp/x\0";
    let names = parse(answer);
    assert_eq!(
        names,
        BTreeMap::from([
            ("/Users/owner".to_owned(), "~".to_owned()),
            ("/Users/owner/src/alpha/sub".to_owned(), "alpha".to_owned()),
            ("/tmp/x".to_owned(), "x".to_owned()),
        ])
    );
    // A cut answer keeps whole pairs only; an empty one names nothing.
    assert_eq!(parse(b"/home/me\0/a\0/a/top\0/b\0").len(), 1);
    assert!(parse(b"").is_empty());
}

#[test]
fn rows_show_the_last_component_until_named() {
    let names = BTreeMap::from([("/Users/owner/src/alpha/sub".to_owned(), "alpha".to_owned())]);
    assert_eq!(display("/Users/owner/src/alpha/sub", &names), "alpha");
    assert_eq!(display("/Users/owner/src/beta/", &names), "beta");
    assert_eq!(display("", &names), "");
    // Document text is one line on a row.
    assert_eq!(display("/tmp/a\nb", &BTreeMap::new()), "a b");
}

#[test]
fn the_script_is_valid_python() {
    // `names.py` compiles with the folders line yebisu puts above it.
    let script = command(&["/tmp".into()]);
    let body = script
        .split("<<'YEBISU_CORE_NAMES'\n")
        .nth(1)
        .and_then(|rest| rest.split("\nYEBISU_CORE_NAMES\n").next())
        .unwrap_or_else(|| panic!("no here-document in {script}"));
    let checked = std::process::Command::new("python3")
        .args([
            "-I",
            "-c",
            "import sys; compile(sys.stdin.read(), 'names.py', 'exec')",
        ])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write as _;
            if let Some(stdin) = child.stdin.as_mut() {
                stdin.write_all(body.as_bytes())?;
            }
            child.wait()
        })
        .unwrap_or_else(|e| panic!("python3: {e}"));
    assert!(checked.success());
}

/// A git that speaks Chinese says "not a repository" in words no program can
/// look for; its exit code is enough.
#[cfg(unix)]
#[test]
fn issue_1561_a_translated_git_still_names_a_plain_folder() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = std::env::temp_dir().join(format!("yebisu-issue-1561-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("dir: {e}"));
    let runs = root.join("runs");
    let git = root.join("git");
    std::fs::write(
        &git,
        format!(
            "#!/bin/sh\necho run >> '{}'\necho 'fatal: 不是 Git 仓库（或者任何父目录）：.git' >&2\nexit 128\n",
            runs.display()
        ),
    )
    .and_then(|()| std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)))
    .unwrap_or_else(|e| panic!("git: {e}"));
    let path = std::env::var("PATH").unwrap_or_default();
    let answer = std::process::Command::new("sh")
        .args(["-c", &command(&["/tmp/plain".into()])])
        .env("PATH", format!("{}:{path}", root.display()))
        .env("LANG", "zh_CN.UTF-8")
        .output()
        .unwrap_or_else(|e| panic!("sh: {e}"));
    assert!(answer.status.success());
    assert_eq!(answer.stderr, b"", "git's words are not ours to show");
    let names = parse(&answer.stdout);
    assert_eq!(names.get("/tmp/plain").map(String::as_str), Some("plain"));
    let runs = std::fs::read_to_string(runs).unwrap_or_else(|e| panic!("runs: {e}"));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(runs.lines().count(), 1, "git ran once for the folder");
}

/// A non-login SSH shell does not have the PATH that .zshrc adds: git is
/// found where Homebrew and the user put it, past one that cannot run.
#[test]
fn issue_227_a_git_outside_the_ssh_path_still_names_the_space() -> std::io::Result<()> {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let find = |name: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
            .unwrap_or_else(|| panic!("{name} is needed"))
    };
    let base = std::fs::canonicalize(std::env::temp_dir())?;
    let dir = base.join(format!("yn{:x}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for made in ["home/.local/bin", "bin", "repo/src"] {
        std::fs::create_dir_all(dir.join(made))?;
    }
    symlink(find("git"), dir.join("home/.local/bin/git"))?;
    symlink(find("python3"), dir.join("bin/python3"))?;
    let made = std::process::Command::new(find("git"))
        .args(["init", "-q"])
        .arg(dir.join("repo"))
        .status()?;
    assert!(made.success());
    let folder = dir.join("repo/src").to_string_lossy().into_owned();
    let script = command(std::slice::from_ref(&folder));
    let named = || -> std::io::Result<String> {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .env_clear()
            .env("HOME", dir.join("home"))
            .env("PATH", dir.join("bin"))
            .output()?;
        assert!(output.status.success());
        Ok(display(&folder, &parse(&output.stdout)))
    };
    let absent = named()?;
    // As macOS's /usr/bin/git without the developer tools.
    let stub = dir.join("bin/git");
    std::fs::write(&stub, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755))?;
    let broken = named()?;
    std::fs::remove_dir_all(&dir)?;
    assert_eq!((absent.as_str(), broken.as_str()), ("repo", "repo"));
    Ok(())
}

/// herdr-app issue 857: many folders are asked about in parts, and a call
/// that failed is made again without losing the names known.
#[test]
fn issue_857_names_come_in_parts_and_a_failure_is_retried() {
    use std::{
        cell::RefCell,
        collections::BTreeSet,
        time::{Duration, Instant},
    };
    let folders = (0..60).map(|n| format!("/w/{n}")).collect::<BTreeSet<_>>();
    let start = Instant::now();
    let asked = RefCell::new(Vec::new());
    let mut names = super::super::names::Names::default();
    let answer = |chunk: &[String]| {
        asked.borrow_mut().push(chunk.len());
        let named = chunk.iter().map(|f| (f.clone(), format!("n{f}")));
        Some(named.collect::<BTreeMap<_, _>>())
    };
    names.step(&folders, start, answer);
    assert!(!names.known().is_empty() && names.known().len() < 60);
    let known = names.known().clone();
    names.step(&folders, start, |_| None::<BTreeMap<_, _>>);
    assert_eq!(*names.known(), known, "a failure forgets nothing");
    names.step(&folders, start, answer);
    assert_eq!(
        asked.borrow().len(),
        1,
        "the host is left alone for a while"
    );
    let later = start + Duration::from_secs(60);
    for _ in 0..5 {
        names.step(&folders, later, answer);
    }
    assert_eq!(names.known().len(), 60);
    assert_eq!(asked.borrow().iter().sum::<usize>(), 60, "each one once");
    // A space that went takes its name along.
    names.step(&BTreeSet::from(["/w/1".to_owned()]), later, answer);
    assert_eq!(names.known().len(), 1);
}

/// A folder that can have no answer is not asked about for ever, and holds up
/// no other: the root has a name, and a NUL would be read as two folders.
#[test]
fn a_folder_without_an_answer_holds_up_no_other() {
    use std::{collections::BTreeSet, time::Instant};
    let named = parse(b"/home/me\0/\0/\0");
    assert_eq!(named, BTreeMap::from([("/".to_owned(), "/".to_owned())]));
    assert_eq!(display("/", &BTreeMap::new()), "/");
    let folders = BTreeSet::from(["/a\0/b".to_owned(), "/c".to_owned()]);
    let mut names = super::super::names::Names::default();
    let mut asked = Vec::new();
    for _ in 0..3 {
        names.step(&folders, Instant::now(), |chunk| {
            asked.extend(chunk.to_vec());
            let named = chunk.iter().map(|f| (f.replace('\0', ""), "n".to_owned()));
            Some(named.collect::<BTreeMap<_, _>>())
        });
    }
    assert_eq!(asked, ["/c"]);
}
