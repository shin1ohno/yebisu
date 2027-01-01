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

/// A host with many folders runs one `git` at a time, in one command: a burst
/// of lookups would take the process slots other programs there need.
#[cfg(unix)]
#[test]
fn issue_2151_thirty_folders_are_looked_up_one_at_a_time() -> Result<(), Box<dyn std::error::Error>>
{
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("yebisu-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let (git, log) = (dir.join("git"), dir.join("log"));
    let _ = std::fs::remove_file(&log);
    // `git -C <folder> rev-parse --show-toplevel`: its top is the folder.
    std::fs::write(
        &git,
        format!(
            "#!/bin/sh\necho start >> '{log}'\nsleep 0.02\necho end >> '{log}'\necho \"$2\"\n",
            log = log.display()
        ),
    )?;
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755))?;
    let folders = (0..30)
        .map(|n| format!("/work/project-{n:02}"))
        .collect::<Vec<_>>();
    let path = std::env::var("PATH").unwrap_or_default();
    let answer = std::process::Command::new("sh")
        .args(["-c", &command(&folders)])
        .env("PATH", format!("{}:{path}", dir.display()))
        .output()?;
    let ran = std::fs::read_to_string(&log)?;
    std::fs::remove_dir_all(&dir)?;
    assert!(answer.status.success(), "{answer:?}");
    assert_eq!(parse(&answer.stdout).len(), folders.len());
    assert_eq!(ran, "start\nend\n".repeat(folders.len()), "lookups overlap");
    Ok(())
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

/// herdr-app #208: a folder with a curly apostrophe keeps its name, and a
/// home reached through a link is still the home. The host's script runs.
#[cfg(unix)]
#[test]
fn issue_208_linked_homes_and_curly_apostrophes_are_named() {
    let root = std::env::temp_dir().join(format!("yebisu-linked-homes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let notes = "Shin\u{2019}s notes";
    std::fs::create_dir_all(root.join("real/u").join(notes)).unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink("real", root.join("link")).unwrap_or_else(|e| panic!("{e}"));
    let path = |at: &str| root.join(at).to_string_lossy().into_owned();
    let folders = [
        path("link/u"),
        path("real/u"),
        path(&format!("link/u/{notes}")),
        path("gone/deep"),
    ];
    let output = std::process::Command::new("sh")
        .args(["-c", &command(&folders)])
        .env("HOME", root.join("link/u"))
        // The checkout this test may run in is no part of it.
        .env("GIT_CEILING_DIRECTORIES", std::env::temp_dir())
        .output()
        .unwrap_or_else(|e| panic!("sh: {e}"));
    let _ = std::fs::remove_dir_all(&root);
    let names = parse(&output.stdout);
    let named = folders
        .each_ref()
        .map(|folder| names.get(folder).map(String::as_str));
    assert_eq!(named, [Some("~"), Some("~"), Some(notes), Some("deep")]);
}

/// #130: spaces and parentheses in a folder's name, for a plain folder and
/// for a checkout below one, with the host's own sh, python3 and git.
#[cfg(unix)]
#[test]
fn issue_130_folders_with_spaces_and_parentheses_get_their_names() -> std::io::Result<()> {
    let base = std::fs::canonicalize(std::env::temp_dir())?;
    let root = base.join(format!("yebisu issue (130) {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plain = root.join("my (test) folder");
    let checkout = root.join("OneDrive - Company (ACME)/project");
    let inside = checkout.join("src (old)");
    std::fs::create_dir_all(&plain)?;
    std::fs::create_dir_all(&inside)?;
    let made = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&checkout)
        .status()?;
    assert!(made.success(), "git init");
    let folders = [&plain, &checkout, &inside].map(|path| path.to_string_lossy().into_owned());
    let answer = std::process::Command::new("sh")
        .args(["-c", &command(&folders)])
        .output()?;
    std::fs::remove_dir_all(&root)?;
    assert!(answer.status.success(), "{answer:?}");
    let names = parse(&answer.stdout);
    let shown = folders
        .each_ref()
        .map(|folder| names.get(folder).map(String::as_str));
    assert_eq!(
        shown,
        [Some("my (test) folder"), Some("project"), Some("project")]
    );
    Ok(())
}
