//! What the app arranges by itself on real practice hosts: another prefix,
//! spaces and panes, its own commands, and giving all of it back.
use super::{super::acts, *};
use crate::{
    actions::current_core_session,
    device_check::{
        bench_tests::{self, Bench, catalog, first_turn, owners_turn, scratch, turn},
        practice::{self, tests::Rig},
        runner::Press,
        runner_step::{Hosts, Phase},
    },
    discard_recovery_tests::{has_destination, key, prepare},
    shell::HerdrKind,
    terminal::InputTarget,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, sync::Arc, time::Instant};
use yebisu_check::catalog::{Act, Catalog};

pub(in crate::device_check) type View = Entity<Smoke>;

/// The app, with an attempt that does acts as the runner does them.
pub(in crate::device_check) struct Stage {
    pub(in crate::device_check) rig: Rig,
    turn: Turn,
    alive: Cell<Option<Arc<()>>>,
}

impl Stage {
    pub(in crate::device_check) fn new() -> Self {
        let rig = Rig::start();
        let (turn, alive) = turn();
        let alive = Cell::new(Some(alive));
        Self { rig, turn, alive }
    }

    /// Does `act` and waits for what the runner waits for.
    #[track_caller]
    pub(in crate::device_check) fn act(&self, view: &View, cx: &mut VisualTestContext, act: &str) {
        let done = self.try_act(view, cx, act);
        done.unwrap_or_else(|error| panic!("{act}: {error}"));
    }

    pub(in crate::device_check) fn try_act(
        &self,
        view: &View,
        cx: &mut VisualTestContext,
        text: &str,
    ) -> Result<()> {
        let act: Act = serde_json::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let waits = match self.rig.practice.act(&act)? {
            true => None,
            false => view.update(cx, |this, cx| acts::perform(this, &act, &self.turn, cx))?,
        };
        if let Some(done) = waits {
            let mut answer = None;
            wait(view, cx, text, |_| {
                answer = answer.take().or_else(|| done.try_recv().ok());
                answer.is_some()
            });
            answer.unwrap_or(Ok(()))?;
        }
        wait(view, cx, text, |this| {
            acts::arranged(this, &act)
                && !matches!(&act, Act::Open { host, .. } if !acts::shown(this, host))
        });
        Ok(())
    }
}

pub(in crate::device_check) fn launch(cx: &mut TestAppContext) -> (View, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

/// Polls as the app does, its host's config included, until `ready`.
#[track_caller]
pub(in crate::device_check) fn wait(
    view: &View,
    cx: &mut VisualTestContext,
    what: &str,
    mut ready: impl FnMut(&Smoke) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let done = view.update(cx, |this, cx| {
            this.poll_settings(cx);
            this.poll_terminal(cx);
            ready(this)
        });
        if done {
            return;
        }
        assert!(Instant::now() < end, "timeout: {what}");
        // An act may wait for the next frame.
        cx.executor().advance_clock(Duration::from_millis(33));
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn press(view: &View, cx: &mut VisualTestContext, name: &'static str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            key(this, name, false, window, cx);
        });
    });
}

fn target(this: &Smoke) -> Option<String> {
    match &this.terminal.input.destination.as_ref()?.target {
        InputTarget::Pane(id) | InputTarget::Popup(id) => Some(id.clone()),
    }
}

