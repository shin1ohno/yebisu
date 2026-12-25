//! The recorded screen against the core's own, over programs that draw in all
//! the ways agents and their tools do. A difference here would be a false
//! alarm: nothing is lost while the recorder keeps up.

use crate::{
    host::{Client, Host, binary, until},
    recorder::Inside,
    tape::Tape,
};
use serde_json::json;
use std::{path::Path, thread, time::Duration};
use yebisu_recall::model::{Entry, Event, GapCause};

#[test]
fn a_recorded_screen_is_the_cores_screen() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::with(&host, |options| {
        options.compare_every = Duration::from_millis(50)
    });
    let mut client = Client::new(&host);
    let script = |name: &str| host.path(name).display().to_string();
    let shell = |line: &str| ["sh", "-c", line].map(str::to_owned).to_vec();
    let mut programs = vec![
        (
            "inline",
            vec![
                "python3".to_owned(),
                script("inline.py"),
                "14".into(),
                "25".into(),
            ],
        ),
        (
            "inline slow",
            vec![
                "python3".to_owned(),
                script("inline.py"),
                "14".into(),
                "3".into(),
            ],
        ),
        (
            "full screen",
            vec!["python3".to_owned(), script("screenful.py"), "3000".into()],
        ),
        (
            "progress",
            shell(
                "for i in $(seq 1 400); do printf '\\r\\033[K%d%% of the download' $i; sleep 0.03; done; echo",
            ),
        ),
        (
            "colours",
            shell("while :; do ls -la --color=always /etc | head -90; sleep 0.4; done"),
        ),
        (
            "margins",
            shell("printf '\\033[2J\\033[5;20r\\033[5;1H'; while :; do date; sleep 0.05; done"),
        ),
    ];
    for (name, line) in [
        ("top", "top -d 0.5"),
        ("less", "less +F /etc/services"),
        ("vim", "vim -u NONE /etc/services"),
        ("git", "git -c color.ui=always log --graph --stat | less -R"),
    ] {
        if Path::new("/usr/bin").join(name).exists() {
            programs.push((name, shell(line)));
        }
    }
    let addresses: Vec<_> = programs
        .iter()
        .map(|(name, argv)| (*name, client.run(argv, &json!({}))))
        .collect();
    thread::sleep(Duration::from_secs(6));
    // A person joins some of them, smaller, and leaves again.
    let mut person = Client::new(&host);
    for (_, address) in &addresses {
        person.sit(address, 90, 35);
    }
    thread::sleep(Duration::from_secs(4));
    drop(person);
    thread::sleep(Duration::from_secs(5));
    for (_, address) in &addresses {
        // Some have ended by themselves.
        client
            .call("terminal.kill", &json!({"terminal": address}))
            .ok();
    }
    let stats = recorder.stats();
    let count = addresses.len();
    until("the ends", 20, || {
        Tape::all(&recorder.tapes)
            .iter()
            .filter(|t| t.ended)
            .count()
            >= count
    });
    let tapes = recorder.stop();
    let mut false_alarms = 0;
    for (name, address) in &addresses {
        let tape = Tape::of(&tapes, address);
        let compared = |entry: &&Entry| matches!(entry.event, Event::Compared { rows: 1.., .. });
        let compared = tape.entries.iter().filter(compared).count();
        println!(
            "{name}: compared {compared}, {:?}, {:?}",
            tape.paints(),
            tape.gaps()
        );
        // One that has filled the screen before it could be attached hides what
        // it printed first; that is declared, and no difference.
        let holes = tape.holes();
        false_alarms += holes
            .iter()
            .filter(|gap| gap.cause != GapCause::BeforeRecording)
            .count();
        assert!(compared > 0, "{name} was never compared");
    }
    println!("{stats:?}");
    assert_eq!(false_alarms, 0);
}
