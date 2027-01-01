//! The recorded screen against the core's own, over programs that draw in all
//! the ways agents and their tools do. A difference here would be a false
//! alarm: nothing is lost while the recorder keeps up.

use crate::{
    host::{Client, Host, binary, ok, until},
    recorder::Inside,
    tape::{Replay, Tape},
};
use serde_json::json;
use std::{path::Path, process::Command, thread, time::Duration};
use yebisu_recall::model::{Entry, Event, Gap, GapCause, PaintReason};

fn shell(line: &str) -> Vec<String> {
    ["sh", "-c", line].map(str::to_owned).to_vec()
}

fn script(host: &Host, name: &str, arguments: &[&str]) -> Vec<String> {
    let name = host.path(name).display().to_string();
    let start = ["python3".to_owned(), name];
    let rest = arguments.iter().map(|one| (*one).to_owned());
    start.into_iter().chain(rest).collect()
}

/// Commits to page through, in a repository of this host's own.
fn history(host: &Host) -> String {
    let folder = host.path("repo");
    ok(std::fs::create_dir(&folder));
    let git = |arguments: &[&str]| {
        let mut git = host.command(Path::new("git"));
        git.current_dir(&folder)
            .args(["-c", "user.name=test", "-c", "user.email=test@localhost"])
            .args(arguments);
        let done = ok(git.output());
        assert!(done.status.success(), "git {arguments:?}");
    };
    git(&["init", "--quiet"]);
    for n in 0..40 {
        let text = format!("line {n}\n").repeat(n % 7 + 1);
        ok(std::fs::write(folder.join(format!("file-{}", n % 5)), text));
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", &format!("change number {n}")]);
    }
    folder.display().to_string()
}

/// Programs that run until they are stopped and draw in different ways, each in a
/// terminal. Every system has its own way to ask for some of them.
fn programs(host: &Host, client: &mut Client) -> Vec<(&'static str, String)> {
    let (colours, top) = if cfg!(target_os = "macos") {
        // `-G`, and a terminal to show them in, or the variable that forces them.
        ("CLICOLOR_FORCE=1 ls -laG", "top -s 1")
    } else {
        ("ls -la --color=always", "top -d 0.5")
    };
    let log = format!(
        "git -C {} -c color.ui=always log --graph --stat | less -R",
        history(host)
    );
    let list = [
        // Cells that move up and are painted again, as agents do.
        ("inline", script(host, "inline.py", &["600", "25"])),
        ("inline slow", script(host, "inline.py", &["600", "3"])),
        ("full screen", script(host, "screenful.py", &["3000"])),
        (
            "progress",
            shell(
                "i=0; while :; do i=$((i+1)); printf '\\r\\033[K%d%% of the download' $i; sleep 0.03; done",
            ),
        ),
        (
            "colours",
            shell(&format!(
                "while :; do {colours} /etc/ | head -90; sleep 0.4; done"
            )),
        ),
        (
            "margins",
            shell("printf '\\033[2J\\033[5;20r\\033[5;1H'; while :; do date; sleep 0.05; done"),
        ),
        ("top", shell(top)),
        ("less", shell("less +F /etc/services")),
        // Without a file beside the one it shows: others show it, too.
        ("vim", shell("vim -n -u NONE /etc/services")),
        ("git", shell(&log)),
    ];
    let is_here = |name: &str| {
        let named = ["top", "less", "vim", "git"].contains(&name);
        let which = || {
            Command::new("sh")
                .args(["-c", &format!("command -v {name}")])
                .output()
        };
        !named || which().is_ok_and(|found| found.status.success())
    };
    let here = list.into_iter().filter(|(name, _)| is_here(name));
    here.map(|(name, argv)| (name, client.run(&argv, &json!({}))))
        .collect()
}

/// A program that ends at once draws nothing, and would be compared with nothing.
fn all_run(client: &mut Client, programs: &[(&str, String)]) {
    for (name, address) in programs {
        if client.ended(address) {
            let said = client.call("terminal.read", &json!({"terminal": address, "lines": 20}));
            let said = format!("{said:?}");
            let said: String = said.chars().take(600).collect();
            panic!("{name} does not run here: {said}");
        }
    }
}

