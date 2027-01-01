//! Programs that write over, clear or draw again what they wrote. What no look
//! saw has to be in a declared gap.

use crate::{
    HOST, clock,
    oracle::Shown,
    replay::{Entry, Memory, Player, gaps, record},
    server::{Server, sleep, text},
    settle, stop, watch,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use yebisu_recall::model::{Event, GapCause, Moment, TerminalUid};
use yebisu_recorder::{
    Error, Result,
    capture::{Known, Sink},
    herdr1::{Options, Pace, Watch},
};

const CLEAR: &str = "\\033[2J\\033[3J\\033[H";

/// Lines that start with `tag` on any screen the recording ever shows.
pub fn count(entries: &[Entry], tag: &str) -> usize {
    let mut player = Player::new(80, 24);
    let mut seen = BTreeSet::new();
    for (_, event) in entries {
        player.event(event);
        seen.extend(player.screen());
    }
    seen.extend(player.everything());
    seen.iter().filter(|line| line.starts_with(tag)).count()
}

/// Whether a gap that says something may be missing covers this moment, or the
/// time from there on in which a command surely ran.
pub fn covers(entries: &[Entry], at: Moment, ran: u64) -> bool {
    let gaps = gaps(entries);
    let mut losses = gaps.iter().filter(|gap| gap.lines != Some(0));
    losses.any(|gap| gap.from <= at.plus(ran) && at <= gap.to)
}

fn script(server: &Server, body: &str) -> String {
    let path = server.path("script.sh");
    fs::write(&path, body).unwrap_or_else(|e| panic!("{e}"));
    format!("bash {}", path.display())
}

#[test]
fn a_transcript_that_is_drawn_again_gives_every_version() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    // The same height and the same end each time: only the middle changes.
    let pane = server.pane("same");
    let draw = format!(
        "for f in 1 2 3; do printf '{CLEAR}'; seq -f \"frame$f-%g\" 1 150; \
         seq -f same-%g 1 200; sleep 2; done"
    );
    server.type_line(&pane, &script(&server, &draw));
    sleep(8000);
    let same = memory.of("same");
    let frames = ["frame1-", "frame2-", "frame3-"].map(|tag| count(&same, tag));
    assert_eq!(frames, [150; 3]);
    // Lines that come in above the ones that were there.
    let pane = server.pane("more");
    let draw = format!(
        "draw() {{ printf '{CLEAR}'; seq -f head-%g 1 100; [ $1 = 1 ] && seq -f more-%g 1 60; \
         seq -f same-%g 1 150; }}; draw 0; sleep 2; draw 1"
    );
    server.type_line(&pane, &script(&server, &draw));
    sleep(5000);
    let more = memory.of("more");
    let lines = ["head-", "more-", "same-"].map(|tag| count(&more, tag));
    assert_eq!(lines, [100, 60, 150]);
    stop(watch);
}

#[test]
fn output_before_a_clear_is_a_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("clear");
    sleep(1500);
    let typed = clock();
    server.type_line(&pane, "seq -f lost-%g 1 3000; clear; seq -f kept-%g 1 100");
    settle(&server, &memory, "clear", &pane);
    let entries = memory.of("clear");
    assert_eq!(count(&entries, "kept-"), 100);
    assert!(count(&entries, "lost-") == 3000 || covers(&entries, typed, 500));
    // Nothing but the prompt is left of it.
    let bare = server.pane("bare");
    sleep(1500);
    let typed = clock();
    server.type_line(&bare, "seq -f lost-%g 1 3000; clear");
    sleep(2000);
    let entries = memory.of("bare");
    assert!(count(&entries, "lost-") == 3000 || covers(&entries, typed, 500));
    stop(watch);
}

#[test]
fn a_pane_that_lives_for_a_moment_is_mentioned() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let _root = server.pane("root");
    let watch = watch(&server, &memory);
    sleep(1500);
    for at in 0..10 {
        let label = format!("short{at}");
        let made = server.call(
            "workspace.create",
            json!({"cwd": server.dir.path(), "label": label, "focus": false}),
        );
        let pane = text(&made["root_pane"]["pane_id"]);
        server.type_line(&pane, "seq 1 500; exit 1");
        sleep(700 + at * 37);
    }
    sleep(2000);
    // One that is gone before the workspaces are listed may lack its name.
    let store = memory.lock().terminals.clone();
    let short: Vec<&Vec<Entry>> = store
        .values()
        .filter(|entries| record(entries).is_some_and(|record| record.session != "root"))
        .collect();
    assert_eq!(short.len(), 10);
    for entries in short {
        assert!(gaps(entries).iter().any(|gap| gap.lines.is_none()));
        assert!(matches!(entries.last(), Some((_, Event::Ended { .. }))));
    }
    stop(watch);
}

