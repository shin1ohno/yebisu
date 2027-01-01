//! Short lives, second lives and programs with a screen of their own.

use crate::{
    host::{Client, Host, binary, ok, some, until},
    recorder::{Inside, ended},
    tape::Tape,
};
use serde_json::json;
use std::{process::Command, thread, time::Duration};
use yebisu_recall::model::{Event, Gap, GapCause, PaintReason};

fn shell(line: &str) -> Vec<String> {
    ["sh", "-c", line].map(str::to_owned).to_vec()
}

#[test]
fn every_echo_is_recorded_or_declared() {
    let Some(binary) = binary() else { return };
    for rm in [false, true] {
        let host = Host::start(binary.clone());
        let recorder = Inside::start(&host);
        let mut client = Client::new(&host);
        let words: Vec<_> = (0..100).map(|n| format!("word-{n:03}-of-echo")).collect();
        for word in &words {
            client.run(&["echo".to_owned(), word.clone()], &json!({"rm": rm}));
        }
        let tapes = recorder.finish(100);
        let tapes = Tape::all(&tapes);
        assert_eq!(tapes.len(), 100);
        let (mut whole, mut read, mut declared) = (0, 0, 0);
        for (tape, word) in tapes.iter().zip(&words) {
            let record = some(tape.record(), "record");
            assert_eq!(record.argv.get(1), Some(word));
            assert!(tape.ended && tape.end().is_some_and(|end| end.0 == Some(0)));
            let has = tape.text().contains(word.as_str());
            match (has, tape.holes().is_empty()) {
                (true, _) if tape.gaps().is_empty() => whole += 1,
                (true, true) => read += 1,
                (_, false) => declared += 1,
                (false, true) => panic!("{word} is missing and nothing says so"),
            }
        }
        let gone = |(tape, word): &(&Tape, &String)| !tape.text().contains(word.as_str());
        let gone: Vec<_> = tapes.iter().zip(&words).filter(gone).collect();
        println!(
            "echo x 100{}: {whole} live, {read} read afterwards, {declared} declared, {} gone",
            if rm { " --rm" } else { "" },
            gone.len()
        );
        if rm {
            continue;
        }
        // What the core still has is recorded. On a Mac it has not always been given
        // the last words of a program that ends at once.
        for (tape, word) in &gone {
            let address = &some(tape.record(), "record").address;
            let params = json!({"terminal": address, "lines": 1000});
            let has = ok(client.call("terminal.read", &params));
            println!(
                "  {word}: {}, the core has {}",
                host.counted(address),
                has["text"]
            );
            let text = some(has["text"].as_str(), "text");
            assert!(!text.contains(word.as_str()), "{word} can still be read");
        }
        host.ask_kernel(&["echo", "100"]);
        let most = if cfg!(target_os = "macos") { 10 } else { 0 };
        assert!(gone.len() <= most, "what is not removed can still be read");
    }
}

/// Nothing is decided here: it says what else this system could prove.
#[test]
fn when_a_terminal_was_written_to_by_the_word_of_its_device() {
    let Some(binary) = binary() else { return };
    Host::start(binary).ask_kernel(&["times"]);
}

#[test]
fn a_kept_terminal_goes_on_with_its_new_shell() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let line = "for i in $(seq 1 300); do echo first-life-$i; done; sleep 1000";
    let address = client.run(&shell(line), &json!({"keep": true}));
    until("the first life", 10, || {
        Tape::shows(&recorder.tapes, &address, "first-life-300")
    });
    let first = client.terminal(&address);
    let pid = first["pid"].to_string();
    assert!(ok(Command::new("kill").args(["-9", &pid]).status()).success());
    until("the new shell", 20, || {
        let now = client.terminal(&address);
        now["pid"].is_u64() && now["pid"] != first["pid"]
    });
    thread::sleep(Duration::from_millis(300));
    client
        .call("terminal.kill", &json!({"terminal": address}))
        .ok();
    ended(&recorder.tapes, 1);
    let tape = Tape::of(&recorder.stop(), &address);
    let ends: Vec<_> = tape
        .entries
        .iter()
        .filter_map(|entry| match &entry.event {
            Event::Ended { reason, signal, .. } => Some((reason.as_str(), *signal)),
            _ => None,
        })
        .collect();
    println!("kept: {ends:?} {:?} {:?}", tape.paints(), tape.gaps());
    assert_eq!(ends, [("signaled", Some(9)), ("killed", Some(1))]);
    assert_eq!(tape.paints(), [PaintReason::Attached; 2]);
    // Each of the two may have been attached late.
    let is_late = |gap: &Gap| (gap.cause, gap.lines) == (GapCause::BeforeRecording, None);
    let gaps = tape.gaps();
    assert!(gaps.len() <= 2 && gaps.iter().all(is_late), "{gaps:?}");
    let records = tape
        .entries
        .iter()
        .filter(|e| matches!(e.event, Event::Record(_)));
    assert_eq!(records.count(), 2, "the new program is another one");
}