/// The app reads the prefix as from a config file on the host, and the host
/// never sees the chord.
#[gpui::test]
fn a_host_with_its_own_prefix_runs_commands_by_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    view.update(cx, |this, _| this.actions.herdr_prefix = true);
    for (host, method) in [("h1", "tab.create"), ("h2", "terminal.run")] {
        stage.act(
            &view,
            cx,
            &format!(r#"{{"do":"open","host":"{host}","prefix":"ctrl-a"}}"#),
        );
        let row = |this: &Smoke| {
            this.actions
                .host_keys
                .prefix_row(&this.terminal, &this.setup)
        };
        wait(&view, cx, "the prefix", |this| row(this).0 == "ctrl+a");
        let from = view.update(cx, |this, _| row(this).1);
        assert!(from.contains("Herdr config"), "{from}");
        wait(&view, cx, "the terminal", has_destination);
        press(&view, cx, "ctrl-a");
        press(&view, cx, "c");
        stage.rig.wait(method, |events| {
            practice::tests::requests(events, host)
                .iter()
                .any(|(asked, _)| *asked == method)
        });
        // Herdr's default is no prefix there.
        let received = practice::tests::inputs(&stage.rig.events());
        assert!(received.is_empty(), "{host}: {received:?}");
        // The next gesture's host has no such file.
        stage.act(&view, cx, &format!(r#"{{"do":"open","host":"{host}"}}"#));
        wait(&view, cx, "the default", |this| row(this).0 == "ctrl+b");
    }
}

#[gpui::test]
fn what_was_arranged_shows_on_both_herdrs_and_is_gone_in_the_next_gesture(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let plan = r#""spaces":3,"tabs":4,"panes":4,"agents":2,"lines":30"#;
    for host in ["h1", "h2"] {
        stage.act(&view, cx, &format!(r#"{{"do":"open","host":"{host}"}}"#));
        stage.act(
            &view,
            cx,
            &format!(r#"{{"do":"arrange","host":"{host}",{plan}}}"#),
        );
        let first = format!("【{host}/t1】 【{host}/p1】");
        let drawn = |this: &Smoke, text: &str| {
            this.terminal.live.surface.as_ref().is_some_and(|surface| {
                let cells = surface.frame.cells.iter();
                let all: String = cells.map(|cell| cell.symbol.trim()).collect();
                all.contains(&text.replace(' ', ""))
            })
        };
        wait(&view, cx, "the marks", |this| drawn(this, &first));
        assert_eq!(
            view.update(cx, |this, _| target(this)).as_deref(),
            Some("p1")
        );
        // The next gesture does not find the app where this one left it.
        stage.act(&view, cx, r#"{"do":"run","command":"focus_right"}"#);
        wait(&view, cx, "p2 or p3", |this| {
            target(this).is_some_and(|pane| ["p2", "p3"].contains(&pane.as_str()))
        });
        stage.act(&view, cx, r#"{"do":"run","command":"focus_tab_3"}"#);
        wait(&view, cx, "the third tab", |this| {
            target(this).as_deref() == Some("p6")
        });
        stage.act(&view, cx, &format!(r#"{{"do":"open","host":"{host}"}}"#));
        wait(&view, cx, "the first prompt", |this| {
            target(this).as_deref() == Some("p1") && !drawn(this, &first)
        });
    }
    let synthetic = stage.rig.events().into_iter().filter(|event| {
        matches!(event, Event::Key { origin: Origin::Synthetic, outcome: Outcome::Command(name), .. }
            if name == "focus_right" || name == "focus_tab_3")
    });
    assert_eq!(synthetic.count(), 4, "each is recorded as no hand's");
}

/// The sidebar lists hosts that are not on the screen, and no surface of theirs
/// ever comes.
#[gpui::test]
fn a_host_behind_the_shown_one_is_arranged_too(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    for host in ["h1b", "h2b", "h1"] {
        stage.act(&view, cx, &format!(r#"{{"do":"open","host":"{host}"}}"#));
    }
    for host in ["h1b", "h2b"] {
        let act = format!(r#"{{"do":"arrange","host":"{host}","spaces":3,"tabs":4,"agents":6}}"#);
        stage.act(&view, cx, &act);
    }
    let spaces = view.update(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, practice::address("h1"));
        let hidden = this.board.hidden.get(&practice::address("h1b"));
        let board = hidden.and_then(|view| crate::board::snapshot(&view.live));
        board.map(|board| (board.workspaces.len(), board.agents.len()))
    });
    assert_eq!(spaces, Some((3, 6)));
}

#[gpui::test]
fn a_herdr_2_pane_is_focused_by_its_number(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h2"}"#);
    let run = |number: u8| format!(r#"{{"do":"run","command":"focus_pane_{number}"}}"#);
    assert!(stage.try_act(&view, cx, &run(2)).is_err(), "there is one");
    stage.act(&view, cx, r#"{"do":"arrange","host":"h2","panes":4}"#);
    for number in [4, 2, 3, 1] {
        stage.act(&view, cx, &run(number));
        let pane = format!("p{number}");
        wait(&view, cx, "the pane", |this| {
            target(this) == Some(pane.clone())
        });
    }
}

/// The catalog is read before the iPad is, so it has to know which commands one
/// of the two Herdrs refuses whatever is on the screen.
#[gpui::test]
fn the_catalog_knows_the_commands_of_one_herdr_only(cx: &mut TestAppContext) {
    use crate::actions::{availability::UnavailableReason as Reason, catalog, supported};
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let mut found = Vec::new();
    for (host, other) in [("h1", HerdrKind::Herdr2), ("h2", HerdrKind::Herdr1)] {
        stage.act(&view, cx, &format!(r#"{{"do":"open","host":"{host}"}}"#));
        wait(&view, cx, "the terminal", has_destination);
        let refused = view.update(cx, |this, _| {
            let all = catalog(&this.terminal).into_iter();
            all.filter(|action| {
                let never = [Some(Reason::Unsupported), Some(Reason::MissingMethod)];
                supported(action.info.command) && never.contains(&action.unavailable_reason)
            })
            .map(|action| action.info.name)
            .collect::<Vec<_>>()
        });
        found.extend(refused.into_iter().map(|name| (name, other)));
        let second = r#"{"do":"run","command":"focus_pane_2"}"#;
        let arrange = format!(r#"{{"do":"arrange","host":"{host}","panes":2}}"#);
        stage.act(&view, cx, &arrange);
        if stage.try_act(&view, cx, second).is_err() {
            found.extend(
                OWN.iter()
                    .filter(|name| name.starts_with("focus_pane_"))
                    .map(|name| (*name, other)),
            );
        }
        let turn = r#"{"do":"run","command":"toggle_split_direction"}"#;
        if stage.try_act(&view, cx, turn).is_err() {
            found.push(("toggle_split_direction", other));
        }
    }
    found.sort_by_key(|(name, _)| *name);
    assert_eq!(found, crate::device_check::catalog_tests::ONLY_ON);
}

/// The app remembers the space of a Herdr 2 host too, and starts there again.
#[gpui::test]
fn a_gesture_begins_in_the_first_space(cx: &mut TestAppContext) {
    use crate::core::{InitialDocSelection, SessionTarget};
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h2"}"#);
    stage.act(&view, cx, r#"{"do":"arrange","host":"h2","spaces":2}"#);
    let target_space = SessionTarget {
        host: practice::address("h2"),
        name: "default".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: Some(InitialDocSelection::Space(format!("sp{:032x}", 2))),
    };
    let connected = view.update(cx, |this, cx| this.connect_core_target(target_space, cx));
    connected.unwrap_or_else(|e| panic!("{e}"));
    wait(&view, cx, "the second space", |this| {
        target(this).as_deref() == Some("p2")
    });
    stage.act(&view, cx, r#"{"do":"open","host":"h2"}"#);
    wait(&view, cx, "the first prompt", |this| {
        target(this).as_deref() == Some("p1")
    });
    let tabs = view.update(cx, |this, _| this.core_tabs().len());
    assert_eq!(tabs, 2, "as every gesture starts");
}

/// Every sheet a gesture can begin under is open when the act is done, and
/// gone when the next gesture is arranged.
#[gpui::test]
fn a_sheet_the_app_opened_is_closed_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    wait(&view, cx, "the terminal", has_destination);
    let open = |this: &Smoke| -> Vec<&str> {
        let sheet = this.shell.hosts_sheet.add.as_ref();
        [
            ("settings", this.settings_modal),
            (
                "add_host",
                sheet.is_some_and(|sheet| sheet.mode == SheetMode::Add),
            ),
            (
                "edit_host",
                sheet.is_some_and(|sheet| sheet.mode == SheetMode::Edit),
            ),
            ("command_palette", this.actions.palette.is_open()),
            ("find", this.find.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, open)| open.then_some(name))
        .collect()
    };
    for command in [
        "settings",
        "add_host",
        "edit_host",
        "command_palette",
        "find",
    ] {
        stage.act(&view, cx, r#"{"do":"run","command":"focus_terminal"}"#);
        wait(&view, cx, "the terminal", has_destination);
        stage.act(
            &view,
            cx,
            &format!(r#"{{"do":"run","command":"{command}"}}"#),
        );
        assert_eq!(view.update(cx, |this, _| open(this)), [command]);
        view.update(cx, |_, cx| tidy(cx));
        wait(&view, cx, "nothing over it", |this| open(this).is_empty());
    }
}

/// The same for what only the hand opens. The owner can give a gesture up with
/// it on the screen, and the next one would type into it.
#[gpui::test]
fn what_the_hand_left_open_is_closed_too(cx: &mut TestAppContext) {
    use crate::{shell::footer::keys::KeyOwner, shell::sidebar::long_press::PressedRow};
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let open = r#"{"do":"open","host":"h1"}"#;
    stage.act(&view, cx, open);
    wait(&view, cx, "the terminal", has_destination);
    let host = practice::address("h1");
    for name in ["forward sheet", "new space", "row menu"] {
        let opened = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                match name {
                    "forward sheet" => this.open_forward_sheet(host.clone(), window, cx),
                    "new space" => this.open_new_space(cx),
                    _ => {
                        this.sidebar_long_press(PressedRow::Host(host.clone()), Default::default())
                    }
                }
                this.key_owner() != KeyOwner::Terminal || this.shell.sidebar.long_press.is_some()
            })
        });
        assert!(opened, "{name}");
        stage.act(&view, cx, open);
        wait(&view, cx, name, |this| {
            this.key_owner() == KeyOwner::Terminal
                && this.shell.sidebar.long_press.is_none()
                && has_destination(this)
        });
    }
}

#[gpui::test]
fn a_command_waits_its_time_and_dies_with_its_attempt(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    let late = view.update(cx, |_, cx| start("settings", 60_000, &stage.turn, cx));
    cx.run_until_parked();
    assert!(!view.update(cx, |this, _| this.settings_modal), "not yet");
    drop(stage.alive.take());
    cx.executor().advance_clock(Duration::from_secs(61));
    cx.run_until_parked();
    assert!(
        !view.update(cx, |this, _| this.settings_modal),
        "not any more"
    );
    assert!(late.try_recv().is_err());
}

/// What a session leaves in the app's container: the app writes down the tabs
/// of every Herdr 2 host, and nobody would ever delete those of this one.
#[gpui::test]
fn the_saved_tabs_of_a_practice_host_go_with_the_session(cx: &mut TestAppContext) {
    let root = scratch("practice-layouts");
    crate::core::TEST_ROOT.with(|own| own.replace(Some(root.clone())));
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let saved = || -> Vec<String> {
        let files = std::fs::read_dir(&root).into_iter().flatten();
        files
            .filter_map(|file| file.ok()?.file_name().into_string().ok())
            .collect()
    };
    stage.act(&view, cx, r#"{"do":"open","host":"h2"}"#);
    stage.act(&view, cx, r#"{"do":"run","command":"focus_tab_2"}"#);
    wait(&view, cx, "the file", |_| !saved().is_empty());
    let own = root.join("core-6f776e6572-default.json");
    std::fs::write(&own, "{}").unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| acts::leave(this, None, cx));
    wait(&view, cx, "only the owner's", |_| {
        saved() == ["core-6f776e6572-default.json"]
    });
    drop(stage);
    crate::core::TEST_ROOT.with(|own| own.take());
    let _ = std::fs::remove_dir_all(root);
}

/// The app was killed in the middle of a session, so nobody gave anything back.
#[gpui::test]
fn the_next_launch_takes_the_saved_tabs_away(cx: &mut TestAppContext) {
    let bench = Bench::new("killed-layouts");
    let root = bench.root.join("herdr2");
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    crate::core::TEST_ROOT.with(|own| own.replace(Some(root.clone())));
    let name = |host: &str| {
        let hex: String = host.bytes().map(|byte| format!("{byte:02x}")).collect();
        root.join(format!("core-{hex}-default.json"))
    };
    let (own, left) = (name("owner@own-host"), name(&practice::address("h2")));
    for file in [&own, &left] {
        std::fs::write(file, "{}").unwrap_or_else(|e| panic!("{e}"));
    }
    let (view, cx) = bench.launch(catalog(), cx);
    wait(&view, cx, "the practice host's file", |_| !left.exists());
    assert!(own.exists());
    crate::core::TEST_ROOT.with(|own| own.take());
}

#[gpui::test]
fn the_next_launch_takes_the_pins_of_practice_agents_away(cx: &mut TestAppContext) {
    let bench = Bench::new("killed-pins");
    let root = bench.root.join("pins");
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    crate::core::TEST_ROOT.with(|own| own.replace(Some(root.clone())));
    let file = root.join("yebisu-agent-pins.json");
    let pin = |host: &str| serde_json::json!({"host": host, "herdr": 1, "pane": "p1", "boot": "b"});
    let (own, left) = (pin("owner@own-host"), pin(&practice::address("h1")));
    let both = serde_json::json!([left, own]).to_string();
    std::fs::write(&file, both).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = bench.launch(catalog(), cx);
    let only = serde_json::json!([own]).to_string();
    wait(&view, cx, "only the owner's pin", |_| {
        std::fs::read_to_string(&file).is_ok_and(|pins| pins == only)
    });
    crate::core::TEST_ROOT.with(|own| own.take());
}

/// The runner waits for what it arranged, and takes away what its commands left
/// open when the gesture is repeated.
#[gpui::test]
fn a_repeated_gesture_begins_as_the_first_time(cx: &mut TestAppContext) {
    let bench = Bench::new("run-again");
    let text = r#"{"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}], "gestures": [
     {"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5, "prepare": [
         {"do": "open", "host": "h1"},
         {"do": "arrange", "host": "h1", "tabs": 3, "panes": 2},
         {"do": "run", "command": "focus_right"},
         {"do": "run", "command": "settings"}],
      "claims": [{"items": ["m/1"], "say": "x", "source": "hand",
          "checks": [{"check": "seen", "what": {"is": "any_key", "origin": "hardware"},
                      "times": {"at_least": 1}}]}]}]}"#;
    let text = Catalog::parse(text).unwrap_or_else(|e| panic!("{e}"));
    let hosts = || -> Result<Box<dyn Hosts>> { Ok(Box::new(practice::Practice::start())) };
    let (view, cx) = bench.launch_with(text, hosts, cx);
    cx.update(|window, _| window.activate_window());
    let arranged = |view: &View, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let board = this.terminal.live.snapshot.as_deref();
            let board = board.unwrap_or_else(|| panic!("no board"));
            let pane = board.focused_pane_id.clone().unwrap_or_default();
            (
                board.tabs.len(),
                board.panes.len(),
                pane,
                this.settings_modal,
            )
        })
    };
    first_turn(&view, cx);
    let first = arranged(&view, cx);
    assert_eq!(first, (3, 4, "p2".to_owned(), true));
    // A sheet left open would block `focus_right`, and the act would fail.
    bench_tests::press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    assert_eq!(arranged(&view, cx), first);
    // The end gives the app back as it was.
    bench_tests::press(&view, cx, Press::Pause);
    bench_tests::wait(&view, cx, "the owner's app", |this| {
        !this.settings_modal && this.setup.hosts == ["owner@own-host"]
    });
}

/// A host does an act after the runner went on. One that it could not do is no
/// part of the gesture, and "it never happened" would be true for that reason.
#[gpui::test]
fn an_act_that_a_host_could_not_do_ends_the_attempt(cx: &mut TestAppContext) {
    let bench = Bench::new("run-undone");
    let hosts = || -> Result<Box<dyn Hosts>> { Ok(Box::new(practice::Practice::start())) };
    for act in [
        r#"{"do": "print", "host": "h1", "text": "x", "pane": "p9"}"#,
        r#"{"do": "agent", "host": "h1", "pane": "p9", "state": "idle"}"#,
    ] {
        let text = format!(
            r#"{{"id": "c", "stages": [{{"id": "s", "title": "s", "setup": []}}], "gestures": [
             {{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5,
              "prepare": [{{"do": "open", "host": "h1"}}, {act}],
              "claims": [{{"items": ["m/1"], "say": "x", "source": "hand",
                  "checks": [{{"check": "seen", "what": {{"is": "any_key", "origin": "hardware"}},
                              "times": {{"at_least": 1}}}}]}}]}}]}}"#
        );
        let text = Catalog::parse(&text).unwrap_or_else(|e| panic!("{e}"));
        let (view, cx) = bench.launch_with(text, hosts, cx);
        cx.update(|window, _| window.activate_window());
        bench_tests::press(&view, cx, Press::Begin);
        bench_tests::press(&view, cx, Press::Ready);
        bench_tests::wait(&view, cx, act, |this| {
            let run = this.device_check.run();
            run.is_some_and(
                |run| matches!(&run.phase, Phase::Broken(why) if why.contains("h1 failed ")),
            )
        });
        bench_tests::press(&view, cx, Press::Pause);
    }
}

/// Some of yebisu's commands change a setting of the owner's. It is back before
/// the gesture is repeated, or every attempt would begin one step further.
#[gpui::test]
fn a_setting_that_a_command_changed_is_given_back(cx: &mut TestAppContext) {
    let bench = Bench::new("run-setting");
    let text = r#"{"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}], "gestures": [
     {"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5, "prepare": [
         {"do": "run", "command": "increase_font_size"},
         {"do": "open", "host": "h1"},
         {"do": "run", "command": "toggle_sidebar"}],
      "claims": [{"items": ["m/1"], "say": "x", "source": "hand",
          "checks": [{"check": "seen", "what": {"is": "any_key", "origin": "hardware"},
                      "times": {"at_least": 1}}]}]}]}"#;
    let text = Catalog::parse(text).unwrap_or_else(|e| panic!("{e}"));
    let hosts = || -> Result<Box<dyn Hosts>> { Ok(Box::new(practice::Practice::start())) };
    let (view, cx) = bench.launch_with(text, hosts, cx);
    cx.update(|window, _| window.activate_window());
    let now = |view: &View, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let values = this.settings_values();
            (values.text_scale.percent(), values.board_hidden)
        })
    };
    let owners = now(&view, cx);
    first_turn(&view, cx);
    let first = now(&view, cx);
    assert!(first.0 > owners.0 && first.1 != owners.1, "{first:?}");
    bench_tests::press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    assert_eq!(now(&view, cx), first);
    bench_tests::press(&view, cx, Press::Pause);
    bench_tests::wait(&view, cx, "the owner's settings", |this| {
        let values = this.settings_values();
        (values.text_scale.percent(), values.board_hidden) == owners
    });
}