#[test]
fn lines_that_roll_through_a_window_are_in_a_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    // Six lines below a history, as `docker build` draws them.
    let pane = server.pane("roll");
    let roll = "import sys, time\nw = sys.stdout.write\n\
                for i in range(100): w('above %d\\n' % i)\n\
                w('\\n' * 7 + '\\x1b[7A\\x1b[s')\nlines = []\n\
                for i in range(200):\n\
                \x20lines += ['roll-%d' % (10 * i + n) for n in range(10)]\n\
                \x20w('\\x1b[u' + ''.join('\\x1b[2K%s\\r\\n' % l for l in lines[-6:]))\n\
                \x20sys.stdout.flush(); time.sleep(.02)\n";
    let path = server.path("roll.py");
    fs::write(&path, roll).unwrap_or_else(|e| panic!("{e}"));
    sleep(1000);
    server.type_line(&pane, &format!("python3 {}", path.display()));
    sleep(2000);
    let middle = clock();
    sleep(6000);
    let entries = memory.of("roll");
    assert!(count(&entries, "roll-") < 2000 && covers(&entries, middle, 0));
    assert!(
        gaps(&entries).len() < 8,
        "one stretch, not a gap for each look"
    );
    // A full screen that another client resizes.
    let pane = server.pane("alt");
    let out = server.path("alt.txt");
    sleep(700);
    server.run(&pane, &format!("full alt 9 {} 60", out.display()));
    sleep(1500);
    for (cols, rows) in [(77, 20), (150, 45), (60, 30), (90, 20)] {
        let mut other = server.control(&pane, cols, rows);
        sleep(900);
        drop(other.stdin.take());
        let _ = other.wait();
        sleep(300);
    }
    sleep(7000);
    let judged = Shown::read(&out).judge(&memory.of("alt"));
    eprintln!("{judged:?}");
    assert!(judged.shown > 400 && judged.undeclared == 0, "{judged:?}");
    stop(watch);
}

#[test]
fn the_last_words_before_a_restart_are_recorded_or_in_the_gap() {
    for turn in 0..3 {
        let Some(mut server) = Server::start() else {
            return;
        };
        let memory = Memory::default();
        let watch = watch(&server, &memory);
        let pane = server.pane("again");
        sleep(5000 + turn * 150);
        server.type_line(&pane, "echo last-words");
        server.wait_for("the words", |server| {
            server.screen(&pane).matches("last-words").count() == 2
        });
        let said = clock();
        // The new shell reaches the revision of the old one in no time.
        server.end();
        server.boot();
        sleep(3000);
        let old = &memory.all("again")[0];
        assert!(
            count(old, "last-words") > 0 || covers(old, said, 0),
            "said at {said:?}: {:?}",
            gaps(old)
        );
        stop(watch);
    }
}

/// Refuses drawings, or panics once, when it is told to.
#[derive(Clone, Default)]
struct Odd {
    memory: Memory,
    shut: Arc<AtomicBool>,
    panics: Arc<AtomicBool>,
}

impl Sink for Odd {
    fn known(&mut self, uid: TerminalUid) -> Result<Option<Known>> {
        self.memory.known(uid)
    }
    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> Result<()> {
        assert!(
            !self.panics.swap(false, Ordering::Relaxed),
            "a bug in a sink"
        );
        let draws = matches!(event, Event::Paint { .. } | Event::Output(_));
        if draws && self.shut.load(Ordering::Relaxed) {
            return Err(Error::Protocol("full"));
        }
        self.memory.append(uid, at, event)
    }
    fn ended(&mut self, uid: TerminalUid) -> Result<()> {
        self.memory.ended(uid)
    }
}

fn watch_into(server: &Server, sink: &Odd) -> Watch {
    let options = Options {
        host: HOST,
        config_home: server.dir.path().to_owned(),
        wanted: Arc::new(|_| true),
        clock: Arc::new(clock),
        pace: Pace::default(),
    };
    let sink = sink.clone();
    let watch = Watch::start(options, Box::new(move |_| Ok(Box::new(sink.clone()))))
        .unwrap_or_else(|e| panic!("{e}"));
    sleep(2500);
    watch
}

#[test]
fn a_first_drawing_that_is_refused_leaves_a_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    let sink = Odd::default();
    let watch = watch_into(&server, &sink);
    sink.shut.store(true, Ordering::Relaxed);
    let pane = server.pane("full");
    server.type_line(&pane, "seq -f line-%g 1 40000");
    sleep(4000);
    sink.shut.store(false, Ordering::Relaxed);
    sleep(8000);
    let entries = sink.memory.of("full");
    let kept = count(&entries, "line-");
    assert!(kept > 5000, "{kept}");
    assert!(kept == 40_000 || gaps(&entries).iter().any(|gap| gap.lines.is_none()));
    stop(watch);
}

#[test]
fn a_session_that_failed_is_started_again_with_a_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    let sink = Odd::default();
    let watch = watch_into(&server, &sink);
    let pane = server.pane("dead");
    sleep(1500);
    sink.panics.store(true, Ordering::Relaxed);
    server.type_line(&pane, "seq -f before-%g 1 100");
    sleep(2000);
    server.type_line(&pane, "seq -f after-%g 1 100");
    sleep(6000);
    let entries = sink.memory.of("dead");
    assert_eq!(count(&entries, "after-"), 100);
    let causes: Vec<GapCause> = gaps(&entries).iter().map(|gap| gap.cause).collect();
    assert!(!causes.is_empty());
    assert!(watch.is_running());
    assert!(watch.health().values().all(|health| health.restarts == 1));
    stop(watch);
}
