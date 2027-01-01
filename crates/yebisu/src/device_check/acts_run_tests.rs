//! What the app arranges by itself on real practice hosts: another prefix,
//! spaces and panes, its own commands, and giving all of it back.
use super::{super::acts, *};
use crate::{
    actions::current_core_session,
    device_check::{
        bench_tests::{catalog, scratch, turn},
        practice::{self, tests::Rig},
    },
    discard_recovery_tests::{has_destination, key, prepare},
    shell::HerdrKind,
    terminal::InputTarget,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, sync::Arc, time::Instant};
use yebisu_check::catalog::Act;

type View = Entity<Smoke>;

/// The app, with an attempt that does acts as the runner does them.
struct Stage {
    rig: Rig,
    turn: Turn,
    alive: Cell<Option<Arc<()>>>,
}

impl Stage {
    fn new() -> Self {
        let rig = Rig::start();
        let (turn, alive) = turn();
        let alive = Cell::new(Some(alive));
        Self { rig, turn, alive }
    }

    /// Does `act` and waits for what the runner waits for.
    #[track_caller]
    fn act(&self, view: &View, cx: &mut VisualTestContext, act: &str) {
        let done = self.try_act(view, cx, act);
        done.unwrap_or_else(|error| panic!("{act}: {error}"));
    }

    fn try_act(&self, view: &View, cx: &mut VisualTestContext, text: &str) -> Result<()> {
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

fn launch(cx: &mut TestAppContext) -> (View, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

/// Polls as the app does, its host's config included, until `ready`.
#[track_caller]
fn wait(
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
        wait(&view, cx, "the terminal", |this| has_destination(this));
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

/// Every sheet a gesture can begin under is open when the act is done, and
/// gone when the next gesture is arranged.
#[gpui::test]
fn a_sheet_the_app_opened_is_closed_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (view, cx) = launch(cx);
    stage.act(&view, cx, r#"{"do":"open","host":"h1"}"#);
    wait(&view, cx, "the terminal", |this| has_destination(this));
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
        wait(&view, cx, "the terminal", |this| has_destination(this));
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
    ] {
        assert!(known(name), "{name}");
    }
    for name in ["open_px0", "quit", "search", "", "Settings", "focus_pane_5"] {
        assert!(!known(name), "{name}");
    }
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
    wait(&view, cx, "the host", |this| has_destination(this));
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