fn kill(client: &mut Client, programs: &[(&str, String)]) {
    for (_, address) in programs {
        client
            .call("terminal.kill", &json!({"terminal": address}))
            .ok();
    }
}

/// Stops the recorder once it has the end of every program.
fn finish(recorder: Inside, programs: &[(&str, String)]) -> Vec<Tape> {
    until("the ends", 60, || {
        let tapes = Tape::all(&recorder.tapes);
        tapes.iter().filter(|tape| tape.ended).count() >= programs.len()
    });
    println!("{:?}", recorder.stats());
    let tapes = recorder.stop();
    programs
        .iter()
        .map(|(_, address)| Tape::of(&tapes, address))
        .collect()
}

/// Everything it says is missing though nothing is. One that has filled the screen
/// before it could be attached hides what it printed first; that is declared, and no
/// difference.
fn false_alarms(name: &str, tape: &Tape) -> Vec<Gap> {
    let mut holes = tape.holes();
    holes.retain(|gap| gap.cause != GapCause::BeforeRecording);
    if let Some(gap) = holes.first() {
        // What led to the first of them.
        println!("{name}: {holes:?}");
        let end = tape
            .entries
            .iter()
            .position(|entry| entry.event == Event::Gap(*gap));
        let end = end.map_or(tape.entries.len(), |end| end + 2);
        for entry in tape.entries.iter().take(end).skip(end.saturating_sub(12)) {
            println!("   {} {}", entry.at.0 % 1_000_000, short(&entry.event));
        }
        let mut screen = Replay::new(200, 120);
        let played = tape.entries.iter().take(end);
        let mut shown = [Vec::new(), Vec::new()];
        for entry in played {
            shown[0] = match entry.event {
                Event::Paint { .. } => screen.lines(),
                _ => std::mem::take(&mut shown[0]),
            };
            screen.play(&entry.event);
        }
        shown[1] = screen.lines();
        let differ = shown[0]
            .iter()
            .zip(&shown[1])
            .filter(|(ours, core)| ours != core);
        for (ours, core) in differ.take(6) {
            println!("   recorded {ours:?}\n   the core {core:?}");
        }
    }
    holes
}

fn short(event: &Event) -> String {
    match event {
        Event::Output(bytes) | Event::Paint { bytes, .. } => {
            let start = String::from_utf8_lossy(&bytes[..bytes.len().min(160)]).into_owned();
            format!("{} bytes {start:?}", bytes.len())
        }
        other => format!("{other:?}"),
    }
}

#[test]
fn a_recorded_screen_is_the_cores_screen() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::with(&host, |options| {
        options.compare_every = Duration::from_millis(50)
    });
    let mut client = Client::new(&host);
    let programs = programs(&host, &mut client);
    thread::sleep(Duration::from_secs(6));
    all_run(&mut client, &programs);
    // A person joins all of them, smaller, and leaves again.
    let mut person = Client::new(&host);
    for (_, address) in &programs {
        person.sit(address, 90, 35);
    }
    thread::sleep(Duration::from_secs(4));
    drop(person);
    thread::sleep(Duration::from_secs(5));
    all_run(&mut client, &programs);
    kill(&mut client, &programs);
    let tapes = finish(recorder, &programs);
    let mut wrong = 0;
    for ((name, _), tape) in programs.iter().zip(&tapes) {
        let compared = |entry: &&Entry| matches!(entry.event, Event::Compared { rows: 1.., .. });
        let compared = tape.entries.iter().filter(compared).count();
        println!(
            "{name}: compared {compared}, {:?}, {:?}",
            tape.paints(),
            tape.gaps()
        );
        wrong += false_alarms(name, tape).len();
        assert!(compared > 0, "{name} was never compared");
    }
    assert_eq!(wrong, 0);
}

