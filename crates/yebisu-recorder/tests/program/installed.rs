//! An installation in the folder of a test, with a stand-in for the service
//! manager, and one who looks for readable text all the time.

use crate::host::{Host, ok, some, until};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Does what the tests need of `systemctl --user` and `launchctl`. A unit's own
/// variables hold for the program, as with systemd.
const MANAGER: &str = r#"#!/bin/sh
stop() {
    [ -f "$HOME/pid" ] || return 0
    pid=$(cat "$HOME/pid"); rm "$HOME/pid"
    kill "$pid" 2>/dev/null
    while kill -0 "$pid" 2>/dev/null; do sleep 0.05; done
}
start() {
    unit="$XDG_CONFIG_HOME/systemd/user/yebisu-recorder.service"
    [ -f "$unit" ] && eval "$(sed -n 's/^Environment=/export /p' "$unit")"
    "$HOME/.local/bin/yebisu-recorder" run >>"$HOME/log" 2>&1 </dev/null &
    echo $! > "$HOME/pid"
}
case "$*" in
    *disable*|bootout*) stop;;
    *restart*|bootstrap*) stop; start;;
esac
exit 0
"#;

pub struct Installed {
    pub host: Host,
}

impl Installed {
    pub fn new(host: Host) -> Self {
        let installed = Self { host };
        let folder = installed.host.path("bin");
        ok(fs::create_dir_all(&folder));
        let script = |name: &str, text: &str| {
            let path = folder.join(name);
            ok(fs::write(&path, text));
            ok(fs::set_permissions(
                &path,
                fs::Permissions::from_mode(0o755),
            ));
        };
        script("systemctl", MANAGER);
        script("launchctl", MANAGER);
        script("loginctl", "#!/bin/sh\necho yes\n");
        installed
    }

    pub fn without_manager(&self) {
        for name in ["systemctl", "launchctl", "loginctl"] {
            ok(fs::write(
                self.host.path("bin").join(name),
                "#!/bin/sh\nexit 1\n",
            ));
        }
    }

    pub fn root(&self) -> PathBuf {
        self.host.path("state/yebisu-recorder")
    }

    pub fn command(&self, arguments: &[&str]) -> Command {
        let mut command = self
            .host
            .command(Path::new(env!("CARGO_BIN_EXE_yebisu-recorder")));
        let path = format!(
            "{}:{}",
            self.host.path("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        command.args(arguments).env("PATH", path);
        command
    }

    /// Runs the program. Returns whether it succeeded, and all it said.
    pub fn call(&self, arguments: &[&str]) -> (bool, String) {
        let output = ok(self.command(arguments).output());
        let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
        said.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), said)
    }

    pub fn status(&self) -> Value {
        let output = ok(self.command(&["status", "--json"]).output());
        ok(serde_json::from_slice(&output.stdout))
    }

    pub fn uid(&self, address: &str) -> String {
        let status = self.status();
        let open = some(status["open"].as_array(), "list");
        let one = some(
            open.iter().find(|one| one["address"] == address),
            "terminal",
        );
        some(one["uid"].as_str(), "uid").to_owned()
    }

    pub fn pid(&self) -> Option<String> {
        let pid = fs::read_to_string(self.host.path("home/pid")).ok()?;
        Some(pid.trim().to_owned())
    }

    fn signal(&self, signal: &str) -> bool {
        self.pid().is_some_and(|pid| {
            let killed = Command::new("kill").args([signal, &pid]).output();
            ok(killed).status.success()
        })
    }

    pub fn is_running(&self) -> bool {
        self.signal("-0")
    }

    /// As a crash, or the system when it runs out of memory.
    pub fn kill(&mut self) {
        assert!(self.signal("-9"));
        until("its end", 10, || !self.is_running());
    }

    pub fn start(&mut self) {
        let manager = self.host.path("bin/systemctl");
        ok(self.host.command(&manager).arg("restart").output());
        until("the recorder", 20, || self.status()["recording"] == true);
    }

    pub fn is_anywhere(&self, bytes: &[u8]) -> bool {
        !readable(&self.root(), &[bytes]).is_empty()
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!(
                "{}",
                fs::read_to_string(self.host.path("home/log")).unwrap_or_default()
            );
        }
        self.signal("-9");
    }
}

/// Which of `words` can be read in a file below `folder`.
fn readable<'a>(folder: &Path, words: &[&'a [u8]]) -> Vec<&'a [u8]> {
    let mut found = Vec::new();
    // Files come and go while this looks.
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(readable(&path, words));
        } else if let Ok(bytes) = fs::read(&path) {
            let has = |word: &&&[u8]| bytes.windows(word.len()).any(|window| window == **word);
            found.extend(words.iter().filter(has));
        }
    }
    found
}

/// Looks through all files again and again.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Vec<String>>,
}

impl Watcher {
    pub fn start(folder: &Path, words: &'static [&'static str]) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, folder) = (stop.clone(), folder.to_owned());
        let thread = thread::spawn(move || {
            let words: Vec<&[u8]> = words.iter().map(|word| word.as_bytes()).collect();
            let mut found = Vec::new();
            loop {
                let last = stopped.load(Ordering::Relaxed);
                let seen = readable(&folder, &words).into_iter();
                found.extend(seen.map(|word| String::from_utf8_lossy(word).into_owned()));
                if last || !found.is_empty() {
                    return found;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        Self { stop, thread }
    }

    /// What could be read at any time.
    pub fn stop(self) -> Vec<String> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread
            .join()
            .unwrap_or_else(|_| panic!("the watcher failed"))
    }
}
