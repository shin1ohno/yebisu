//! What the tests of the session share: a small catalog of their own, hosts
//! that only write down their acts, and an app whose files are in a scratch
//! directory. Nothing here proves a keyboard or an input method.
use super::{
    acts::Turn,
    practice,
    runner::Press,
    runner_step::Hosts,
    store::{EVENTS, RESULTS},
    tap,
};
use crate::{Result, app::Smoke, mock_peer, settings::SettingsHost, terminal_view::TerminalView};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::ClientMessage;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime},
};
use yebisu_check::{
    catalog::{Act, Catalog},
    event::{At, Event, Received, Stamped, parse_record},
};

/// Four gestures in two stages: typing with an option set, a question with a
/// cue, a relaunch, and a check the app runs alone.
const CATALOG: &str = r#"{
 "id": "bench",
 "stages": [
  {"id": "keys", "title": "外付けキーボード", "setup": ["キーボードをつなぐ"], "needs": ["hardware_keyboard"]},
  {"id": "again", "title": "開き直す", "setup": ["アプリを閉じる用意をする"]}
 ],
 "gestures": [
  {"id": "type", "stage": "keys", "title": "打つ", "steps": ["abc と打つ"], "text": "abc", "seconds": 60,
   "prepare": [{"do": "open", "host": "h1"}, {"do": "shell", "host": "h1", "line": "clear"},
               {"do": "set", "option": "option_key", "value": "alt"}],
   "claims": [{"items": ["t/1"], "say": "打った文字が一度だけ届く", "source": "hand",
               "checks": [{"check": "receives", "stream": "abc"}]}]},
  {"id": "look", "stage": "keys", "title": "見る", "steps": ["変換する"], "seconds": 60, "free_input": true,
   "cues": [{"when": {"is": "marked"}, "act": {"do": "focus_pane", "host": "h1", "pane": "p2"}}],
   "questions": [{"id": "where", "ask": "候補はどこに出ましたか",
                  "choices": [{"id": "below", "label": "文字のすぐ下"}, {"id": "corner", "label": "画面の隅"}]}],
   "claims": [{"items": ["t/2"], "say": "候補の場所", "source": "eye",
               "checks": [{"check": "seen", "what": {"is": "selected"}, "times": {"at_least": 1}},
                          {"check": "answer", "question": "where", "is": ["below"]}]}]},
  {"id": "restart", "stage": "again", "title": "強制終了して開き直す", "steps": ["アプリを終了して開く"], "seconds": 60, "free_input": true,
   "prepare": [{"do": "open", "host": "h1"}, {"do": "delay", "host": "h1", "ms": 5}],
   "cues": [{"when": {"is": "any_input"}, "act": {"do": "print", "host": "h1", "text": "seen"}}],
   "claims": [{"items": ["t/3"], "say": "開き直した", "source": "hand",
               "checks": [{"check": "seen", "what": {"is": "relaunched"}, "times": {"exactly": 1}}]},
              {"items": ["t/4"], "say": "その前に ctrl-c が届いた", "source": "hand",
               "checks": [{"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}}]}]},
  {"id": "alone", "stage": "again", "title": "アプリだけの確認", "steps": ["待つ"], "seconds": 60,
   "prepare": [{"do": "refuse", "host": "h1"}],
   "claims": [{"items": ["t/5"], "say": "起きない", "source": "hand",
               "checks": [{"check": "seen", "what": {"is": "image_pasted"}, "times": {"at_least": 1}}]}]}
 ]
}"#;

pub(super) fn catalog() -> Catalog {
    Catalog::parse(CATALOG).unwrap_or_else(|error| panic!("bench catalog: {error}"))
}

/// One gesture whose only preparation is an option.
pub(super) fn option_catalog() -> Catalog {
    let mut catalog = catalog();
    catalog.gestures.truncate(1);
    for gesture in &mut catalog.gestures {
        gesture.prepare.retain(|act| matches!(act, Act::Set { .. }));
    }
    catalog
}

/// The bench catalog without the gestures before `first`.
pub(super) fn catalog_from(first: &str) -> Catalog {
    let kept: Vec<String> = catalog()
        .gestures
        .iter()
        .skip_while(|gesture| gesture.id != first)
        .map(|gesture| gesture.id.clone())
        .collect();
    catalog().select(|gesture| kept.contains(&gesture.id))
}

/// An attempt that lasts as long as the second value.
pub(super) fn turn() -> (Turn, Arc<()>) {
    let alive = Arc::new(());
    (Turn::new(SystemTime::now(), &alive), alive)
}

/// Each launch of a test is a process of its own.
static PID: AtomicU32 = AtomicU32::new(1);

static ACTS: Mutex<Vec<Act>> = Mutex::new(Vec::new());

/// The acts the hosts did since the last call.
pub(super) fn host_acts() -> Vec<Act> {
    std::mem::take(&mut *ACTS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Takes the acts of a practice host and leaves the app its own. `refuse`
/// stands for an act that cannot be done.
struct Double {
    fresh: bool,
}
impl Hosts for Double {
    fn fresh(&self) -> bool {
        self.fresh
    }
    fn act(&self, act: &Act) -> Result<bool> {
        match act {
            Act::Open { .. }
            | Act::Set { .. }
            | Act::CopyText { .. }
            | Act::CopyImage { .. }
            | Act::Run { .. }
            | Act::CallBack { .. }
            | Act::StayHere
            | Act::Auto { .. } => Ok(false),
            Act::Refuse { host } => Err(crate::Error::DeviceCheck(format!("{host} is away"))),
            act => {
                ACTS.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(act.clone());
                Ok(true)
            }
        }
    }
}

pub(super) fn hosts() -> Result<Box<dyn Hosts>> {
    Ok(Box::new(Double { fresh: true }))
}

/// Hosts that outlived the window before this one.
pub(super) fn kept_hosts() -> Result<Box<dyn Hosts>> {
    Ok(Box::new(Double { fresh: false }))
}

/// Scratch directories, and the turn on the process-wide tape.
pub(super) struct Bench {
    pub(super) root: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

impl Bench {
    pub(super) fn new(name: &str) -> Self {
        let turn = tap::tests::turn();
        let root = scratch(name);
        host_acts();
        Self { root, _turn: turn }
    }

    pub(super) fn sessions(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(self.root.join("sessions"))
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .collect();
        found.sort();
        found
    }

    /// The newest session's directory.
    pub(super) fn session(&self) -> PathBuf {
        self.sessions()
            .pop()
            .unwrap_or_else(|| panic!("no session directory"))
    }

    pub(super) fn log(&self) -> Vec<Stamped> {
        parse_record(&read(&self.session().join(EVENTS)))
            .unwrap_or_else(|error| panic!("event log: {error}"))
    }

    pub(super) fn results(&self) -> serde_json::Value {
        json(&self.session().join(RESULTS))
    }

    /// The owner's settings file.
    pub(super) fn settings(&self) -> serde_json::Value {
        json(&self.root.join("state/yebisu-settings.json"))
    }

    /// An app that was just launched: hosts and settings read, the session's
    /// files looked at, and a practice host that answers when it is opened.
    pub(super) fn launch<'a>(
        &self,
        catalog: Catalog,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Smoke>, &'a mut VisualTestContext) {
        self.launch_with(catalog, hosts, cx)
    }

    pub(super) fn launch_with<'a>(
        &self,
        catalog: Catalog,
        hosts: fn() -> Result<Box<dyn Hosts>>,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Smoke>, &'a mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        let settings = SettingsHost::open(self.root.join("state"))
            .unwrap_or_else(|error| panic!("settings: {error}"));
        view.update(cx, |this, cx| {
            this.settings = Some(settings);
            this.setup.hosts = vec!["owner@own-host".into()];
            this.setup.loaded = true;
            this.start_device_check_in(self.root.join("sessions"), Some(catalog), Some(hosts), cx);
            this.device_check.pid = PID.fetch_add(1, Ordering::Relaxed);
        });
        wait(&view, cx, "the launch", |this| {
            !this.device_check.deciding() && this.settings.as_ref().is_some_and(SettingsHost::ready)
        });
        poll_ahead(&view, cx, Duration::ZERO);
        (view, cx)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        // The app outlives its test for a moment; its tape must not get the
        // events of the next one.
        drop(tap::Tape::start());
        practice::end();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-session-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

pub(super) fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

pub(super) fn json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&read(path)).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The polls the app makes, until `done`; the workers are real threads.
pub(super) fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |this, cx| {
            this.poll_device_check(cx);
            this.poll_settings(cx);
            this.poll_terminal(cx);
        });
        cx.run_until_parked();
        if view.update(cx, |this, _| done(this)) {
            return;
        }
        assert!(Instant::now() < end, "timeout: {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// One poll `ahead` of now, for what waits for a time.
pub(super) fn poll_ahead(view: &Entity<Smoke>, cx: &mut VisualTestContext, ahead: Duration) {
    view.update(cx, |this, cx| {
        this.poll_device_check_at(Instant::now() + ahead, cx);
    });
    cx.run_until_parked();
}

/// Presses a button for the gesture now on the card.
pub(super) fn press(view: &Entity<Smoke>, cx: &mut VisualTestContext, press: Press) {
    view.update(cx, |this, cx| {
        let drawn = this.device_check.run().and_then(|run| run.drawn());
        this.press_device_check(drawn, press, cx);
    });
    cx.run_until_parked();
}

/// A practice host `h1` whose dial succeeds, before the session opens it.
pub(super) fn answer_dials(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
) -> mpsc::Receiver<ClientMessage> {
    let (client, wire) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        let hidden = TerminalView {
            test_client: Some(client),
            ..TerminalView::default()
        };
        this.board.hidden.insert(practice::address("h1"), hidden);
    });
    wire
}

/// Text a practice host received, as its thread records it.
pub(super) fn received(text: &str) {
    tap::record(|| Event::Received {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        what: Received::Text(text.into()),
        bytes: None,
        link: None,
    });
}

/// From the start page to the owner's turn in the first gesture.
pub(super) fn first_turn(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    press(view, cx, Press::Begin);
    press(view, cx, Press::Ready);
    owners_turn(view, cx);
}

/// What the gesture `look` asks of the hand, so that its answer can count.
pub(super) fn looked() {
    tap::record(|| Event::Selection {
        text: Some("見た".into()),
        range: true,
    });
}

pub(super) fn owners_turn(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    use super::runner_step::Phase;
    wait(view, cx, "the owner's turn", |this| {
        this.device_check
            .run()
            .is_some_and(|run| run.phase == Phase::Doing)
    });
}
