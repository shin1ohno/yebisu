//! The whole program against the real herdr-core: installed, killed, started
//! again, asked, and told to forget. The oracle is the program in the terminal,
//! which numbers its lines and keeps a copy of its own.
//!
//! Set `YEBISU_HERDR_CORE_TEST_BINARY` to run these; without it they say so and
//! pass. A script stands in for the service manager, so nothing outside the
//! test's own folder is touched.
#![cfg(not(target_os = "ios"))]

#[allow(dead_code)]
#[path = "../capture/host.rs"]
mod host;
mod installed;
mod soak;
mod widths;

use host::{Client, Host, Plan, binary, ok, some, until};
use installed::{Installed, Watcher};
use serde_json::{Value, json};
use std::{fs, thread, time::Duration};
use yebisu_recall::{
    model::{Event, Gap},
    segment::Segment,
    sync::{Ask, Change, Frames, Tell, VERSION, ask, read_tell},
};

/// A made-up token of a known shape, in two parts so that nobody takes this file
/// for a leak.
const TOKEN: &str = concat!("ghp", "_Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9k");

/// The core keeps the last 20 seconds of it, much longer than any recorder is
/// away here.
fn plan(count: u32) -> Plan {
    Plan {
        count,
        lines: 2,
        pause: 16,
        linger: 600,
        ..Plan::default()
    }
}

/// Everything drawn and printed, and the gaps in which something may be missing.
/// It is what the disk has at this moment: after a restart that ends before it
/// for seconds, and for longer on a busy host. Whoever compares it with what was
/// printed waits for the last line first.
fn read_export(installed: &Installed, terminal: &str) -> (String, Vec<Gap>) {
    let to = installed.host.path("export");
    let _ = fs::remove_dir_all(&to);
    let folder = to.display().to_string();
    if !installed.call(&["export", terminal, &folder]).0 {
        // Nothing of it is stored yet.
        return (String::new(), Vec::new());
    }
    let (mut text, mut holes) = (Vec::new(), Vec::new());
    for index in 0..ok(fs::read_dir(&to)).count() {
        let segment = ok(Segment::decode(&ok(fs::read(
            to.join(format!("{index}.seg")),
        ))));
        for entry in segment.entries().map(ok) {
            match some(entry.event, "known event") {
                Event::Output(bytes) | Event::Paint { bytes, .. } => text.extend(bytes),
                Event::Gap(gap) if gap.lines != Some(0) => holes.push(gap),
                _ => {}
            }
        }
    }
    ok(fs::remove_dir_all(&to));
    (String::from_utf8_lossy(&text).into_owned(), holes)
}

#[test]
fn a_night_with_a_crash_in_it() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let shown = format!("export GITHUB_TOKEN={TOKEN}; echo 秘密の計画; sleep 600");
    let argv = ["bash", "-c", &format!("echo '{shown}'; {shown}")].map(str::to_owned);
    let secret = client.run(&argv, &json!({"name": "planner"}));
    let short = ["sh", "-c", "echo L000000 short; exit 3"].map(str::to_owned);
    let short = client.run(&short, &json!({}));
    until("the short one", 10, || client.ended(&short));
    let mut installed = Installed::new(host);
    let (fine, said) = installed.call(&["install"]);
    assert!(fine, "{said}");
    assert!(said.contains("recording: 1 terminals in session"), "{said}");
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // It has started itself once more, with one heap for all its threads.
        let pid = some(installed.pid(), "pid");
        let environment = ok(fs::read(format!("/proc/{pid}/environ")));
        let environment = String::from_utf8_lossy(&environment);
        let heap = environment.split('\0');
        let mut heap: Vec<&str> = heap.filter(|one| one.starts_with("MALLOC_")).collect();
        heap.sort_unstable();
        assert_eq!(
            heap,
            ["MALLOC_ARENA_MAX=1", "MALLOC_MMAP_THRESHOLD_=262144"]
        );
    }
    // From here on nothing readable may be in any file, at any time.
    let watcher = Watcher::start(
        &installed.root(),
        &[
            "abcdefghij",
            "L000000",
            "秘密の計画",
            "GITHUB_TOKEN",
            TOKEN,
            "planner",
            "printer.py",
        ],
    );

    let print = installed.host.print(&mut client, &plan(1500));
    print.go();
    until("some lines", 30, || print.printed() > 64 * 400);
    installed.kill();
    thread::sleep(Duration::from_millis(400));
    installed.start();
    until("the last line", 60, || print.printed() >= 64 * 1500);
    // It is stored once the masks let go of it, after ten seconds at most, and a
    // busy host takes its time.
    let stored = || read_export(&installed, &print.address);
    until("the last line on the disk", 90, || {
        thread::sleep(Duration::from_millis(300));
        stored().0.contains("L000001500 ")
    });

    let status = installed.status();
    assert_eq!(
        (&status["recording"], &status["terminals"]),
        (&json!(true), &json!(2))
    );
    let (fine, said) = installed.call(&["verify"]);
    assert!(fine, "{said}");
    let (text, holes) = stored();
    let copy = ok(fs::read_to_string(&print.copy));
    let missing = copy.lines().filter(|line| !text.contains(line)).count();
    assert!(
        missing == 0 || !holes.is_empty(),
        "{missing} lines are missing in silence"
    );
    assert_eq!(missing, 0, "the core still had every line");
    let (text, _) = read_export(&installed, "planner");
    assert!(text.contains("秘密の計画") && !text.contains(TOKEN));

    // Stopped as a service is, and started again.
    let (fine, said) = installed.call(&["install"]);
    assert!(fine, "{said}");
    let (fine, said) = installed.call(&["verify"]);
    assert!(fine, "{said}");

    forget(&installed, &secret);
    let found = watcher.stop();
    assert!(found.is_empty(), "readable: {found:?}");

    let (fine, said) = installed.call(&["uninstall"]);
    assert!(fine && installed.root().exists(), "{said}");
    assert!(!installed.is_running());
    let status = installed.status();
    assert_eq!(status["recording"], json!(false));
    let (fine, said) = installed.call(&["uninstall", "--forget-everything"]);
    assert!(fine && !installed.root().exists(), "{said}");
}