/// The pages of `sized.py` in a recording: how many there are, how many a player draws
/// before the size they were made for, and how many behind a later one.
fn pages(tape: &Tape) -> [usize; 3] {
    let sizes = tape.entries.iter().filter_map(|entry| match entry.event {
        Event::Size { cols, rows } => Some((cols, rows)),
        _ => None,
    });
    let mut next = sizes.peekable();
    let mut now = (0, 0);
    let mut found = [0; 3];
    for entry in &tape.entries {
        let bytes = match &entry.event {
            Event::Size { .. } => {
                now = next.next().unwrap_or(now);
                continue;
            }
            Event::Output(bytes) => bytes,
            _ => continue,
        };
        let text = String::from_utf8_lossy(bytes);
        for page in text.split(" for ").skip(1) {
            let size = page
                .split_once('.')
                .and_then(|(size, _)| size.split_once('x'));
            let Some((Ok(cols), Ok(rows))) = size.map(|(c, r)| (c.parse(), r.parse())) else {
                continue;
            };
            found[0] += 1;
            let is_early = next.peek() == Some(&(cols, rows));
            found[1] += usize::from(is_early && (cols, rows) != now);
            found[2] += usize::from(!is_early && (cols, rows) != now);
        }
    }
    found
}

/// The word on a new size and what a program draws for it come from the core in any
/// order when it is busy. Neither passes for a loss, and a player sees them in the
/// right one.
#[test]
fn a_new_size_stands_before_what_was_drawn_for_it() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::with(&host, |options| {
        options.compare_every = Duration::from_millis(400)
    });
    let mut client = Client::new(&host);
    let mut programs = programs(&host, &mut client);
    for (name, pause) in [
        ("sized", "0"),
        ("sized", "0"),
        ("sized", "0"),
        ("sized", "0"),
        ("sized", "0"),
        ("sized and busy", "20"),
        ("sized and slow", "400"),
    ] {
        let argv = script(&host, "sized.py", &[pause]);
        programs.push((name, client.run(&argv, &json!({}))));
    }
    thread::sleep(Duration::from_secs(1));
    all_run(&mut client, &programs);
    for round in 0..12 {
        let mut person = Client::new(&host);
        for (_, address) in &programs {
            person.sit(address, 90 - round, 35);
        }
        thread::sleep(Duration::from_millis(300));
        // All of them change at once, and the core has to say it of each.
        drop(person);
        thread::sleep(Duration::from_millis(300));
    }
    // Each is compared once more, by turns. Those that never rest may have to wait on a
    // busy host, and would say nothing else.
    let rests = |name: &str| ["less", "vim", "git", "sized"].contains(&name);
    until("the comparisons", 120, || {
        let is_compared = |(name, address): &(&str, String)| {
            let tape = Tape::of(&recorder.tapes, address);
            let since = tape.entries.iter().rev().map(|entry| &entry.event);
            let since = since.take_while(|event| !matches!(event, Event::Size { .. }));
            let compared = |event: &Event| matches!(event, Event::Compared { rows: 1.., .. });
            !rests(name) || since.into_iter().any(compared)
        };
        programs.iter().all(is_compared)
    });
    thread::sleep(Duration::from_secs(2));
    all_run(&mut client, &programs);
    kill(&mut client, &programs);
    let tapes = finish(recorder, &programs);
    let (mut wrong, mut misplaced) = (0, 0);
    for ((name, _), tape) in programs.iter().zip(&tapes) {
        wrong += false_alarms(name, tape).len();
        let redrawn = tape
            .paints()
            .into_iter()
            .filter(|paint| *paint == PaintReason::Redrawn);
        println!("{name}: drawn again {} times", redrawn.count());
        if name.starts_with("sized") {
            let [all, early, late] = pages(tape);
            println!("  {all} pages, {early} before their size, {late} behind a later one");
            assert!(all > 12, "{name} drew {all} pages");
            // Of one that never rests nobody knows which page answers the change.
            misplaced += if *name == "sized" { early } else { 0 };
        }
    }
    assert_eq!((wrong, misplaced), (0, 0));
}
