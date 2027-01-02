//! Runs the Codex source alone, for the experiments with a real Codex in
//! docs/bell-codex.md: events leave as JSON lines, and answers come in as
//! lines of `EPISODE c1`, `EPISODE c2` or `EPISODE =own words`.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead as _, Write as _, stdin},
    path::PathBuf,
};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    clock::SystemClock,
    herdr::directory::Directory,
    source::{Channel, HandOff, SourceEvent, codex, herdr::Claims},
};
use yebisu_bell_core::{
    answer::PartAnswer,
    desk::Commit,
    id::{QuestionId, RequestId},
    policy::Policy,
    trust::Level,
};

#[path = "../support/rights.rs"]
mod rights;

type Open = HashMap<u64, oneshot::Sender<HandOff>>;

fn say(mut line: Value) {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    line["t"] = json!(since.map_or(0, |since| since.as_nanos() as u64));
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn heard(event: SourceEvent, open: &mut Open) {
    match event {
        SourceEvent::Asked {
            episode,
            ask,
            channel,
            attended,
            agent,
            lifetime_ms,
            ..
        } => {
            let answerable = matches!(channel, Channel::Once(_));
            if let Channel::Once(channel) = channel {
                open.insert(episode.0, channel);
            }
            say(json!({
                "ev": "asked", "episode": episode.0, "answerable": answerable,
                "title": ask.title, "body": ask.body, "evidence": ask.evidence, "place": ask.place,
                "kind": ask.kind.name(), "attended": attended, "agent": format!("{agent:?}"),
                "lifetime_ms": lifetime_ms,
                "parts": ask.parts.iter().map(|part| json!({
                    "text": part.text,
                    "choices": part.choices.iter().map(|choice| &choice.id).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }));
        }
        SourceEvent::Ended { episode, how, .. } => {
            open.remove(&episode.0);
            say(json!({"ev": "ended", "episode": episode.0, "how": how}));
        }
        SourceEvent::Resumed { episode, .. } => say(json!({"ev": "resumed", "episode": episode.0})),
        SourceEvent::Folder {
            episode, folder, ..
        } => say(json!({"ev": "folder", "episode": episode.0, "folder": folder})),
        SourceEvent::Gap { .. } => say(json!({"ev": "gap"})),
        // Codex's end of a call says at once who decided it.
        SourceEvent::Proved { episode, .. } => say(json!({"ev": "proved", "episode": episode.0})),
        SourceEvent::Moved { .. } | SourceEvent::Unreadable { .. } | SourceEvent::Agents { .. } => {
        }
    }
}

fn answer(line: &str, open: &mut Open) {
    let Some((episode, what)) = line.split_once(' ') else {
        return;
    };
    let Ok(episode) = episode.parse::<u64>() else {
        return;
    };
    let Some(channel) = open.remove(&episode) else {
        return say(json!({"ev": "handed", "episode": episode, "result": "closed"}));
    };
    let answers = what
        .split('|')
        .map(|what| match what.strip_prefix('=') {
            Some(words) => PartAnswer {
                choices: Vec::new(),
                text: Some(words.replace("\\n", "\n")),
            },
            None => PartAnswer {
                choices: vec![what.to_owned()],
                text: None,
            },
        })
        .collect();
    let commit = Commit {
        question: QuestionId::from_bytes([1; 16]),
        device: rights::DEVICE,
        request: RequestId::from_bytes([3; 16]),
        level: Level::Presence,
        answers,
        reply: None,
    };
    let (done, result) = oneshot::channel();
    let hand_off = HandOff {
        commit,
        right: rights::lasting(),
        done,
    };
    if channel.send(hand_off).is_err() {
        return say(json!({"ev": "handed", "episode": episode, "result": "gone"}));
    }
    tokio::spawn(async move {
        let result = result
            .await
            .map_or("dropped".to_owned(), |result| format!("{result:?}"));
        say(json!({"ev": "handed", "episode": episode, "result": result}));
    });
}

#[tokio::main]
async fn main() {
    let Some(home) = std::env::args_os().nth(1).map(PathBuf::from) else {
        return eprintln!("usage: codex_program CODEX_HOME");
    };
    let (events, mut received) = mpsc::channel(64);
    let parts = codex::Parts {
        events,
        clock: SystemClock::shared(),
        policy: Policy::default(),
        directory: Directory::default(),
        claims: Claims::default(),
        state: None,
        lifetime_ms: 3_600_000,
    };
    let context = codex::Context::new(home, codex::of_this_host(), parts);
    tokio::spawn(codex::run(context));
    let mut open = Open::new();
    let (lines, mut typed) = mpsc::channel(64);
    std::thread::spawn(move || {
        for line in stdin().lock().lines().map_while(Result::ok) {
            if lines.blocking_send(line).is_err() {
                return;
            }
        }
    });
    loop {
        tokio::select! {
            Some(event) = received.recv() => heard(event, &mut open),
            line = typed.recv() => match line {
                Some(line) => answer(&line, &mut open),
                None => return,
            },
        }
    }
}
