//! Terminals that print while the recorder is killed again and again. Not run by
//! default: `cargo test -p yebisu-recorder --test program -- --ignored --nocapture`

use crate::{
    host::{Client, Host, Plan, binary, ok, some, until},
    installed::Installed,
};
use std::{
    collections::HashSet,
    fs, thread,
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::{Event, Gap, Moment},
    segment::Segment,
};

const TERMINALS: usize = 8;

/// Seconds it takes, from `YEBISU_SOAK_SECONDS`.
fn seconds() -> u64 {
    let set = std::env::var("YEBISU_SOAK_SECONDS").ok();
    set.and_then(|text| text.parse().ok()).unwrap_or(60)
}

/// Every numbered line of a recording with the moment it was recorded, and every
/// gap in which something may be missing.
fn recorded(installed: &Installed, address: &str) -> (HashSet<String>, Vec<Gap>) {
    let to = installed.host.path("export");
    let _ = fs::remove_dir_all(&to);
    if !installed
        .call(&["export", address, &to.display().to_string()])
        .0
    {
        // Nothing of it is stored yet.
        return (HashSet::new(), Vec::new());
    }
    let (mut text, mut holes) = (Vec::new(), Vec::new());
    for index in 0..ok(fs::read_dir(&to)).count() {
        let segment = ok(Segment::decode(&ok(fs::read(
            to.join(format!("{index}.seg")),
        ))));
        for entry in segment.entries().map(ok) {
            match some(entry.event, "known event") {
                Event::Output(bytes) => text.extend(bytes),
                Event::Paint { bytes, .. } => {
                    // A paint starts on a new screen. One that is long goes on in
                    // the output behind it, in the middle of a line.
                    text.push(b'\n');
                    text.extend(bytes);
                }
                Event::Gap(gap) if gap.lines != Some(0) => holes.push(gap),
                _ => {}
            }
        }
    }
    let text = String::from_utf8_lossy(&text);
    let starts = text.match_indices("L0").map(|(at, _)| at);
    let lines = starts.filter_map(|at| text.get(at..at + 63).map(str::to_owned));
    (lines.collect(), holes)
}

#[test]
#[ignore = "takes minutes"]
fn a_recorder_that_is_killed_all_the_time_loses_nothing_in_silence() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let mut installed = Installed::new(host);
    let (fine, said) = installed.call(&["install"]);
    assert!(fine, "{said}");
    let seconds = seconds();
    let plan = Plan {
        count: u32::try_from(seconds * 1000 / 16 * 2).unwrap_or(u32::MAX),
        // The core keeps the last 20 seconds of it.
        lines: 2,
        pause: 16,
        linger: 600,
        ..Plan::default()
    };
    let prints: Vec<_> = (0..TERMINALS)
        .map(|_| installed.host.print(&mut client, &plan))
        .collect();
    prints.iter().for_each(|print| print.go());
    let since = Instant::now();
    let mut kills = 0_u64;
    while since.elapsed().as_secs() < seconds {
        // No two runs of this length meet the same moment of the recorder's work.
        thread::sleep(Duration::from_millis(400 + kills * 1_237 % 6_000));
        installed.kill();
        thread::sleep(Duration::from_millis(kills * 97 % 500));
        installed.start();
        kills += 1;
    }
    until("the last lines", 120, || {
        prints
            .iter()
            .all(|print| print.printed() >= u64::from(plan.count) * 64)
    });
    let last = format!("L{:09} ", plan.count);
    for print in &prints {
        // It is on the screen, so no loss before it keeps it from being stored.
        until("the last line on the disk", 90, || {
            thread::sleep(Duration::from_millis(300));
            let (lines, _) = recorded(&installed, &print.address);
            lines.iter().any(|line| line.starts_with(&last))
        });
    }
    let (fine, said) = installed.call(&["verify"]);
    println!("{kills} kills\n{said}");
    assert!(fine);
    let (mut missing, mut holes) = (0, 0);
    for print in &prints {
        let (lines, gaps) = recorded(&installed, &print.address);
        let copy = ok(fs::read_to_string(&print.copy));
        let lost = copy.lines().filter(|line| !lines.contains(*line)).count();
        assert!(
            lost == 0 || !gaps.is_empty(),
            "{}: {lost} lines in silence",
            print.address
        );
        assert!(
            gaps.iter()
                .all(|gap| gap.from > Moment(0) && gap.from <= gap.to)
        );
        missing += lost;
        holes += gaps.len();
    }
    let all = TERMINALS as u64 * u64::from(plan.count);
    println!("{missing} of {all} lines are missing; {holes} gaps say that something may be");
}
