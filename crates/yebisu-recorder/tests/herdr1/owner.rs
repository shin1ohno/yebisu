//! What the owner excludes, and a recorder that stops: with the real program and
//! its real store.

use crate::{
    HOST, clock,
    loss::{count, covers},
    replay::{Entry, Memory, gaps},
    server::{Server, sleep, text},
    stop,
};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Child, Command},
    sync::Arc,
};
use yebisu_recall::{model::Event, segment::Segment};
use yebisu_recorder::{
    herdr1::{Options, Pace, Watch},
    store::{reader::Reader, root::Root},
};

struct Recorder<'a> {
    server: &'a Server,
    child: Child,
}

impl<'a> Recorder<'a> {
    fn start(server: &'a Server) -> Self {
        let log = fs::File::create(server.path("recorder.out")).unwrap_or_else(|e| panic!("{e}"));
        // The environment of the server, with another program.
        let mut command = Command::new(env!("CARGO_BIN_EXE_yebisu-recorder"));
        for (name, value) in server.herdr().get_envs() {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        let child = command
            .arg("run")
            .stdout(log.try_clone().unwrap_or_else(|e| panic!("{e}")))
            .stderr(log)
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        sleep(4000);
        Self { server, child }
    }

    /// Ends it as a service manager does, and reads what it stored.
    fn stop(mut self) -> Vec<Entry> {
        let pid = self.child.id().to_string();
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let ended = self.child.wait().unwrap_or_else(|e| panic!("{e}"));
        let log = fs::read_to_string(self.server.path("recorder.out")).unwrap_or_default();
        assert!(ended.success(), "{log}");
        stored(self.server)
    }
}

/// Settings for the recorder, in a store of the test's own.
fn configure(server: &Server, config: &str) {
    let failed = |e: std::io::Error| panic!("{e}");
    fs::create_dir_all(server.path("state")).unwrap_or_else(failed);
    let root = Root::create(&server.path("state/yebisu-recorder"));
    let path = root
        .unwrap_or_else(|e| panic!("{e}"))
        .path()
        .join("config.toml");
    fs::write(&path, config).unwrap_or_else(failed);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap_or_else(failed);
}

/// The events of the only terminal in the store.
fn stored(server: &Server) -> Vec<Entry> {
    let root = Root::open(&server.path("state/yebisu-recorder")).unwrap_or_else(|e| panic!("{e}"));
    let (terminals, _) = Reader::new(root)
        .terminals()
        .unwrap_or_else(|e| panic!("{e}"));
    let [terminal] = &terminals[..] else {
        panic!("{} terminals", terminals.len())
    };
    let mut parts: Vec<Vec<u8>> = terminal
        .segments
        .iter()
        .map(|index| terminal.segment(*index).unwrap_or_else(|e| panic!("{e}")))
        .collect();
    let live = terminal.unfinished().unwrap_or_else(|e| panic!("{e}"));
    parts.extend(live.map(|(_, last)| last));
    let mut entries = Vec::new();
    for part in &parts {
        let segment = Segment::decode(part).unwrap_or_else(|e| panic!("{e}"));
        for entry in segment.entries() {
            let entry = entry.unwrap_or_else(|e| panic!("{e}"));
            entries.extend(entry.event.map(|event| (entry.at, event)));
        }
    }
    entries
}

#[test]
fn nothing_shown_in_an_excluded_directory_reaches_the_disk() {
    let Some(server) = Server::start() else {
        return;
    };
    let private = server.path("private");
    fs::create_dir(&private).unwrap_or_else(|e| panic!("{e}"));
    let config = format!("[exclude]\ndirectories = [\"{}\"]\n", private.display());
    configure(&server, &config);
    let recorder = Recorder::start(&server);
    let pane = server.pane("mixed");
    server.type_line(&pane, "seq -f open-%g 1 60");
    sleep(1500);
    server.type_line(&pane, "cd private");
    sleep(2500);
    server.type_line(&pane, "seq -f private-%g 1 200");
    sleep(2500);
    server.type_line(&pane, "cd ..");
    sleep(2500);
    let after = clock();
    server.type_line(&pane, "seq -f after-%g 1 100");
    sleep(2500);
    // The program draws lines of that time again, with new ones above them.
    server.type_line(&pane, "clear; seq -f new-%g 1 3; seq -f private-%g 1 200");
    sleep(2500);
    let entries = recorder.stop();
    let lines = ["open-", "private-", "after-", "new-"].map(|tag| count(&entries, tag));
    assert_eq!(lines, [60, 0, 100, 3]);
    let causes: Vec<_> = gaps(&entries).iter().map(|gap| gap.cause).collect();
    assert!(
        causes.contains(&yebisu_recall::model::GapCause::Paused),
        "{causes:?}"
    );
    assert!(!covers(&entries, after, 0));
    // The next run knows the hidden lines only by what the store has. They are
    // in the pane's history, above lines that are recorded.
    let recorder = Recorder::start(&server);
    sleep(1000);
    server.type_line(&pane, "seq -f late-%g 1 100");
    sleep(2500);
    let entries = recorder.stop();
    let lines = ["open-", "private-", "late-"].map(|tag| count(&entries, tag));
    assert_eq!(lines, [60, 0, 100]);
}

#[test]
fn the_last_words_before_the_recorder_stops_are_recorded_or_in_the_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    configure(&server, "");
    let recorder = Recorder::start(&server);
    let pane = server.pane("last");
    for n in 0..30 {
        server.type_line(
            &pane,
            &format!("echo filler {n} of a history that is found again"),
        );
    }
    // A quiet pane is asked less often.
    sleep(14_000);
    server.type_line(&pane, "echo last-words");
    sleep(150);
    let said = clock();
    recorder.stop();
    server.type_line(
        &pane,
        "seq -f flood-%g 1 30000; printf '\\033[2J\\033[3J\\033[H'; seq 1 100",
    );
    sleep(2000);
    let recorder = Recorder::start(&server);
    sleep(2000);
    let entries = recorder.stop();
    assert!(
        count(&entries, "last-words") > 0 || covers(&entries, said, 0),
        "said at {said:?}: {:?}",
        gaps(&entries)
    );
}

#[test]
fn a_pane_that_is_excluded_from_its_start_begins_with_what_comes_later() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let options = Options {
        host: HOST,
        config_home: server.dir.path().to_owned(),
        wanted: Arc::new(|record| record.name.as_deref() == Some("open")),
        clock: Arc::new(clock),
        pace: Pace::default(),
    };
    let sink = memory.clone();
    let watch = Watch::start(options, Box::new(move |_| Ok(Box::new(sink.clone()))))
        .unwrap_or_else(|e| panic!("{e}"));
    sleep(1500);
    let made = server.call(
        "workspace.create",
        json!({"cwd": server.dir.path(), "label": "born", "focus": false}),
    );
    let pane = text(&made["root_pane"]["pane_id"]);
    server.type_line(&pane, "seq -f private-%g 1 200");
    sleep(2000);
    assert!(memory.all("born").is_empty());
    server.call("pane.rename", json!({"pane_id": pane, "label": "open"}));
    sleep(2000);
    server.type_line(&pane, "seq -f after-%g 1 100");
    sleep(2000);
    let entries = memory.of("born");
    assert_eq!(
        (count(&entries, "private-"), count(&entries, "after-")),
        (0, 100)
    );
    assert!(gaps(&entries).iter().any(|gap| gap.lines.is_none()));
    assert!(entries.iter().any(|(_, event)| *event == Event::Resumed));
    stop(watch);
}
