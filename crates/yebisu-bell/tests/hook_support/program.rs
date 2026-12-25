//! The program under test in tests/hook_*.rs, as real processes:
//!
//! - `hook claude --state DIR`: exactly what `yebisu-bell hook claude` runs;
//! - `listen DIR`: the listener with a made-up adapter. It prints every event
//!   as a line and takes `answer EPISODE CHOICE` and `drop EPISODE` on stdin;
//! - `install CONFIG DIR`: writes this program into Claude Code's settings, to
//!   try all of it with a real agent;
//! - with `PLAYS_AGENT` set, it only stays there, whatever its arguments are.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod fake;

use std::{collections::HashMap, io::BufRead as _, process::ExitCode, sync::Arc};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    clock::SystemClock,
    hooks_install::Hooks,
    source::{
        AgentKey, Channel, HandOff, SourceEvent,
        claude::{Context, Listener, Place, Subagents},
    },
};

/// Says when a terminal is given up.
struct Claim(AgentKey);

impl Drop for Claim {
    fn drop(&mut self) {
        if std::env::var_os("SHOW_AGENT").is_some() {
            println!("given up: {:?}", self.0);
        }
    }
}

fn main() -> ExitCode {
    if std::env::var_os("PLAYS_AGENT").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    let mut arguments = std::env::args_os().skip(1);
    match arguments.next() {
        Some(mode) if mode == "hook" => yebisu_bell::hook::main(arguments),
        Some(mode) if mode == "listen" => listen(arguments.next().expect("a directory").into()),
        Some(mode) if mode == "install" => {
            let config = arguments.next().expect("a settings directory");
            let state = arguments.next().expect("a directory");
            let program = std::env::current_exe().expect("this program");
            let hooks = Hooks::new(config.as_ref(), &program, state.as_ref()).expect("paths");
            hooks.install().expect("installed");
            print!("{}", hooks.status().expect("a status"));
            ExitCode::SUCCESS
        }
        _ => ExitCode::FAILURE,
    }
}

#[tokio::main]
async fn listen(state: std::path::PathBuf) -> ExitCode {
    let (events, mut received) = mpsc::channel(256);
    let listener = Listener::bind(&state).await.expect("listening");
    println!("listening");
    let serving = tokio::spawn(listener.serve(Context {
        events,
        clock: SystemClock::shared(),
        adapter: Arc::new(fake::Fake),
        locate: Arc::new(|env, _| {
            let key = AgentKey::Session(format!("in {:?}", env.values()));
            let claim = Box::new(Claim(key.clone()));
            Box::pin(async move {
                Some(Place {
                    key,
                    claim,
                    moves: None,
                })
            })
        }),
        subagents: match std::env::var("SUBAGENTS").as_deref() {
            Ok("always") => Subagents::Always,
            Ok("never") => Subagents::Never,
            _ => Subagents::Away,
        },
        lifetime_ms: 3_600_000,
    }));
    let (lines, mut commands) = mpsc::channel(16);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let _ = lines.blocking_send(line.expect("a line"));
        }
    });
    let mut open: HashMap<u64, oneshot::Sender<HandOff>> = HashMap::new();
    loop {
        tokio::select! {
            event = received.recv() => match event {
                Some(SourceEvent::Asked { episode, agent, ask, channel, attended, .. }) => {
                    if std::env::var_os("SHOW_ATTENDED").is_some() {
                        println!("attended {attended}");
                    }
                    if std::env::var_os("SHOW_AGENT").is_some() {
                        println!("{agent:?}");
                    }
                    let how = match channel {
                        Channel::Once(sender) => {
                            open.insert(episode.0, sender);
                            "once"
                        }
                        Channel::TerminalOnly => "terminal",
                    };
                    println!("asked {} {how} {}", episode.0, ask.body);
                }
                Some(SourceEvent::Ended { episode, how, .. }) => {
                    open.remove(&episode.0);
                    println!("ended {} {how:?}", episode.0);
                }
                Some(SourceEvent::Resumed { episode, .. }) => println!("resumed {}", episode.0),
                Some(SourceEvent::Proved { episode, result, .. }) => {
                    println!("proved {} {result:?}", episode.0);
                }
                Some(SourceEvent::Folder { episode, folder, .. }) => {
                    if std::env::var_os("SHOW_AGENT").is_some() {
                        println!("folder {} {}", episode.0, folder.display());
                    }
                }
                Some(other) => println!("{other:?}"),
                None => break,
            },
            command = commands.recv() => {
                let Some(command) = command else { break };
                let words: Vec<&str> = command.split_whitespace().collect();
                let episode = words[1].parse().expect("an episode");
                match (words[0], open.remove(&episode)) {
                    ("answer", Some(sender)) => {
                        let (hand_off, done) = fake::hand_off(words[2]);
                        let sent = sender.send(hand_off).is_ok();
                        println!("settled {episode} {sent} {:?}", done.await);
                    }
                    (_, dropped) => println!("dropped {episode} {}", dropped.is_some()),
                }
            }
        }
    }
    serving.abort();
    ExitCode::SUCCESS
}
