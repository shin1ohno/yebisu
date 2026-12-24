//! A private herdr-core with its own home, state and socket, as
//! `crates/yebisu/src/core/live_core_tests.rs` starts one. It ends with the
//! value, together with everything that was started inside it.

use crate::{Error, Result};
use rustix::event::{PollFd, PollFlags, Timespec};
use sheprd_core_client::{Core, Endpoint};
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

const START: Duration = Duration::from_secs(10);
/// How long the connection's worker may wait in a read, unless it is kicked.
const READ: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 10_000_000,
};
const WRITE: Duration = Duration::from_secs(5);

/// The core's socket for a worker that writes only between two reads: a
/// kick ends the read, so that a key leaves at once.
struct Wakeable {
    stream: UnixStream,
    /// `None` once nobody can kick.
    kicked: Option<UnixStream>,
}

/// Wakes the worker of one connection; call it after a write was queued.
#[derive(Debug)]
pub struct Kick(UnixStream);

impl Kick {
    pub fn wake(&self) {
        // A full pipe has already woken it.
        let _ = (&self.0).write(&[0]);
    }
}

impl Read for Wakeable {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut ready = vec![PollFd::new(&self.stream, PollFlags::IN)];
        ready.extend(
            self.kicked
                .iter()
                .map(|kicked| PollFd::new(kicked, PollFlags::IN)),
        );
        rustix::event::poll(&mut ready, Some(&READ))?;
        let data = !ready[0].revents().is_empty();
        let kick = ready
            .get(1)
            .is_some_and(|kicked| !kicked.revents().is_empty());
        if kick
            && let Some(kicked) = &mut self.kicked
            && matches!(kicked.read(&mut [0; 64]), Ok(0))
        {
            self.kicked = None;
        }
        if data {
            return self.stream.read(buffer);
        }
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for Wakeable {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[derive(Debug)]
pub struct Sandbox {
    pub dir: PathBuf,
    binary: PathBuf,
    child: Child,
    mock: Option<Child>,
    vars: Vec<(&'static str, OsString)>,
}

impl Sandbox {
    pub fn start(binary: &Path) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Unix socket paths are short; keep the directory name short too.
        let dir = std::env::temp_dir().join(format!(
            "yl{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for name in ["home", "config", "state", "run", "work"] {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).map_err(Error::at(path))?;
        }
        let at = |name: &str| dir.join(name).into_os_string();
        let vars = vec![
            ("HC_SESSION", OsString::from("live")),
            ("HC_SOCKET", at("c.sock")),
            ("HOME", at("home")),
            ("LANG", OsString::from("C.UTF-8")),
            ("PATH", OsString::from("/usr/bin:/bin")),
            ("SHELL", OsString::from("/bin/sh")),
            ("TERM", OsString::from("xterm-256color")),
            ("XDG_CONFIG_HOME", at("config")),
            ("XDG_RUNTIME_DIR", at("run")),
            ("XDG_STATE_HOME", at("state")),
        ];
        let child = command(binary, &vars)
            .arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(Error::at(binary))?;
        let sandbox = Self {
            dir,
            binary: binary.to_owned(),
            child,
            mock: None,
            vars,
        };
        let deadline = Instant::now() + START;
        while UnixStream::connect(sandbox.dir.join("c.sock")).is_err() {
            if Instant::now() >= deadline {
                return Err(Error::Timeout("herdr-core did not listen".to_owned()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(sandbox)
    }

    /// The empty directory the recorded program may write to.
    pub fn run_dir(&self) -> PathBuf {
        self.dir.join("work")
    }

    pub fn connect(&self) -> Result<(Core, Kick)> {
        let endpoint = Endpoint::resolve(|name| {
            self.vars
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
        })?;
        let stream = UnixStream::connect(&endpoint.socket).map_err(Error::at(endpoint.socket))?;
        stream.set_write_timeout(Some(WRITE))?;
        let (kick, kicked) = UnixStream::pair()?;
        kick.set_nonblocking(true)?;
        kicked.set_nonblocking(true)?;
        Ok((
            Core::over(Wakeable {
                stream,
                kicked: Some(kicked),
            })?,
            Kick(kick),
        ))
    }

    /// `hc <args>` against this core only.
    pub fn hc(&self) -> Command {
        command(&self.binary, &self.vars)
    }

    /// Starts mock_llm.py on a free port and returns its URL.
    pub fn start_mock<'a>(
        &mut self,
        script: &Path,
        settings: impl IntoIterator<Item = (&'a String, &'a String)>,
    ) -> Result<String> {
        let file = self.dir.join("mock.url");
        let child = Command::new("python3")
            .arg("-I")
            .arg(script)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("MOCK_PORT", "0")
            .env("MOCK_LOG", self.dir.join("mock.log"))
            .envs(settings)
            .env("MOCK_PORT_FILE", &file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(Error::at(script))?;
        self.mock = Some(child);
        let deadline = Instant::now() + START;
        loop {
            if let Ok(url) = std::fs::read_to_string(&file) {
                return Ok(url.trim().to_owned());
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(format!(
                    "{} did not listen",
                    script.display()
                )));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether the model endpoint this recording talks to still runs.
    pub fn mock_lives(&mut self) -> bool {
        self.mock
            .as_mut()
            .is_none_or(|mock| matches!(mock.try_wait(), Ok(None)))
    }

    /// Ends processes that outlived their terminal (Codex leaves servers
    /// behind). Only one that was started with this sandbox's own directory
    /// in its environment is touched.
    fn reap(&self) {
        let own = self.dir.as_os_str().as_bytes();
        let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        for entry in entries {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse::<i32>().ok()) else {
                continue;
            };
            let Ok(environment) = std::fs::read(entry.path().join("environ")) else {
                continue;
            };
            let ours = environment
                .windows(own.len() + 1)
                .any(|part| part.starts_with(own) && matches!(part[own.len()], b'/' | 0));
            if ours && let Some(pid) = rustix::process::Pid::from_raw(pid) {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
            }
        }
    }
}

fn command(binary: &Path, vars: &[(&'static str, OsString)]) -> Command {
    let mut command = Command::new(binary);
    command
        .env_clear()
        .envs(vars.iter().map(|(name, value)| (name, value)));
    command
}

fn end(child: &mut Child, patience: Duration) {
    let deadline = Instant::now() + patience;
    while child.try_wait().ok().flatten().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self
            .hc()
            .args(["server", "stop"])
            .stdin(Stdio::null())
            .output();
        end(&mut self.child, START);
        if let Some(mock) = &mut self.mock {
            end(mock, Duration::ZERO);
        }
        self.reap();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