/// `open` promises a prompt that has the focus.
#[gpui::test]
fn a_gesture_begins_with_the_focus_in_the_terminal(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    for host in ["h1", "h2"] {
        let open = format!(r#"{{"do":"open","host":"{host}"}}"#);
        stage.act(&view, cx, &open);
        wait(&view, cx, "the terminal", has_destination);
        stage.act(&view, cx, r#"{"do":"run","command":"focus_terminal"}"#);
        stage.act(&view, cx, r#"{"do":"run","command":"release_focus"}"#);
        let focused = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window))
        };
        assert!(!focused(cx));
        stage.act(&view, cx, &open);
        cx.run_until_parked();
        assert!(focused(cx), "{host}");
    }
}

/// The boot of a practice host and the ids of its panes are the same in every
/// gesture, so a pin of the gesture before would fit the agent of the next.
#[gpui::test]
fn a_gesture_begins_without_pins(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    pin_first_agent(&view, cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    assert!(!view.update(cx, |this, _| is_pinned(this)));
}

fn first_agent() -> crate::shell::sidebar::AgentIdentity {
    crate::shell::sidebar::AgentIdentity {
        host: practice::address("h1"),
        kind: HerdrKind::Herdr1,
        pane: "p1".into(),
    }
}

fn is_pinned(this: &Smoke) -> bool {
    let sidebar = &this.shell.sidebar;
    sidebar.is_agent_pinned(&first_agent(), "h1-boot-1")
}

/// As the agent's menu in the sidebar does it.
#[track_caller]
fn pin_first_agent(view: &View, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        let generation = this.terminal.link.generation;
        let pinned = this.toggle_sidebar_agent_pin(first_agent(), "h1-boot-1", generation, cx);
        pinned.unwrap_or_else(|e| panic!("{e}"));
        assert!(is_pinned(this));
    });
}