/// Forgets the terminal at `address`, which goes on, while the other one stays.
fn forget(installed: &Installed, address: &str) {
    let uid = installed.uid(address);
    let folder = installed.root().join("terminals").join(&uid);
    let kept: Vec<Vec<u8>> = ok(fs::read_dir(&folder))
        .map(|file| ok(fs::read(ok(file).path())))
        .collect();
    assert!(kept.len() >= 3);
    let mut pad = Pad::connect(installed);
    let (first, cursor) = pad.list(None);
    assert!(
        first
            .iter()
            .any(|change| matches!(change, Change::Added(_)))
    );

    assert!(installed.call(&["pause", address]).0);
    assert!(installed.call(&["resume", address]).0);
    let (fine, said) = installed.call(&["forget", address]);
    assert!(fine, "{said}");
    assert!(!folder.exists());
    thread::sleep(Duration::from_secs(3));
    assert!(!folder.exists(), "it is recorded again");
    // Not one block of any of its files is left anywhere.
    for bytes in kept {
        assert!(!installed.is_anywhere(&bytes[bytes.len() - 40..]));
    }
    let (fine, said) = installed.call(&["forget", &uid]);
    assert!(fine && said.contains("before"), "{said}");
    assert_eq!(installed.status()["terminals"], json!(1));
    let (changes, _) = pad.list(Some(cursor));
    let forgotten =
        |change: &Change| matches!(change, Change::Forgotten(of) if of.to_string() == uid);
    assert!(changes.iter().any(forgotten), "{changes:?}");
}

/// An iPad that runs `serve`.
struct Pad {
    process: std::process::Child,
}

impl Pad {
    fn connect(installed: &Installed) -> Self {
        let mut command = installed.command(&["serve"]);
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut pad = Self {
            process: ok(command.spawn()),
        };
        let hello = pad.ask(&Ask::Hello { version: VERSION });
        assert!(matches!(hello, Tell::Hello { health, .. } if health.recording));
        pad
    }

    fn ask(&mut self, question: &Ask) -> Tell {
        use std::io::{Read, Write};
        let input = some(self.process.stdin.as_mut(), "input");
        ok(input.write_all(&ok(ask(question))));
        ok(input.flush());
        let output = some(self.process.stdout.as_mut(), "output");
        let mut frames = Frames::default();
        loop {
            if let Some((_, payload)) = ok(frames.next_frame()) {
                return ok(read_tell(&payload));
            }
            let mut buffer = [0; 4096];
            let count = ok(output.read(&mut buffer));
            assert!(count > 0, "serve has ended");
            frames.push(&buffer[..count]);
        }
    }

    fn list(&mut self, after: Option<u64>) -> (Vec<Change>, u64) {
        match self.ask(&Ask::List { after }) {
            Tell::Changes { changes, next, .. } => (changes, next),
            other => panic!("no list: {other:?}"),
        }
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        // It ends with its input.
        let _ = self.process.wait();
    }
}

#[test]
fn a_host_without_a_service_manager_is_told_what_to_do() {
    let Some(binary) = binary() else { return };
    let installed = Installed::new(Host::start(binary));
    installed.without_manager();
    let (fine, said) = installed.call(&["install"]);
    assert!(!fine);
    assert!(said.contains(" run >/dev/null"), "{said}");
    // It is set up all the same, and can be started by hand.
    assert!(installed.root().join("host.json").exists());
    let status = installed.status();
    assert_eq!(
        (&status["recording"], &status["alive_at"]),
        (&json!(false), &Value::Null)
    );
    let (fine, said) = installed.call(&["install", "--dry-run"]);
    assert!(fine && said.contains("install would"), "{said}");
}