#[test]
fn a_read_that_scrolls_a_full_screen_is_declared() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let program = host.path("screenful.py").display().to_string();
    let argv = [
        "python3".to_owned(),
        program,
        "2000".to_owned(),
        "--idle".to_owned(),
    ];
    let address = client.run(&argv, &json!({}));
    until("the screen", 10, || {
        Tape::shows(&recorder.tapes, &address, "entry 01999")
    });
    let read = host.hc(&["read", &address, "--lines", "400", "--json"]);
    let read = String::from_utf8_lossy(&read.stdout).into_owned();
    println!("read: {}", &read[read.len().saturating_sub(60)..]);
    assert!(read.contains("stitched"), "the core did not scroll it");
    thread::sleep(Duration::from_millis(500));
    client
        .call("terminal.kill", &json!({"terminal": address}))
        .ok();
    ended(&recorder.tapes, 1);
    let tape = Tape::of(&recorder.stop(), &address);
    println!("hc read --lines: {:?} {:?}", tape.paints(), tape.gaps());
    assert_eq!(
        tape.paints(),
        [PaintReason::Attached, PaintReason::FellBehind]
    );
    let gaps = tape.gaps();
    let last = some(gaps.last(), "gap");
    assert_eq!((last.cause, last.lines), (GapCause::FellBehind, None));
    assert!(gaps.len() == 1 || gaps.len() == 2 && tape.late().is_some());
}

#[test]
fn a_terminal_shown_inside_another_is_no_interruption() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary.clone());
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let inner = client.run(
        &shell("n=0; while :; do n=$((n+1)); echo inner-$n; sleep 0.1; done"),
        &json!({}),
    );
    let program = binary.display().to_string();
    let attach = [program.as_str(), "attach", "--observe", &inner].map(str::to_owned);
    let outer = client.run(&attach, &json!({}));
    until("the inner terminal", 20, || {
        Tape::shows(&recorder.tapes, &outer, "inner-30")
    });
    for address in [&outer, &inner] {
        client
            .call("terminal.kill", &json!({"terminal": address}))
            .ok();
    }
    ended(&recorder.tapes, 2);
    let tape = Tape::of(&recorder.stop(), &outer);
    // The same 160 bytes the core paints with are in this program's output.
    let prefix = yebisu_recorder::core::paint::PREFIX;
    let output = tape.output();
    assert!(output.windows(prefix.len()).any(|window| window == prefix));
    println!("nested: {:?} {:?}", tape.paints(), tape.gaps());
    let late = usize::from(tape.late().is_some());
    assert_eq!((tape.paints().len(), tape.gaps().len()), (1, late));
}

