//! The recorder is not felt: no terminal changes its size because of it.

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, until},
    oracle::{Times, judge},
    recorder::{Inside, Outside},
    tape::Tape,
};
use std::{fs, sync::atomic::Ordering, thread, time::Duration};
use yebisu_recall::model::{Event, Gap, GapCause};

/// Settles what a wrong attach would have moved by now.
fn moment() {
    thread::sleep(Duration::from_millis(400));
}

fn watched(host: &Host, client: &mut Client) -> Print {
    let plan = Plan {
        count: 20_000,
        linger: 60,
        winch: true,
        ..Plan::default()
    };
    let print = host.print(client, &plan);
    until("the program", 10, || !print.sizes().is_empty());
    print
}

/// A terminal of a person's size on a core that has restarted since: nobody
/// types in it, and whoever attaches and leaves would make it 200x120.
fn abandoned(host: &Host) -> Print {
    let mut client = Client::new(host);
    let print = watched(host, &mut client);
    let mut person = Client::new(host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    host.hc(&["server", "restart"]);
    print
}

/// What the program heard of its size, and what the core says.
fn is_unmoved(host: &Host, print: &Print, when: &str) {
    let size = Client::new(host).size(&print.address);
    assert_eq!(size, (100, 30), "{when}");
    assert_eq!(print.sizes(), ["200x120", "100x30"], "{when}");
}

/// The screens read of a terminal that nobody could join are all declared.
fn is_declared(tape: &Tape, print: &Print, when: &str) {
    let verdict = judge(tape, print);
    println!("{when}: {verdict}");
    assert_eq!((verdict.undeclared, verdict.wrong), (0, 0), "{when}");
    assert!(verdict.covered == 0 && !tape.holes().is_empty(), "{when}");
    assert!(tape.text().contains("L0000"), "{when}: nothing was read");
}

#[test]
fn no_end_of_a_recorder_moves_an_abandoned_terminal() {
    let Some(binary) = binary() else { return };
    for end in ["stopped", "killed", "refused", "replaced"] {
        let host = Host::start(binary.clone());
        let print = abandoned(&host);
        print.go();
        let tapes = if end == "killed" {
            let recorder = Outside::start(&host);
            thread::sleep(Duration::from_secs(3));
            is_unmoved(&host, &print, "beside a recorder");
            let tapes = recorder.tapes.clone();
            recorder.kill();
            tapes
        } else {
            let recorder = Inside::start(&host);
            thread::sleep(Duration::from_secs(3));
            assert_eq!(recorder.stats().aside, 1);
            if end == "refused" {
                recorder.trouble.refuse.store(1, Ordering::Relaxed);
                thread::sleep(Duration::from_secs(3));
                is_unmoved(&host, &print, "after a refused write");
                recorder.trouble.refuse.store(0, Ordering::Relaxed);
            }
            let tapes = recorder.stop();
            if end == "replaced" {
                Inside::start(&host).stop()
            } else {
                tapes
            }
        };
        moment();
        is_unmoved(&host, &print, end);
        is_declared(&Tape::of(&tapes, &print.address), &print, end);
    }
}

/// The lines of the program on each screen that was read, and when that was.
fn looks(tape: &Tape) -> Vec<(u64, Vec<usize>)> {
    let paints = tape.entries.iter().filter_map(|entry| match &entry.event {
        Event::Paint { bytes, .. } => Some((entry.at.0, String::from_utf8_lossy(bytes))),
        _ => None,
    });
    let number = |line: &str| line.strip_prefix('L')?.get(..9)?.parse().ok();
    let looks = paints.map(|(at, text)| (at, text.lines().filter_map(number).collect()));
    looks
        .filter(|(_, lines): &(u64, Vec<usize>)| !lines.is_empty())
        .collect()
}

/// Forty lines a second, on a screen of thirty rows, which each line leaves after 0.7
/// seconds: four looks a second see every one of them. What they say about the time
/// between them is one thing and the truth. On a host that stalls a look may come too
/// late; that is in the gap, and the looks stay whole and frequent.
#[test]
fn an_abandoned_terminal_is_read_while_it_prints() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 400,
        lines: 2,
        pause: 50,
        linger: 60,
        winch: true,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    until("the program", 10, || !print.sizes().is_empty());
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    host.hc(&["server", "restart"]);
    drop(person);
    let recorder = Inside::start(&host);
    moment();
    // Long enough for the looks to be rare: what it prints calls for one.
    thread::sleep(Duration::from_secs(9));
    print.go();
    until("the lines", 60, || print.is_done());
    moment();
    let tapes = recorder.stop();
    is_unmoved(&host, &print, "read while it printed");
    let tape = Tape::of(&tapes, &print.address);
    let looks = looks(&tape);
    for (at, lines) in &looks {
        let (first, last) = (lines[0], lines[lines.len() - 1]);
        let whole = last - first + 1 == lines.len() && (first == 1 || lines.len() >= 28);
        assert!(whole, "the look at {at} has {lines:?}");
    }
    let mut pauses: Vec<u64> = looks.windows(2).map(|two| two[1].0 - two[0].0).collect();
    let missing = (1..=400).filter(|n| !looks.iter().any(|(_, lines)| lines.contains(n)));
    let times = Times::read(&print);
    // How long each of them stood on the screen, and between which looks.
    let missing: Vec<_> = missing
        .map(|line| {
            let next = looks.partition_point(|(_, lines)| lines[0] < line);
            let pause = looks[next.min(looks.len() - 1)].0 - looks[next.saturating_sub(1)].0;
            (line, times.of((line + 29).min(400)) - times.of(line), pause)
        })
        .collect();
    pauses.sort_unstable();
    let usual = pauses[pauses.len() / 2];
    println!(
        "{} looks, usually {usual} ms apart, at most {:?}; in none of them, with the time it stood \
         and that between the looks: {missing:?}",
        looks.len(),
        pauses.last()
    );
    assert!(
        usual <= 600,
        "a line stands for 700 ms, and looks are {usual} ms apart"
    );
    // A line that stood for half a second is missing only where no look came meanwhile.
    let unseen = |(_, stood, pause): &&(usize, u64, u64)| *stood > 500 && *pause <= 500;
    assert_eq!(missing.iter().find(unseen), None);
    assert!(missing.len() <= 40, "too many lines are in no look");
    assert_eq!(judge(&tape, &print).undeclared, 0);
    let holes = tape.holes();
    assert_eq!(holes[0].cause, GapCause::BeforeRecording);
    let looks = Gap::joined(holes[1..].to_vec());
    assert!(
        looks.iter().all(|gap| gap.cause == GapCause::ScreensOnly),
        "{looks:?}"
    );
    let last = looks.iter().map(|gap| gap.to.since(gap.from)).max();
    assert!(last >= Some(8_000), "ten seconds of output: {looks:?}");
}