#[test]
fn only_a_command_of_yebisu_is_known() {
    let catalog = catalog();
    assert!(!catalog.gestures.is_empty());
    for name in [
        "split_right",
        "toggle_zoom",
        "focus_tab_9",
        "settings",
        "find",
        "key:ctrl-enter",
        "key:up",
        "open_from_sheet:h1b",
        "open_from_sheet:h2",
        "paste_image",
    ] {
        assert!(known(name), "{name}");
    }
    for name in [
        "open_px0",
        "quit",
        "search",
        "",
        "Settings",
        "focus_pane_5",
        "key:",
        "open_from_sheet:",
        "open_from_sheet:owner@own-host",
    ] {
        assert!(!known(name), "{name}");
    }
}

/// The sheet is over the terminal when the other host is opened, and only a
/// practice host is.
#[gpui::test]
fn a_practice_host_is_opened_from_the_hosts_sheet(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    let from_sheet = r#"{"do":"run","command":"open_from_sheet:h1b"}"#;
    let refused = stage.try_act(&view, cx, from_sheet);
    let why = refused.err().map(|error| error.to_string());
    assert!(
        why.as_ref()
            .is_some_and(|why| why.contains("under the sheet")),
        "{why:?}"
    );
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    stage.act(&view, cx, from_sheet);
    wait(&view, cx, "the second host", |this| {
        let live = &this.terminal.live;
        this.terminal.reconnect.target == practice::address("h1b")
            && live.connected
            && live.surface.is_some()
    });
    view.update(cx, |this, _| {
        assert!(this.terminal.open && has_destination(this));
        assert!(!this.shell.hosts_sheet.list_open, "the sheet is gone");
    });
}

