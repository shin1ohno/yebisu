//! How wide gaps are beside what was lost in them, by the programs' own notes of
//! what they printed and when. Not run by default, for it takes minutes:
//! `cargo test -p yebisu-recorder --release --test program -- --ignored --nocapture widths`

use crate::{
    host::{Client, Host, binary, ok, some, until},
    installed::Installed,
};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    process::Command,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use yebisu_recall::{
    model::{Event, Gap, Moment},
    segment::Segment,
};

const STYLES: [&str; 5] = ["idle", "trickle", "busy", "screen", "still"];
/// A gap begins at most this long before anything happened: a proof is made in
/// every second and counts with the next one, and it says nothing of the last
/// second before it.
const LATE: u64 = 4_000;
/// After a kill it begins where the disk had everything: the masks keep output for
/// ten seconds, it is synced within five and written down every ten.
const LATE_ON_DISK: u64 = 27_000;
/// The recorder is back and has drawn everything so long after a fault is over.
const AFTER: u64 = 15_000;
/// A full-screen program that takes the wheel may have been scrolled for so long.
const SCROLLED: u64 = 46_000;

fn now() -> u64 {
    let since = ok(SystemTime::now().duration_since(UNIX_EPOCH));
    u64::try_from(since.as_millis()).unwrap_or(0)
}

/// Stands between the recorder and the core, and can hang up.
struct Between {
    open: Arc<Mutex<Vec<UnixStream>>>,
}

impl Between {
    fn start(host: &Host) -> Self {
        let (path, socket) = (host.path("between.sock"), host.socket());
        let listener = ok(UnixListener::bind(&path));
        let open = Arc::<Mutex<Vec<UnixStream>>>::default();
        let kept = open.clone();
        thread::spawn(move || {
            for ours in listener.incoming().flatten() {
                let Ok(theirs) = UnixStream::connect(&socket) else {
                    continue;
                };
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                for (from, to) in [(&ours, &theirs), (&theirs, &ours)] {
                    let (mut from, mut to) = (ok(from.try_clone()), ok(to.try_clone()));
                    kept.push(ok(from.try_clone()));
                    thread::spawn(move || {
                        let mut buffer = vec![0; 64 << 10];
                        while let Ok(read @ 1..) = from.read(&mut buffer) {
                            if to.write_all(&buffer[..read]).is_err() {
                                break;
                            }
                        }
                        // Whoever is left has to hear of it.
                        for stream in [&from, &to] {
                            let _ = stream.shutdown(Shutdown::Both);
                        }
                    });
                }
            }
        });
        let state = ok(fs::read_dir(host.path("state/herdr-core")))
            .flatten()
            .next();
        let lock = some(state, "session").path().join("core.lock");
        ok(fs::write(lock, path.display().to_string()));
        Self { open }
    }

