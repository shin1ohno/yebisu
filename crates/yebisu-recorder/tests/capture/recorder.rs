//! A recorder under test: in this process, or in one of its own that can be
//! stopped, killed and measured.

use crate::{
    host::{Host, ok, some, until},
    tape::{Tapes, Trouble},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};
use yebisu_recall::model::HostId;
use yebisu_recorder::capture::{Capture, Options, Sinks, Stats};

const FOLDER: &str = "YEBISU_TEST_TAPES";
const EAGER: &str = "YEBISU_TEST_EAGER";

fn options() -> Options {
    Options::new(HostId([7; 16]))
}

fn sinks(folder: PathBuf, trouble: Arc<Trouble>) -> Sinks {
    Box::new(move |_| Ok(Box::new(Tapes::new(&folder, trouble.clone()))))
}

/// A recorder in this process.
pub struct Inside {
    capture: Capture,
    pub tapes: PathBuf,
    pub trouble: Arc<Trouble>,
}

impl Inside {
    pub fn start(host: &Host) -> Self {
        Self::with(host, |_| {})
    }

    pub fn with(host: &Host, change: impl FnOnce(&mut Options)) -> Self {
        let mut options = options();
        options.state_home = host.path("state");
        options.core_config = host.path("config/herdr-core/config.toml");
        change(&mut options);
        let (tapes, trouble) = (host.path("tapes"), Arc::<Trouble>::default());
        let capture = ok(Capture::start(
            options,
            sinks(tapes.clone(), trouble.clone()),
        ));
        until("the recorder", 10, || capture.stats().connections > 0);
        Self {
            capture,
            tapes,
            trouble,
        }
    }

    pub fn stats(&self) -> Stats {
        self.capture.stats()
    }

    /// Waits until what it was told to record has ended, then stops it.
    pub fn finish(self, terminals: usize) -> PathBuf {
        ended(&self.tapes, terminals);
        ok(self.capture.stop());
        self.tapes
    }

    pub fn stop(self) -> PathBuf {
        ok(self.capture.stop());
        self.tapes
    }
}

/// Waits until `terminals` recordings are complete.
pub fn ended(tapes: &Path, terminals: usize) {
    until("the recordings to end", 60, || {
        let found = fs::read_dir(tapes).into_iter().flatten().flatten();
        found
            .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "ended"))
            .count()
            >= terminals
    });
}

/// A recorder in a process of its own: this test program, as [`serve`].
pub struct Outside {
    child: Child,
    pub tapes: PathBuf,
}

impl Outside {
    pub fn start(host: &Host) -> Self {
        Self::with(host, |_| {})
    }

    /// One that compares its screens all the time.
    pub fn eager(host: &Host) -> Self {
        Self::with(host, |command| {
            command.env(EAGER, "1");
        })
    }

    fn with(host: &Host, change: impl FnOnce(&mut Command)) -> Self {
        let tapes = host.path("tapes");
        let ready = host.path("tapes/ready");
        // It may be left from a recorder before this one.
        let _ = fs::remove_file(&ready);
        let mut command = host.command(&ok(env::current_exe()));
        command
            .args(["--exact", "a_recorder_of_its_own", "--nocapture"])
            .env(FOLDER, &tapes)
            .stdout(Stdio::null());
        change(&mut command);
        let child = ok(command.spawn());
        until("the recorder", 10, || ready.exists());
        Self { child, tapes }
    }

    pub fn signal(&self, name: &str) {
        let pid = self.child.id().to_string();
        assert!(ok(Command::new("kill").args([name, &pid]).status()).success());
    }

    pub fn kill(mut self) {
        ok(self.child.kill());
        ok(self.child.wait());
    }

    /// Processor seconds used so far, and resident kilobytes now and at most.
    pub fn usage(&self) -> (f64, u64, u64) {
        usage(self.child.id())
    }
}

/// The body of the test that is a recorder when it is asked to be one.
pub fn serve() {
    let Some(tapes) = env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let mut options = options();
    if env::var_os(EAGER).is_some() {
        // Far more often than anybody needs: a false alarm would show.
        options.compare_every = Duration::from_millis(200);
    }
    let capture = ok(Capture::start(
        options,
        sinks(tapes.clone(), Arc::default()),
    ));
    while capture.stats().connections == 0 {
        thread::sleep(Duration::from_millis(2));
    }
    ok(fs::write(tapes.join("ready"), ""));
    while capture.is_running() {
        thread::sleep(Duration::from_millis(500));
    }
    ok(capture.stop());
}

/// Processor seconds, resident and peak resident kilobytes of a process.
pub fn usage(pid: u32) -> (f64, u64, u64) {
    let stat = ok(fs::read_to_string(format!("/proc/{pid}/stat")));
    let fields: Vec<&str> = some(stat.rsplit_once(')'), "process")
        .1
        .split_whitespace()
        .collect();
    let ticks = |at: usize| {
        fields
            .get(at)
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let status = ok(fs::read_to_string(format!("/proc/{pid}/status")));
    let kilobytes = |name: &str| {
        let line = status.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|line| line.trim().trim_end_matches(" kB").parse().ok())
            .unwrap_or(0)
    };
    // Linux counts processor time in hundredths of a second for everyone.
    (
        (ticks(11) + ticks(12)) / 100.0,
        kilobytes("VmRSS:"),
        kilobytes("VmHWM:"),
    )
}
