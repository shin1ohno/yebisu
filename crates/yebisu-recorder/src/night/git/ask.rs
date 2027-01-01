//! One question to Git: what it may use, how long it may take, how much it may
//! say.

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, kill_process_group},
};
use std::{
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// One answer takes no longer, and has no more bytes.
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_ANSWER: usize = 8 << 20;
/// How often is looked whether anybody still waits.
const LOOK: Duration = Duration::from_millis(200);

/// Settings of a repository that start a program or reach for a network, each as
/// it does nothing. They stand before whatever the repository says.
const HARMLESS: [&str; 13] = [
    "core.fsmonitor=false",
    "core.hooksPath=/dev/null",
    "core.pager=cat",
    "core.editor=false",
    "core.sshCommand=false",
    "core.gitProxy=",
    "core.attributesFile=/dev/null",
    "core.quotePath=false",
    "credential.helper=",
    "gpg.program=false",
    "log.showSignature=false",
    "protocol.allow=never",
    "submodule.recurse=false",
];

/// Everything that Git finds in its surroundings. The owner's own settings are
/// left out as well: they name pagers, helpers and filters.
const SURROUNDINGS: [(&str, &str); 15] = [
    ("PATH", "/usr/bin:/bin"),
    ("HOME", "/nonexistent"),
    ("XDG_CONFIG_HOME", "/nonexistent"),
    ("LC_ALL", "C"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ASKPASS", "false"),
    ("GIT_SSH_COMMAND", "false"),
    ("GIT_PAGER", "cat"),
    // A repository that has only a part of its objects would fetch the others.
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_PROTOCOL_FROM_USER", "0"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
];

/// Git on this host, and when all questions have to be answered.
pub(super) struct Git<'a> {
    pub program: &'a Path,
    pub until: Instant,
    /// Nobody waits for the answers any more.
    pub gone: &'a AtomicBool,
}

/// Where Git is, if it is installed.
pub(super) fn program() -> Option<PathBuf> {
    // On a Mac without the developer tools `/usr/bin/git` opens a window that
    // offers to install them.
    const TOOLS: [&str; 2] = [
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];
    let tools = TOOLS.iter().map(PathBuf::from).find(|path| path.is_file());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let usual = ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];
    std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .chain(usual.iter().map(PathBuf::from))
        .map(|folder| folder.join("git"))
        .filter(|git| git.is_file())
        .find_map(|git| match cfg!(target_os = "macos") {
            true if git == Path::new("/usr/bin/git") => tools.clone(),
            _ => Some(git),
        })
}

impl Git<'_> {
    /// What Git answers about a folder; `None` when it refuses, fails or does not
    /// come to an end.
    pub(super) fn ask(&self, folder: &Path, settings: &[String], args: &[&str]) -> Option<Vec<u8>> {
        let (answer, ok) = self.run(folder, settings, args)?;
        ok.then_some(answer)
    }

    /// The same of a question that Git answers with a failure when there is nothing
    /// to tell.
    pub(super) fn ask_any(
        &self,
        folder: &Path,
        settings: &[String],
        args: &[&str],
    ) -> Option<Vec<u8>> {
        self.run(folder, settings, args).map(|(answer, _)| answer)
    }

    fn run(&self, folder: &Path, settings: &[String], args: &[&str]) -> Option<(Vec<u8>, bool)> {
        let until = self.until.min(Instant::now() + PATIENCE);
        let mut command = Command::new(self.program);
        command
            .env_clear()
            .envs(SURROUNDINGS)
            .current_dir("/")
            .args(["--no-optional-locks", "--no-pager", "-C"])
            .arg(folder);
        for setting in HARMLESS
            .iter()
            .copied()
            .chain(settings.iter().map(String::as_str))
        {
            command.args(["-c", setting]);
        }
        let mut child = command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // With whatever it starts, so that all of it can be stopped.
            .process_group(0)
            .spawn()
            .ok()?;
        let answer = listen(&mut child, until, self.gone);
        let ended = answer.is_some() && ends(&mut child, until);
        if !ended {
            stop(&child);
        }
        let status = child.wait().ok()?;
        answer
            .filter(|_| ended)
            .map(|answer| (answer, status.success()))
    }
}

/// Everything that is said until the end, or `None` when that takes too long or is
/// too much.
fn listen(child: &mut Child, until: Instant, gone: &AtomicBool) -> Option<Vec<u8>> {
    let mut output = child.stdout.take()?;
    let mut answer = Vec::new();
    let mut piece = [0; 16 << 10];
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        if gone.load(Ordering::Relaxed) {
            return None;
        }
        let left = Timespec::try_from(left.min(LOOK)).ok()?;
        let mut wait = [PollFd::new(&output, PollFlags::IN)];
        match poll(&mut wait, Some(&left)) {
            Ok(1..) => {}
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return None,
        }
        match output.read(&mut piece) {
            Ok(0) => return Some(answer),
            Ok(read) => answer.extend_from_slice(&piece[..read]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if answer.len() > MAX_ANSWER {
            return None;
        }
    }
}

/// Whether it ends in time. Who has closed its output is nearly there.
fn ends(child: &mut Child, until: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(1));
            }
            _ => return false,
        }
    }
}

fn stop(child: &Child) {
    let id = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    if let Some(id) = id {
        // It may have ended just now.
        let _ = kill_process_group(id, Signal::KILL);
    }
}

/// An answer as text. Names of files and messages can have any bytes.
pub(super) fn text(answer: Vec<u8>) -> String {
    String::from_utf8_lossy(&answer).into_owned()
}