#[test]
fn an_abandoned_terminal_is_joined_when_a_person_comes_back() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let print = abandoned(&host);
    let recorder = Inside::start(&host);
    moment();
    is_unmoved(&host, &print, "beside a recorder");
    // The core sizes it for the person, and so may be left again. Settings that
    // changed within the last second would leave a doubt.
    thread::sleep(Duration::from_millis(1200));
    let mut person = Client::new(&host);
    person.sit(&print.address, 120, 40);
    until("the person's size", 5, || print.sizes().len() == 3);
    until("the stream", 5, || recorder.stats().aside == 0);
    print.go();
    until("some lines", 30, || print.printed() >= 5000 * 64);
    drop(person);
    let mut client = Client::new(&host);
    until("the headless size", 5, || {
        client.size(&print.address) == (200, 120)
    });
    until("the lines", 60, || print.is_done());
    moment();
    let tapes = recorder.stop();
    moment();
    assert_eq!(print.sizes(), ["200x120", "100x30", "120x40", "200x120"]);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = judge(&tape, &print);
    println!("joined with a person: {verdict} {:?}", tape.gaps());
    let faults = (verdict.undeclared, verdict.repeated, verdict.wrong);
    assert_eq!((verdict.lost, faults), (0, (0, 0, 0)));
}

/// The owner changes the size of terminals nobody types in while the recorder
/// sits there. Until it has to go, it does nothing that would apply it.
#[test]
fn a_changed_headless_size_is_not_applied_by_the_recorder() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::with(&host, |options| {
        options.compare_every = Duration::from_millis(100);
    });
    let mut client = Client::new(&host);
    let print = watched(&host, &mut client);
    print.go();
    until("some lines", 10, || print.printed() >= 500 * 64);
    let compared = recorder.stats().compared;
    let config = host.path("config/herdr-core/config.toml");
    ok(fs::write(config, "headless = \"150x50\"\n"));
    // It would have compared the screen, and it has to give up the stream.
    recorder.trouble.refuse.store(1, Ordering::Relaxed);
    thread::sleep(Duration::from_secs(1));
    recorder.trouble.refuse.store(0, Ordering::Relaxed);
    thread::sleep(Duration::from_secs(7));
    println!("compared {compared} times, then {:?}", recorder.stats());
    assert_eq!(client.size(&print.address), (200, 120));
    assert_eq!(print.sizes(), ["200x120"]);
    // Its end applies the new size: the one ending that cannot be hidden.
    drop(recorder.stop());
}

#[test]
fn a_recorder_that_joins_a_person_changes_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    // A terminal made within the first two seconds of a core counts as one the
    // core may have adopted.
    thread::sleep(Duration::from_millis(2100));
    let print = watched(&host, &mut client);
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    let recorder = Inside::start(&host);
    moment();
    assert_eq!(client.size(&print.address), (100, 30));
    drop(person);
    until("the headless size", 5, || {
        client.size(&print.address) == (200, 120)
    });
    drop(recorder.stop());
    moment();
    assert_eq!(print.sizes(), ["200x120", "100x30", "200x120"]);
}

#[test]
fn sizes_are_recorded_where_they_change() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let print = watched(&host, &mut client);
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    moment();
    let tape = Tape::of(&recorder.stop(), &print.address);
    let sizes: Vec<_> = tape
        .entries
        .iter()
        .filter_map(|entry| match entry.event {
            Event::Size { cols, rows } => Some((cols, rows)),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [(200, 120), (100, 30)]);
}
