//! The recorder against a real Herdr 1 server. Set `YEBISU_HERDR1_TEST_BINARY`
//! to a `herdr` 0.9 binary to run them; without it they are skipped.
//!
//! The programs in the panes write down themselves what they showed and what
//! they received, so neither Herdr nor the recorder is its own witness.
#![cfg(not(target_os = "ios"))]

#[path = "herdr1/life.rs"]
mod life;
#[path = "herdr1/load.rs"]
mod load;
#[path = "herdr1/loss.rs"]
mod loss;
#[path = "herdr1/oracle.rs"]
mod oracle;
#[path = "herdr1/output.rs"]
mod output;
#[path = "herdr1/owner.rs"]
mod owner;
#[path = "herdr1/quiet.rs"]
mod quiet;
#[path = "herdr1/replay.rs"]
mod replay;
#[path = "herdr1/server.rs"]
mod server;

use replay::{Memory, Player};
use server::{Server, sleep};
use std::{sync::Arc, time::SystemTime};
use yebisu_recall::model::{HostId, Moment};
use yebisu_recorder::herdr1::{Options, Pace, Watch};

pub const HOST: HostId = HostId([7; 16]);

fn clock() -> Moment {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    Moment(since.map_or(0, |since| since.as_millis() as u64))
}

fn watch(server: &Server, memory: &Memory) -> Watch {
    let options = Options {
        host: HOST,
        config_home: server.dir.path().to_owned(),
        wanted: Arc::new(|_| true),
        clock: Arc::new(clock),
        pace: Pace::default(),
    };
    let memory = memory.clone();
    let watch = Watch::start(options, Box::new(move |_| Ok(Box::new(memory.clone()))))
        .unwrap_or_else(|e| panic!("{e}"));
    // Once the panes were listed, a new one is seen from its start.
    for _ in 0..100 {
        if watch.health().values().any(|health| health.questions > 2) {
            break;
        }
        sleep(50);
    }
    watch
}

fn stop(watch: Watch) {
    for (name, health) in watch.health() {
        eprintln!("{name}: {health:?}");
    }
    watch.stop().unwrap_or_else(|e| panic!("{e}"));
}

/// Waits until the recording has caught up with the pane, which then has to
/// stand still.
fn settle(server: &Server, memory: &Memory, name: &str, pane: &str) {
    server.wait_for("the recording to catch up", |server| {
        let player = Player::play(&memory.of(name));
        let (cols, rows) = player.size();
        player.screen() == Player::of_answer(&server.screen(pane), cols, rows).screen()
    });
    // The look after a busy one may still add the line above the screen.
    sleep(700);
}

/// The replay and the server show the same screen, cell for cell.
fn assert_same_screen(server: &Server, memory: &Memory, name: &str, pane: &str) {
    let player = Player::play(&memory.of(name));
    let (cols, rows) = player.size();
    let theirs = Player::of_answer(&server.screen(pane), cols, rows);
    assert_eq!(player.screen(), theirs.screen(), "{name}: text");
    let differ = player
        .cells()
        .into_iter()
        .zip(theirs.cells())
        .find(|(ours, theirs)| ours != theirs);
    assert_eq!(differ, None, "{name}: cells");
}
