//! The environment of a host's commands, made by a real `/bin/sh` over a
//! private home whose login shell is `sh` or a stand-in.
use super::*;
use crate::core::remote_core::{connect_script, installed_script};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::{Command, Output, Stdio},
    time::Instant,
};

struct Host(PathBuf);

impl Host {
    fn new(name: &str) -> crate::Result<Self> {
        let home = std::env::temp_dir().join(format!("ye{:x}{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home)?;
        Ok(Self(home))
    }

    fn program(&self, name: &str, text: &str) -> crate::Result<PathBuf> {
        let path = self.0.join(name);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, format!("#!/bin/sh\n{text}\n"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    /// Herdr 2 that says how it was run and with what.
    fn core(&self, name: &str) -> crate::Result<()> {
        self.program(name, "echo \"$@\"\nenv").map(drop)
    }

    fn run(&self, script: &str, shell: &str, env: &[(&str, &str)]) -> crate::Result<Output> {
        Ok(Command::new("/bin/sh")
            .args(["-c", script])
            .env_clear()
            .env("HOME", &self.0)
            .env("SHELL", shell)
            .env("PATH", "/usr/bin:/bin")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output()?)
    }

    /// The first line `hc` printed, and its environment.
    fn connect(
        &self,
        session: &str,
        shell: &str,
        env: &[(&str, &str)],
    ) -> crate::Result<(String, BTreeMap<String, String>)> {
        let output = self.run(&connect_script(session)?, shell, env)?;
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default().to_owned();
        let env = lines
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        Ok((first, env))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn issue_873_a_core_gets_the_login_shells_path() -> crate::Result<()> {
    let host = Host::new("path")?;
    host.core(".cargo/bin/hc")?;
    fs::write(
        host.0.join(".profile"),
        "echo hello\necho oops >&2\nPATH=\"$HOME/.local/bin:$PATH\"\n",
    )?;
    // The profile's own words would break the protocol: none is printed.
    let (first, env) = host.connect("default", "/bin/sh", &[])?;
    assert_eq!(first, "connect --session default");
    // Between them is what the machine's own /etc/profile adds.
    let wanted = format!("{}/.local/bin:", host.0.display());
    let path = env.get("PATH").cloned().unwrap_or_default();
    // sshd's own folders stay, in their order; some systems add one behind them
    // (Ubuntu's snaps, `/snap/bin`).
    let own: Vec<_> = path
        .split(':')
        .filter(|folder| ["/usr/bin", "/bin"].contains(folder))
        .collect();
    assert!(
        path.starts_with(&wanted) && own.ends_with(&["/usr/bin", "/bin"]),
        "{path}"
    );
    // A Herdr 2 that only the login shell's PATH names is found.
    let other = Host::new("found")?;
    other.core("tools/hc")?;
    fs::write(other.0.join(".profile"), "PATH=\"$PATH:$HOME/tools\"\n")?;
    let found = other.run(&installed_script(), "/bin/sh", &[])?;
    assert_eq!(found.stdout, b"installed\0");
    assert_eq!(
        other.connect("s1", "/bin/sh", &[])?.0,
        "connect --session s1"
    );
    Ok(())
}

#[test]
fn issue_1065_a_core_yebisu_starts_gets_no_agents_variables() -> crate::Result<()> {
    let host = Host::new("agent")?;
    host.core(".local/bin/hc")?;
    let (first, env) = host.connect(
        "space-1",
        "/bin/sh",
        &[
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_CHILD_SESSION", "1"),
            ("CLAUDE_CODE_SSE_PORT", "a b\nCLAUDE_CODE_X=$(touch ran)"),
            ("CLAUDE_PID", "7"),
            ("HERDR_PANE_ID", "p1"),
            ("HERDR_TAB_ID", "t1"),
            ("HERDR_WORKSPACE_ID", "w1"),
            ("SSH_ORIGINAL_COMMAND", "x"),
            ("LANG", "ja_JP.UTF-8"),
            ("CLAUDE_CONFIG_DIR", "/etc/claude"),
        ],
    )?;
    assert_eq!(first, "connect --session space-1");
    for name in env.keys() {
        let left = name.starts_with("CLAUDE") && name != "CLAUDE_CONFIG_DIR";
        assert!(
            !left && !name.starts_with("HERDR_") && name != "SSH_ORIGINAL_COMMAND",
            "{name} reached the core"
        );
        assert!(!name.starts_with("yebisu"), "{name} reached the core");
    }
    // What the person set stays.
    for name in ["LANG", "HOME", "PATH", "CLAUDE_CONFIG_DIR"] {
        assert!(env.contains_key(name), "{name} is gone");
    }
    Ok(())
}

#[test]
fn issue_490_a_core_yebisu_starts_gets_no_antigravity_variables() -> crate::Result<()> {
    let host = Host::new("anti")?;
    host.core(".local/bin/hc")?;
    let (first, env) = host.connect(
        "space-1",
        "/bin/sh",
        &[
            ("ANTIGRAVITY_AGENT", "1"),
            ("ANTIGRAVITY_AGENTAPI_EXE", "/x/agy"),
        ],
    )?;
    assert_eq!(first, "connect --session space-1");
    assert!(env.contains_key("HOME"));
    for name in env.keys() {
        assert!(!name.starts_with("ANTIGRAVITY_"), "{name} reached the core");
    }
    Ok(())
}

/// herdr-core keeps these from its programs itself, and 0.1.21 and 0.1.22 load
/// the login profile's exports on Linux only when one of them is set: without
/// them the panes would lose every variable of the profile but `PATH`.
#[test]
fn issue_873_a_core_still_sees_that_ssh_started_it() -> crate::Result<()> {
    let host = Host::new("ssh")?;
    host.core(".local/bin/hc")?;
    let marks = [
        ("SSH_CONNECTION", "1 2 3 4"),
        ("SSH_CLIENT", "1 2 3"),
        ("SSH_TTY", "/dev/pts/1"),
    ];
    let (_, env) = host.connect("space-1", "/bin/sh", &marks)?;
    for (name, value) in marks {
        assert_eq!(env.get(name).map(String::as_str), Some(value), "{name}");
    }
    Ok(())
}

/// A profile that sets `PATH` anew must not leave the scripts and a core
/// without the system's own programs.
#[test]
fn issue_873_a_profile_cannot_lose_the_standard_folders() -> crate::Result<()> {
    let host = Host::new("lost")?;
    host.core(".local/bin/hc")?;
    for (profile, wanted) in [
        ("PATH=/only\n", "/only:/usr/bin:/bin"),
        ("PATH=/bin:/only\n", "/bin:/only:/usr/bin"),
        ("PATH=\n", "/usr/bin:/bin"),
    ] {
        fs::write(host.0.join(".profile"), profile)?;
        let (_, env) = host.connect("default", "/bin/sh", &[])?;
        assert_eq!(env.get("PATH").map(String::as_str), Some(wanted));
    }
    Ok(())
}

/// yebisu adds nothing of its own, such as the NO_COLOR that turned every
/// program's colours off.
#[test]
fn issue_514_a_core_yebisu_starts_gets_no_variable_of_yebisus() -> crate::Result<()> {
    let host = Host::new("own")?;
    host.core(".local/bin/hc")?;
    let (_, env) = host.connect("default", "/nonexistent", &[("LANG", "C")])?;
    // The last four are the shell's own.
    let known = [
        "HOME", "PATH", "SHELL", "LANG", "PWD", "OLDPWD", "SHLVL", "_",
    ];
    for name in env.keys() {
        assert!(known.contains(&name.as_str()), "{name} was added");
    }
    Ok(())
}

/// A login shell that hangs, fails, cannot run, leaves a program behind or
/// is no POSIX shell: Herdr 2 opens as it does without one.
#[test]
fn issue_873_a_login_shell_that_does_not_answer_stops_no_connection() -> crate::Result<()> {
    let host = Host::new("bad")?;
    host.core(".local/bin/hc")?;
    let started = host.0.join("started");
    let bad = [
        (
            "hangs",
            // What waits is a program of a program, and ends for no signal
            // that it can ignore.
            format!(
                "trap '' TERM HUP\nsh -c 'sh -c \"echo \\$\\$ > {}; sleep 600; :\"; :'\n:",
                started.display()
            ),
        ),
        ("fails", "echo no; exit 3".into()),
        ("silent", "exit 0".into()),
        ("noisy", "yes | head -c 300000; exit 1".into()),
    ];
    for (name, text) in bad {
        let shell = host.program(name, &text)?;
        let start = Instant::now();
        let (first, env) = host.connect("default", &shell.to_string_lossy(), &[])?;
        assert_eq!(first, "connect --session default", "{name}");
        assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
        assert!(start.elapsed() < BOUND * 3, "{name}: {:?}", start.elapsed());
    }
    // What the one that hung waited for is gone.
    let pid = fs::read_to_string(&started)?;
    let gone = |pid: &str| {
        fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
            .map_or(true, |stat| stat.contains(") Z"))
    };
    if cfg!(target_os = "linux") {
        assert!(gone(&pid), "{pid} still runs");
    }
    for shell in ["/nonexistent/shell", "sh", ""] {
        let (first, _) = host.connect("default", shell, &[])?;
        assert_eq!(first, "connect --session default", "{shell}");
    }
    // One that leaves a program with its output open does not hold it up, and
    // the program goes with it: each connection would leave one more.
    fs::write(
        host.0.join(".profile"),
        format!(
            "sleep 20 &\necho $! > {}\nPATH=\"/a:$PATH\"\n",
            started.display()
        ),
    )?;
    let start = Instant::now();
    let (_, env) = host.connect("default", "/bin/sh", &[])?;
    assert!(env.get("PATH").is_some_and(|path| path.starts_with("/a:")));
    assert!(start.elapsed() < BOUND, "{:?}", start.elapsed());
    let pid = fs::read_to_string(&started)?;
    if cfg!(target_os = "linux") {
        assert!(gone(&pid), "{pid} still runs");
    }
    Ok(())
}

/// What the login shell says is data: it is never run, and a value that is
/// no path is not taken.
#[test]
fn issue_720_a_login_shells_words_are_never_evaluated() -> crate::Result<()> {
    let host = Host::new("words")?;
    host.core(".local/bin/hc")?;
    let ran = host.0.join("ran");
    let trap = format!("$(touch {0}) `touch {0}` '\"\\", ran.display());
    fs::write(
        host.0.join(".profile"),
        format!(
            "cat <<'END'\n{MARK}$(touch {0})\n{MARK}LD_PRELOAD=/x\nEND\nexport XDG_STATE_HOME='/s {1}'\nexport XDG_CONFIG_HOME=relative HC_SESSION='a;b' HC_SOCKET=\n",
            ran.display(),
            trap.replace('\'', r"'\''"),
        ),
    )?;
    let (first, env) = host.connect("default", "/bin/sh", &[("XDG_CONFIG_HOME", "/kept")])?;
    assert_eq!(first, "connect --session default");
    assert!(!ran.exists(), "the host's text was run");
    assert_eq!(env.get("XDG_STATE_HOME"), Some(&format!("/s {trap}")));
    assert_eq!(
        env.get("XDG_CONFIG_HOME").map(String::as_str),
        Some("/kept")
    );
    for name in ["LD_PRELOAD", "HC_SESSION", "HC_SOCKET"] {
        assert!(!env.contains_key(name), "{name} was taken");
    }
    Ok(())
}

/// The protocol's bytes wait on standard input: no part of this reads them.
#[test]
fn a_connection_keeps_every_byte_of_its_input() -> crate::Result<()> {
    use std::io::Write as _;
    let host = Host::new("input")?;
    host.program(".local/bin/hc", "cat")?;
    let shell = host.program("reads", "cat; exec /bin/sh \"$@\"")?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", &connect_script("default")?])
        .env_clear()
        .env("HOME", &host.0)
        .env("SHELL", shell)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(b"{\"hello\":1}\n")?;
    }
    assert_eq!(child.wait_with_output()?.stdout, b"{\"hello\":1}\n");
    Ok(())
}

/// `HC_SOCKET` moves one session's server. A dial, a stop or a question about
/// another space that took it would reach that server, or start it on a host
/// that takes only running ones, after discovery said that the space runs.
#[test]
fn issue_2076_a_socket_of_one_session_is_used_for_no_other() -> crate::Result<()> {
    let host = Host::new("socket")?;
    host.core(".local/bin/hc")?;
    for (profile, own) in [
        ("export HC_SOCKET=/run/mine.sock\n", "default"),
        ("export HC_SOCKET=/run/mine.sock HC_SESSION=work\n", "work"),
    ] {
        fs::write(host.0.join(".profile"), profile)?;
        for session in ["default", "work", "space-7"] {
            let (first, env) = host.connect(session, "/bin/sh", &[])?;
            assert_eq!(first, format!("connect --session {session}"));
            let taken = env.get("HC_SOCKET").map(String::as_str);
            let wanted = (session == own).then_some("/run/mine.sock");
            assert_eq!(taken, wanted, "{session} where {own} is the socket's");
            let asked = crate::hosts::suggestions::script(Some(session))?;
            let output = host.run(&asked, "/bin/sh", &[])?;
            let output = String::from_utf8_lossy(&output.stdout).into_owned();
            assert!(
                output.contains(&format!("HC_SESSION={session}\n")),
                "{output}"
            );
            assert_eq!(output.contains("HC_SOCKET="), session == own, "{output}");
        }
    }
    Ok(())
}

/// The question about a host's machines runs what the person's shell finds,
/// and gives a core that it might start nothing of an agent's.
#[test]
fn issue_1761_a_hosts_machines_are_asked_for_in_the_login_shells_environment() -> crate::Result<()>
{
    let host = Host::new("machines")?;
    host.core("tools/hc")?;
    host.program("tools/tailscale", "echo tail \"$@\"")?;
    fs::write(
        host.0.join(".profile"),
        "echo hello\nPATH=\"$HOME/tools:$PATH\"\n",
    )?;
    let script = crate::hosts::suggestions::script(Some("default"))?;
    let output = host.run(&script, "/bin/sh", &[("CLAUDE_CODE_CHILD_SESSION", "1")])?;
    let output = String::from_utf8_lossy(&output.stdout).into_owned();
    for told in ["machine ls --json", "tail status --json"] {
        assert!(output.contains(told), "{told}: {output}");
    }
    for wrong in ["hello", "CLAUDE_CODE"] {
        assert!(!output.contains(wrong), "{wrong}: {output}");
    }
    Ok(())
}