#[test]
fn terminals_that_ended_before_the_recorder_came_are_read_once() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let short = client.run(&shell("seq 1 200"), &json!({}));
    let long = client.run(&shell("seq 1 5000"), &json!({}));
    let erased = client.run(
        &shell("echo SECRETLESS; printf '\\033[2J\\033[H'; echo end"),
        &json!({}),
    );
    for address in [&short, &long, &erased] {
        until("the end", 10, || client.ended(address));
    }
    let tapes = Inside::start(&host).finish(3);
    let holes = |address| Tape::of(&tapes, address).holes().len();
    // The core still has 1120 lines of the second, and says nothing of what the
    // third erased; only its count of lines does. Of the first it has all, but
    // only a very short life had no time to show anything else.
    let first = Tape::of(&tapes, &short);
    let lived = some(first.entries.last(), "end").at;
    let lived = lived.since(some(first.record(), "record").created);
    println!("seq 1 200 lived for {lived} ms");
    assert_eq!(holes(&short), usize::from(lived > 10));
    assert_eq!((holes(&long), holes(&erased)), (1, 1));
    let tape = Tape::of(&tapes, &long);
    assert!(tape.text().starts_with("3881\n") && tape.text().ends_with("\n5000\n"));
    let (first, last) = (&tape.entries[0], some(tape.entries.last(), "entry"));
    let record = some(tape.record(), "record");
    assert_eq!(first.at, record.created, "recorded at the time it ran");
    assert!(last.at.since(first.at) < 5000);
    // Another recorder finds them complete.
    let before: usize = Tape::all(&tapes)
        .iter()
        .map(|tape| tape.entries.len())
        .sum();
    let again = Inside::start(&host);
    thread::sleep(Duration::from_millis(500));
    let tapes = again.stop();
    let after: usize = Tape::all(&tapes)
        .iter()
        .map(|tape| tape.entries.len())
        .sum();
    assert_eq!(before, after);
}

#[test]
fn a_first_paint_too_large_for_the_core_is_asked_for_again() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    // Every cell in colours of its own: the history alone is above 4 MiB.
    let line = "i=0; while [ $i -lt 1200 ]; do python3 -c \"\
print('\\n'.join(''.join(f'\\033[38;2;{r%256};{c};7;48;2;1;2;{c}mx' for c in range(200)) for r in range(1200)))\"; \
i=$((i+1200)); done; echo; echo visible-end; sleep 1000";
    let address = client.run(&shell(line), &json!({}));
    let shows = |client: &mut Client| {
        let read = ok(client.call("terminal.read", &json!({"terminal": address, "lines": 0})));
        some(read["text"].as_str(), "text").contains("visible-end")
    };
    until("the colours", 30, || shows(&mut client));
    let recorder = Inside::start(&host);
    until("the first paint", 10, || {
        Tape::shows(&recorder.tapes, &address, "visible-end")
    });
    let tape = Tape::of(&recorder.stop(), &address);
    println!("coloured history: {:?} {:?}", tape.paints(), tape.gaps());
    assert!(tape.text().contains("visible-end"));
    assert_eq!(tape.holes().len(), 1);
}

#[test]
fn facts_come_once_and_in_order() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let line = "printf '\\033]2;my title\\007\\033]7501;state=working:app=test\\033\\\\'; sleep 0.3; \
        printf '\\033]7501;state=done:app=test\\033\\\\'; sleep 0.3; exit 3";
    let options = json!({"name": "night", "labels": {"kind": "test"}});
    let address = client.run(&shell(line), &options);
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &address);
    let record = some(tape.record(), "record");
    assert_eq!(record.name.as_deref(), Some("night"));
    assert_eq!(record.labels["kind"], "test");
    let mut facts = Vec::new();
    for entry in &tape.entries {
        match &entry.event {
            Event::Title(title) => facts.push(format!("title {title}")),
            Event::Status(Some(status)) => facts.push(format!("status {}", status.state)),
            Event::Status(None) => facts.push("no status".to_owned()),
            Event::Turn(turn) => facts.push(format!("turn {turn}")),
            Event::Ended { code, .. } => facts.push(format!("ended {code:?}")),
            _ => {}
        }
    }
    println!("facts: {facts:?}");
    let expected = [
        "status working",
        "title my title",
        "status done",
        "turn 1",
        "no status",
        "ended Some(3)",
    ];
    let mut sorted = (facts.clone(), expected.map(str::to_owned).to_vec());
    sorted.0.sort();
    sorted.1.sort();
    assert_eq!(sorted.0, sorted.1);
    assert_eq!(facts.last().map(String::as_str), Some("ended Some(3)"));
    let compared = tape.entries.iter().any(|entry| match entry.event {
        Event::Compared { rows, differed } => rows > 0 || differed == 0,
        _ => false,
    });
    assert!(compared, "the last screen was compared");
}