    fn hang_up(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        for stream in open.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn signal(pid: &str, name: &str) {
    assert!(ok(Command::new("kill").args([name, pid]).status()).success());
}

/// Everything recorded of a terminal: which numbers, and every gap.
fn recorded(installed: &Installed, uid: &str) -> (HashSet<usize>, Vec<Gap>) {
    let to = installed.host.path("export");
    let _ = fs::remove_dir_all(&to);
    let (fine, said) = installed.call(&["export", uid, &to.display().to_string()]);
    assert!(fine, "{said}");
    let (mut text, mut gaps) = (Vec::new(), Vec::new());
    for index in 0..ok(fs::read_dir(&to)).count() {
        let path = to.join(format!("{index}.seg"));
        let segment = ok(Segment::decode(&ok(fs::read(path))));
        for entry in segment.entries().map(ok) {
            match some(entry.event, "known event") {
                Event::Output(bytes) | Event::Paint { bytes, .. } => text.extend(bytes),
                Event::Gap(gap) => gaps.push(gap),
                _ => {}
            }
        }
    }
    let text = String::from_utf8_lossy(&text);
    let numbers = text.match_indices('W').filter_map(|(at, _)| {
        let digits = text.get(at + 1..at + 9)?;
        text.get(at + 9..at + 17)
            .filter(|rest| *rest == " is said")?;
        digits.parse().ok()
    });
    (numbers.collect(), gaps)
}

/// Until when the recorder that stopped last had heard a terminal.
fn heard(installed: &Installed, uid: &str) -> u64 {
    let file = ok(fs::read(installed.root().join("heard")));
    let file: serde_json::Value = ok(serde_json::from_slice(&file));
    let all = some(file["heard"].as_array(), "list");
    let one = some(all.iter().find(|one| one[0] == uid), "terminal");
    some(one[1].as_u64(), "moment")
}

fn printed(log: &Path) -> Vec<(usize, u64)> {
    let log = ok(fs::read_to_string(log));
    let lines = log.lines().filter_map(|line| {
        let (number, at) = line.split_once(' ')?;
        Some((number.parse().ok()?, at.parse().ok()?))
    });
    lines.collect()
}

#[test]
#[ignore = "takes minutes"]
fn gaps_are_as_wide_as_what_may_be_lost() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    ok(fs::write(
        host.path("witness.py"),
        include_str!("witness.py"),
    ));
    let mut client = Client::new(&host);
    let program = host.path("witness.py").display().to_string();
    let terminals = STYLES.map(|style| {
        let log = host.path(&format!("out/{style}"));
        let argv = ["python3", &program, &log.display().to_string(), style];
        (style, client.run(&argv.map(str::to_owned), &json!({})), log)
    });
    let between = Between::start(&host);
    let mut installed = Installed::new(host);
    let (fine, said) = installed.call(&["install"]);
    assert!(fine, "{said}");
    let core = |installed: &Installed| {
        let mut client = Client::new(&installed.host);
        ok(client.call("server.status", &json!({})))["pid"].to_string()
    };
    let pid = |installed: &Installed| some(installed.pid(), "recorder");
    let calm = Duration::from_secs(50);
    let stop = Duration::from_secs(5);
    thread::sleep(calm);
    let terminals = terminals.map(|(style, address, log)| (style, installed.uid(&address), log));
    let mut faults: Vec<(&str, u64, u64)> = Vec::new();
    for fault in [
        "link cut",
        "recorder SIGTERM",
        "recorder SIGKILL",
        "recorder STOP 5 s",
        "recorder STOP 5 s, KILL",
        "core restart",
        "core SIGKILL",
        "core STOP 5 s",
        "core STOP 5 s, KILL",
    ] {
        let from = now();
        match fault {
            "link cut" => between.hang_up(),
            "recorder SIGTERM" => {
                let manager = installed.host.path("bin/systemctl");
                ok(installed.host.command(&manager).arg("disable").output());
                thread::sleep(Duration::from_secs(2));
                installed.start();
            }
            "recorder SIGKILL" => {
                installed.kill();
                thread::sleep(Duration::from_secs(2));
                installed.start();
            }
            "recorder STOP 5 s" => {
                let pid = pid(&installed);
                signal(&pid, "-STOP");
                thread::sleep(stop);
                signal(&pid, "-CONT");
            }
            "recorder STOP 5 s, KILL" => {
                signal(&pid(&installed), "-STOP");
                thread::sleep(stop);
                installed.kill();
                installed.start();
            }
            "core restart" => drop(installed.host.hc(&["server", "restart"])),
            "core SIGKILL" => signal(&core(&installed), "-KILL"),
            "core STOP 5 s" => {
                let pid = core(&installed);
                signal(&pid, "-STOP");
                thread::sleep(stop);
                signal(&pid, "-CONT");
            }
            _ => {
                let pid = core(&installed);
                signal(&pid, "-STOP");
                thread::sleep(stop);
                signal(&pid, "-KILL");
            }
        }
        if fault.starts_with("core") {
            until("the core", 30, || {
                Client::try_new(&installed.host).is_some()
            });
        }
        faults.push((fault, from, now()));
        thread::sleep(calm);
    }
    let manager = installed.host.path("bin/systemctl");
    ok(installed.host.command(&manager).arg("disable").output());
    let (fine, said) = installed.call(&["verify"]);
    assert!(fine, "{said}");

    let (mut wrong, mut early, mut all) = (Vec::new(), Vec::new(), 0);
    println!(
        "{:<24} {:<8} {:>5} {:>9} {:>9} {:>8} {:>6} {:>9}",
        "fault", "terminal", "lines", "from", "to", "width", "lost", "excess"
    );
    for (style, uid, log) in &terminals {
        let (found, gaps) = recorded(&installed, uid);
        let printed = printed(log);
        // What came after the last word is not known yet, and nobody says it is.
        let end = heard(&installed, uid);
        let lost: Vec<u64> = printed
            .iter()
            .filter(|(number, at)| *at < end && !found.contains(number))
            .map(|(_, at)| *at)
            .collect();
        let open: Vec<&Gap> = gaps.iter().filter(|gap| gap.lines != Some(0)).collect();
        for at in &lost {
            let at = Moment(*at);
            if !open.iter().any(|gap| (gap.from..=gap.to).contains(&at)) {
                wrong.push(format!("{style}: a line of {} is lost in silence", at.0));
            }
        }
        for (fault, from, to) in &faults {
            // What no fault explains is looked at below.
            let near = |gap: &&Gap| (*from..to + AFTER).contains(&gap.to.0);
            for gap in gaps.iter().filter(near) {
                let inside: Vec<u64> = lost
                    .iter()
                    .copied()
                    .filter(|at| (gap.from.0..=gap.to.0).contains(at))
                    .collect();
                let width = gap.to.since(gap.from);
                let cost = inside.iter().max().zip(inside.iter().min());
                let excess = width - cost.map_or(0, |(last, first)| last - first);
                let is_open = gap.lines != Some(0);
                println!(
                    "{fault:<24} {style:<8} {:>5} {:>8}ms {:>8}ms {width:>6}ms {:>6} {:>7}ms",
                    if is_open { "?" } else { "0" },
                    gap.from.0.cast_signed() - from.cast_signed(),
                    gap.to.0.cast_signed() - to.cast_signed(),
                    inside.len(),
                    if is_open { excess } else { 0 },
                );
                let most = match (*fault, *style) {
                    (fault, "still") if fault.contains("KILL") => SCROLLED + LATE_ON_DISK,
                    (_, "still") => SCROLLED + LATE,
                    (fault, _) if fault.contains("recorder") && fault.contains("KILL") => {
                        LATE_ON_DISK
                    }
                    _ => LATE,
                };
                all += 1;
                if gap.from.0 + most < *from {
                    early.push(format!("{fault}, {style}: {gap:?}"));
                }
            }
        }
        let is_explained = |gap: &&Gap| {
            let mut faults = faults.iter();
            faults.any(|(_, from, to)| (*from..to + AFTER).contains(&gap.to.0))
        };
        let others = gaps.iter().skip(1).filter(|gap| !is_explained(gap));
        others.for_each(|gap| wrong.push(format!("{style}: {gap:?} without a fault")));
        println!("{style}: {} printed, {} lost", printed.len(), lost.len());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // A core that a busy host holds up for a while proves nothing meanwhile.
    println!("begin earlier than they should: {early:#?}");
    assert!(early.len() * 5 <= all, "{} of {all}", early.len());
}