/// A key that the session sends goes the way of every other key, and is nobody's.
#[gpui::test]
fn a_key_of_the_session_is_sent_to_the_host(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    stage.act(&view, cx, r#"{"do":"run","command":"focus_terminal"}"#);
    let before = stage.rig.events().len();
    stage.act(&view, cx, r#"{"do":"run","command":"key:x"}"#);
    let mut seen = Vec::new();
    wait(&view, cx, "the key", |_| {
        seen = stage.rig.events().split_off(before);
        let mut got = seen.iter();
        got.any(|event| matches!(event, Event::Received { at, .. } if at.host == "h1"))
    });
    let keys: Vec<&Origin> = seen
        .iter()
        .filter_map(|event| match event {
            Event::Key { origin, .. } => Some(origin),
            _ => None,
        })
        .collect();
    assert!(!keys.is_empty(), "{seen:?}");
    assert!(
        keys.iter().all(|origin| **origin == Origin::Synthetic),
        "{keys:?}"
    );
}

#[gpui::test]
fn hosts_outlive_a_window_until_the_session_ends(cx: &mut TestAppContext) {
    // The tape's turn keeps the other tests away from the kept hosts.
    let stage = Stage::new();
    practice::end();
    let (first, fresh) = practice::Practice::keep();
    assert!(fresh);
    let (view, cx) = launch(cx);
    view.update(cx, |this, cx| {
        this.select_host_kind(&practice::address("h1"), HerdrKind::Herdr1);
        this.start_herdr1_connection(practice::address("h1"), cx);
    });
    wait(&view, cx, "the host", has_destination);
    let typed = Act::Shell {
        host: "h1".into(),
        line: "cat".into(),
        pane: None,
    };
    assert!(first.act(&typed).is_ok());
    drop(first);
    let (again, fresh) = practice::Practice::keep();
    assert!(!fresh, "the same hosts");
    assert!(practice::config("h1").is_ok());
    drop(again);
    practice::end();
    assert!(practice::config("h1").is_err(), "nobody keeps them now");
    drop(stage);
    assert!(
        view.update(cx, |this, _| current_core_session(&this.terminal))
            .is_none()
    );
}
