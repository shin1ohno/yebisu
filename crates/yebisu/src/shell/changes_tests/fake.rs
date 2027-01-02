//! A host that answers from memory, and a window over it with two spaces.
use super::super::{Error, Run};
use crate::{app::Smoke, live::Live, mock_peer};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_client::ClientEvent;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

pub(super) const HOST: &str = "studio";

#[derive(Default)]
pub(super) struct State {
    /// Answers by folder, and by a file's path.
    pub(super) answers: BTreeMap<String, Vec<u8>>,
    /// What was asked: "list /w/a" or "diff src/a.rs".
    pub(super) asked: Vec<String>,
    /// Holds every answer back until it is false or the app stops asking.
    pub(super) hold: bool,
    pub(super) stopped: usize,
}

#[derive(Clone, Default)]
pub(super) struct Fake(Arc<Mutex<State>>);

impl Fake {
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn run(&self) -> Run {
        let fake = self.clone();
        Arc::new(move |host, command, cancelled| {
            assert_eq!(host, HOST);
            let (mode, key) = asked(command);
            fake.state().asked.push(format!("{mode} {key}"));
            while fake.state().hold {
                if cancelled() {
                    fake.state().stopped += 1;
                    return Err(Error::Answer);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let answer = fake.state().answers.get(&key).cloned();
            answer.ok_or_else(|| Error::Ssh("refused".into()))
        })
    }

    /// Waits until the host was asked `count` times.
    pub(super) fn wait_asked(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.state().asked.len() < count {
            assert!(Instant::now() < deadline, "asked {:?}", self.state().asked);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The command's mode, and its folder or its file's path.
fn asked(command: &str) -> (&'static str, String) {
    let (mode, at) = match (command.rfind("' list '"), command.rfind("' diff '")) {
        (Some(at), None) => ("list", at),
        (None, Some(at)) => ("diff", at),
        found => panic!("{found:?}"),
    };
    let words: Vec<_> = command[at..].split('\'').skip(2).step_by(2).collect();
    let word = words[usize::from(mode == "diff")];
    let bytes = (0..word.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&word[at..at + 2], 16).unwrap_or_else(|e| panic!("{e}")))
        .collect();
    (
        mode,
        String::from_utf8(bytes).unwrap_or_else(|error| panic!("{error}")),
    )
}

/// The recorded snapshot with a second space; `w1` is in `/w/a`, `w2` in
/// `/w/b`.
pub(super) fn connect(this: &mut Smoke, boot: &str) {
    let mut snapshot: serde_json::Value =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture {e}"));
    snapshot["boot_id"] = boot.into();
    let mut spaces = vec![snapshot["workspaces"][0].clone(); 2];
    for (space, (id, folder)) in spaces.iter_mut().zip([("w1", "/w/a"), ("w2", "/w/b")]) {
        space["workspace_id"] = id.into();
        space["new_workspace_cwd"] = folder.into();
    }
    snapshot["workspaces"] = spaces.into();
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(
        serde_json::from_value(snapshot).unwrap_or_else(|e| panic!("fixture {e}")),
    )));
    this.terminal.live = live;
}

pub(super) fn window<'a>(
    cx: &'a mut TestAppContext,
    fake: &Fake,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        connect(this, "boot-1");
        this.terminal.open = true;
        this.terminal.reconnect.target = HOST.into();
        this.shell.changes.run = Some(fake.run());
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

/// Polls as the app does until nothing is awaited, then draws.
pub(super) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.update(cx, |this, cx| {
        this.poll_changes(cx);
        this.shell.changes.busy()
    }) {
        assert!(Instant::now() < deadline, "the host never answered");
        std::thread::sleep(Duration::from_millis(1));
    }
    cx.run_until_parked();
}
