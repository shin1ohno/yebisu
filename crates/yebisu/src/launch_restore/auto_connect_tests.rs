//! Saved hosts whose herdr-core server answers are connected without a tap,
//! and nothing is dialed where none answers (owner decision 2026-12-06).
//! Every dial goes to an in-process peer or fails; no test reaches a host.
use super::*;
use crate::{
    launch_restore::{Entry, LaunchRestore, Record, SpaceProbe},
    shell::HerdrKind,
    terminal_view::TerminalView,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ONE: &str = "qa@one.invalid";
const TWO: &str = "qa@two.invalid";

fn names(spaces: &[&str]) -> BTreeSet<String> {
    spaces.iter().map(|s| (*s).to_owned()).collect()
}

/// A probe that answers `spaces` for every host and logs who was asked.
fn answering(spaces: &[&str]) -> (Arc<SpaceProbe>, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    let spaces = names(spaces);
    let probe: Arc<SpaceProbe> = Arc::new(move |host| {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(host.to_owned());
        Ok(spaces.clone())
    });
    (probe, asked)
}

fn never_asked() -> Arc<SpaceProbe> {
    Arc::new(|host| panic!("{host} was asked which servers answer"))
}

fn asked(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn herdr2(host: &str, space: &str) -> Entry {
    Entry {
        host: host.into(),
        kind: HerdrKind::Herdr2,
        space: Some(space.into()),
    }
}

/// The state a launch reaches once the saved hosts and settings answered.
fn launch(this: &mut Smoke, record: Option<Record>, automatic: bool, probe: Arc<SpaceProbe>) {
    this.setup.hosts = vec![ONE.into(), TWO.into()];
    this.setup.loaded = true;
    this.terminal.reconnect.automatic = automatic;
    this.launch = LaunchRestore::loaded(record);
    // Restored spaces other than `default` are listed first; none here.
    this.launch.probe = Some(never_asked());
    this.launch.running_probe = Some(probe);
}

fn smoke(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    cx.add_window_view(|_, cx| Smoke::new(cx))
}

#[track_caller]
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        view.update(cx, |this, cx| this.poll_launch_restore(cx));
        cx.run_until_parked();
    }
}

#[track_caller]
fn wait_until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    predicate: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            predicate(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hidden<'a>(this: &'a Smoke, host: &str) -> Option<&'a TerminalView> {
    this.board.hidden_core.get(host)
}

fn core_name(view: &TerminalView) -> Option<String> {
    view.core.as_ref().map(|core| core.name().to_owned())
}

/// TWO auto-connected to `default` after a launch that restored ONE.
fn auto_connected(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = smoke(cx);
    let (probe, _) = answering(&["default"]);
    let record = Record {
        selected: None,
        others: vec![herdr2(ONE, "default")],
    };
    view.update(cx, |this, _| launch(this, Some(record), true, probe));
    settle(&view, cx);
    wait_until(&view, cx, "TWO is dialed", |this| {
        hidden(this, TWO).is_some_and(|view| view.auto_connected && view.core.is_some())
    });
    (view, cx)
}

#[test]
fn the_pick_is_default_then_the_newest_space_then_any() {
    assert_eq!(
        pick(&names(&["space-9", "default", "bonsai"])).as_deref(),
        Some("default")
    );
    assert_eq!(
        pick(&names(&["space-200", "space-1000", "bonsai"])).as_deref(),
        Some("space-1000")
    );
    assert_eq!(pick(&names(&["work", "bonsai"])).as_deref(), Some("bonsai"));
    assert_eq!(pick(&BTreeSet::new()), None);
}

#[test]
fn only_a_server_that_answered_is_running() {
    let rows = concat!(
        "[\"default\", [\"core-1\", [], 42]]\n",
        "[\"space-1\", null]\n",
        "[\"space-2\", \"unknown\"]\n",
        "[\"space-3\", [\"\", [], 7]]\n",
    );
    assert_eq!(
        crate::core::running_spaces(rows.as_bytes()),
        names(&["default"])
    );
    // A host without python3 lists names only: nothing is known to answer.
    assert!(crate::core::running_spaces(b"\0default\0space-1\0").is_empty());
}

#[gpui::test]
fn a_saved_host_whose_server_answers_is_connected_without_a_tap(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    let (probe, log) = answering(&["space-5", "default"]);
    let record = Record {
        selected: None,
        others: vec![herdr2(ONE, "default")],
    };
    view.update(cx, |this, _| launch(this, Some(record), true, probe));
    settle(&view, cx);
    wait_until(&view, cx, "TWO is dialed", |this| {
        hidden(this, TWO).is_some_and(|view| view.core.is_some())
    });
    view.update(cx, |this, _| {
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("no view of TWO"));
        assert!(two.auto_connected);
        assert!(two.core_mode);
        assert_eq!(core_name(two).as_deref(), Some("default"));
        // ONE is the record's: restored as saved, never asked or flagged.
        let one = hidden(this, ONE).unwrap_or_else(|| panic!("ONE not restored"));
        assert!(!one.auto_connected);
    });
    assert_eq!(asked(&log), [TWO]);
}

#[gpui::test]
fn nothing_is_dialed_where_no_server_answers(cx: &mut TestAppContext) {
    let unreachable: Arc<SpaceProbe> = Arc::new(|_| Err(crate::Error::Ssh("unreachable".into())));
    for (case, probe) in [("none", answering(&[]).0), ("unreachable", unreachable)] {
        let (view, cx) = smoke(cx);
        view.update(cx, |this, _| {
            launch(this, Some(Record::default()), true, probe)
        });
        settle(&view, cx);
        view.update(cx, |this, _| {
            assert!(
                this.board.hidden_core.is_empty(),
                "{case}: a view was opened"
            );
            assert!(this.launch.probing.is_empty(), "{case}: a probe is left");
        });
    }
}

#[gpui::test]
fn tap_reconnect_asks_nothing(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    view.update(cx, |this, _| {
        launch(this, Some(Record::default()), false, never_asked());
    });
    settle(&view, cx);
    view.update(cx, |this, _| assert!(this.board.hidden_core.is_empty()));
}

#[gpui::test]
fn a_host_whose_herdr2_is_shown_is_not_asked(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    let (probe, log) = answering(&["default"]);
    view.update(cx, |this, _| {
        launch(this, Some(Record::default()), true, probe);
        this.select_host_kind(ONE, HerdrKind::Herdr2);
    });
    settle(&view, cx);
    assert_eq!(asked(&log), [TWO]);
}

#[gpui::test]
fn the_record_leaves_an_auto_connected_view_out_until_it_is_selected(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    view.update(cx, |this, _| {
        let hosts = |record: &Record| {
            record
                .others
                .iter()
                .map(|entry| entry.host.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(hosts(&this.launch_snapshot()), [ONE]);
        this.select_host_kind(TWO, HerdrKind::Herdr2);
        assert!(!this.terminal.auto_connected);
        this.select_host_kind(ONE, HerdrKind::Herdr2);
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("TWO is not hidden"));
        assert!(!two.auto_connected);
        assert_eq!(this.launch_snapshot().others, [herdr2(TWO, "default")]);
    });
}

#[gpui::test]
fn an_auto_connected_view_is_dialed_again_only_while_its_server_answers(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    wait_until(&view, cx, "the first dial fails", |this| {
        hidden(this, TWO).is_some_and(|view| view.core.as_ref().is_some_and(|c| c.finished()))
    });
    let (stopped, log) = answering(&["space-5"]);
    view.update(cx, |this, cx| {
        this.launch.running_probe = Some(stopped);
        let two = this
            .board
            .hidden_core
            .get_mut(TWO)
            .unwrap_or_else(|| panic!("no TWO"));
        two.core_test_backend = Some(
            crate::core_mock::recorded(false)
                .unwrap_or_else(|e| panic!("{e}"))
                .0,
        );
        // The redial and Reconnect go through the same question.
        this.redial_hidden_core(TWO.into(), "default".into(), cx);
        this.redial_ended_hidden_cores(cx);
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("no TWO"));
        assert!(
            two.core_test_backend.is_some(),
            "dialed a server that is not running"
        );
    });
    assert_eq!(asked(&log), [TWO], "one question at a time per host");
    let (running, _) = answering(&["default"]);
    view.update(cx, |this, cx| {
        this.launch.running_probe = Some(running);
        this.redial_hidden_core(TWO.into(), "default".into(), cx);
    });
    wait_until(&view, cx, "TWO reconnects", |this| {
        hidden(this, TWO).is_some_and(|view| view.live.connected)
    });
    view.update(cx, |this, _| {
        assert!(hidden(this, TWO).is_some_and(|view| view.auto_connected));
    });
}

#[gpui::test]
fn a_view_the_user_opened_is_dialed_again_at_once(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![ONE.into()];
        this.launch.running_probe = Some(never_asked());
        let backend = crate::core_mock::recorded(false)
            .unwrap_or_else(|e| panic!("{e}"))
            .0;
        this.board.hidden_core.insert(
            ONE.into(),
            TerminalView {
                core_test_backend: Some(backend),
                ..Default::default()
            },
        );
        this.redial_hidden_core(ONE.into(), "default".into(), cx);
        assert!(hidden(this, ONE).is_some_and(|view| view.core_test_backend.is_none()));
    });
}

#[gpui::test]
fn a_return_asks_again_only_once_the_launch_restore_is_over(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![ONE.into()];
        this.terminal.reconnect.automatic = true;
        this.launch.running_probe = Some(never_asked());
        this.auto_connect_on_return(cx);
        // Over, but a restored space is still being listed.
        this.launch.phase = super::super::Phase::Done;
        this.launch.pending = 1;
        this.auto_connect_on_return(cx);
        this.launch.pending = 0;
    });
    cx.run_until_parked();
    let (probe, log) = answering(&[]);
    view.update(cx, |this, _| {
        this.launch.phase = super::super::Phase::Done;
        this.launch.running_probe = Some(probe);
    });
    view.update(cx, |this, cx| this.auto_connect_on_return(cx));
    cx.run_until_parked();
    assert_eq!(asked(&log), [ONE]);
}

/// Once for each return of a minimised Mac window, not whenever another app
/// was in front, and never under `Return: Tap reconnect`.
#[gpui::test]
fn a_minimised_mac_window_asks_again_on_its_return(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase::{Active, Background, Foreground, Inactive};
    let (view, cx) = smoke(cx);
    let (probe, log) = answering(&[]);
    view.update(cx, |this, _| {
        this.on_mac = true;
        this.setup.hosts = vec![ONE.into()];
        this.launch.phase = super::super::Phase::Done;
        this.launch.running_probe = Some(probe);
    });
    for (automatic, phases, total) in [
        (true, &[Inactive, Active][..], 0),
        (true, &[Inactive, Background, Foreground, Active], 1),
        (true, &[Inactive, Active], 1),
        (false, &[Inactive, Background, Foreground, Active], 1),
    ] {
        view.update(cx, |this, cx| {
            this.terminal.reconnect.automatic = automatic;
            for phase in phases {
                this.lifecycle(*phase, cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(asked(&log).len(), total, "{automatic} {phases:?}");
    }
}

fn mock_backend() -> sheprd_core_client::CoreBackend {
    crate::core_mock::recorded(false)
        .unwrap_or_else(|e| panic!("{e}"))
        .0
}

fn two_mut(this: &mut Smoke) -> &mut TerminalView {
    this.board
        .hidden_core
        .get_mut(TWO)
        .unwrap_or_else(|| panic!("no view of TWO"))
}

#[gpui::test]
fn a_return_that_cannot_ask_keeps_the_space_for_the_redial(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    let unreachable: Arc<SpaceProbe> = Arc::new(|_| Err(crate::Error::Ssh("unreachable".into())));
    view.update(cx, |this, cx| {
        this.lifecycle(gpui::AppLifecyclePhase::Background, cx);
        this.launch.running_probe = Some(unreachable);
        this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("no view of TWO"));
        assert!(two.core.is_none(), "dialed although no server answered");
        assert_eq!(
            two.reconnect.core_session_on_return.as_deref(),
            Some("default"),
            "the space to dial was lost"
        );
        assert!(this.launch.probing.is_empty());
    });
    let (running, log) = answering(&["default"]);
    view.update(cx, |this, cx| {
        this.redial.enabled = true;
        this.launch.running_probe = Some(running);
        two_mut(this).core_test_backend = Some(mock_backend());
        let start = Instant::now();
        this.poll_core_redial_at(start, cx);
        this.poll_core_redial_at(start + Duration::from_secs(1), cx);
    });
    wait_until(&view, cx, "TWO reconnects", |this| {
        hidden(this, TWO).is_some_and(|view| view.live.connected)
    });
    view.update(cx, |this, _| {
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("no view of TWO"));
        assert!(two.auto_connected);
        assert_eq!(two.reconnect.core_session_on_return, None);
    });
    assert_eq!(asked(&log), [TWO]);
}

#[gpui::test]
fn the_auto_connected_space_becomes_the_hosts_selected_space(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    let (probe, _) = answering(&["space-5"]);
    let record = Record {
        selected: None,
        others: vec![herdr2(ONE, "default")],
    };
    view.update(cx, |this, _| launch(this, Some(record), true, probe));
    settle(&view, cx);
    wait_until(&view, cx, "TWO is dialed", |this| {
        hidden(this, TWO).is_some_and(|view| view.core.is_some())
    });
    view.update(cx, |this, _| {
        let two = hidden(this, TWO).unwrap_or_else(|| panic!("no view of TWO"));
        assert_eq!(core_name(two).as_deref(), Some("space-5"));
        // Reconnect once TWO is selected dials this, not `default`.
        assert_eq!(this.shell.herdr2.selected_session(TWO), "space-5");
        assert_eq!(this.shell.herdr2.selected_session(ONE), "default");
    });
}

#[gpui::test]
fn nothing_is_dialed_while_a_host_job_runs(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx);
    let (probe, log) = answering(&["default"]);
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![ONE.into()];
        this.terminal.reconnect.automatic = true;
        this.launch.running_probe = Some(probe);
        this.auto_connect_hosts(&BTreeSet::new(), cx);
        // The host's delete starts while it is asked.
        this.setup.busy = true;
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert!(
            this.board.hidden_core.is_empty(),
            "dialed during a host job"
        );
        this.launch.running_probe = Some(never_asked());
        this.auto_connect_hosts(&BTreeSet::new(), cx);
    });
    cx.run_until_parked();
    assert_eq!(asked(&log), [ONE]);
}

#[gpui::test]
fn reconnect_dials_an_auto_connected_view_under_tap_reconnect(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    wait_until(&view, cx, "the first dial fails", |this| {
        hidden(this, TWO).is_some_and(|view| view.core.as_ref().is_some_and(|c| c.finished()))
    });
    let (running, log) = answering(&["default"]);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.automatic = false;
        this.launch.running_probe = Some(running);
        let two = two_mut(this);
        two.reconnect.automatic = false;
        two.core_test_backend = Some(mock_backend());
        this.redial_ended_hidden_cores(cx);
    });
    wait_until(&view, cx, "TWO reconnects on the tap", |this| {
        hidden(this, TWO).is_some_and(|view| view.live.connected)
    });
    assert_eq!(asked(&log), [TWO]);
}

/// iPadOS suspends the app soon after Background: a dial started then runs
/// into a dying process. Every view waits for the return.
#[gpui::test]
fn issue_1834_nothing_is_dialed_between_background_and_the_return(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    let (running, log) = answering(&["default"]);
    let start = Instant::now();
    view.update(cx, |this, cx| {
        this.on_mac = false;
        this.redial.enabled = true;
        this.launch.running_probe = Some(running);
        this.lifecycle(gpui::AppLifecyclePhase::Background, cx);
        two_mut(this).core_test_backend = Some(mock_backend());
        // Longer than every wait of the schedule together.
        for second in 0..400 {
            this.poll_core_redial_at(start + Duration::from_secs(second), cx);
        }
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let two = two_mut(this);
        assert!(two.core_test_backend.is_some(), "dialed in the background");
        assert!(two.core.is_none());
        assert_eq!(two.redial, crate::core_redial::Redial::default());
    });
    assert!(asked(&log).is_empty(), "a host was asked in the background");
    view.update(cx, |this, cx| {
        this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
    });
    wait_until(&view, cx, "TWO reconnects", |this| {
        hidden(this, TWO).is_some_and(|view| view.live.connected)
    });
}

/// herdr-app#2076: a host set to take only a running Herdr 2 is never dialed
/// by its shown or hidden view while the space's server does not answer.
#[gpui::test]
fn issue_2076_no_dial_starts_a_server_on_a_running_only_host(cx: &mut TestAppContext) {
    const HOST: &str = "qa@running-only.invalid";
    let root = std::env::temp_dir().join(format!("yebisu-only-dial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    crate::core::running_only::set(&root, HOST, true).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = smoke(cx);
    let mut connected = Vec::new();
    for spaces in [&[][..], &["space-7"][..]] {
        for hidden_view in [true, false] {
            let (probe, log) = answering(spaces);
            crate::core::running_only::fake::answer(HOST, root.clone(), probe);
            view.update(cx, |this, cx| {
                this.setup.hosts = vec![HOST.into()];
                // The user opened it: the app itself asks nothing.
                this.launch.running_probe = Some(never_asked());
                let opened = TerminalView {
                    core_test_backend: Some(mock_backend()),
                    ..Default::default()
                };
                if hidden_view {
                    this.board.hidden_core.insert(HOST.into(), opened);
                    this.redial_hidden_core(HOST.into(), "space-7".into(), cx);
                } else {
                    this.board.hidden_core.clear();
                    this.terminal = opened;
                    let dialed = this.connect_named_core(HOST.into(), "space-7".into(), None, cx);
                    assert!(dialed.is_ok());
                }
            });
            // `Some(connected)` once the view says how its dial ended.
            let ended = |this: &Smoke| {
                let view = match hidden_view {
                    true => hidden(this, HOST)?,
                    false => &this.terminal,
                };
                let refused = view.live.status.contains("space-7 is not running");
                (view.live.connected || refused).then_some(view.live.connected)
            };
            wait_until(&view, cx, "the dial ends", |this| ended(this).is_some());
            assert_eq!(asked(&log), [HOST]);
            connected.extend(view.read_with(cx, |this, _| ended(this)));
        }
    }
    assert_eq!(connected, [false, false, true, true]);
    let _ = std::fs::remove_dir_all(root);
}

/// herdr-app #905: a Mac shows the terminal of a host this iPad connected in
/// the background; it must not be reflowed for a screen nobody looks at.
#[gpui::test]
fn issue_905_a_host_connected_in_the_background_sizes_no_terminal(cx: &mut TestAppContext) {
    let (view, cx) = auto_connected(cx);
    wait_until(&view, cx, "the first dial fails", |this| {
        hidden(this, TWO).is_some_and(|view| view.core.as_ref().is_some_and(|c| c.finished()))
    });
    let host = crate::core_mock::Host::default();
    host.set_live(&[]);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let (running, _) = answering(&["default"]);
    view.update(cx, |this, cx| {
        this.launch.running_probe = Some(running);
        let two = this.board.hidden_core.get_mut(TWO);
        two.unwrap_or_else(|| panic!("no TWO")).core_test_backend = Some(backend);
        this.redial_hidden_core(TWO.into(), "default".into(), cx);
    });
    wait_until(&view, cx, "TWO is listed", |this| {
        hidden(this, TWO).is_some_and(|view| view.live.connected)
    });
    host.sizes().set("t1", (144, 36));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(host.sizes().sent("t1"), [], "sized for nobody");
    assert_eq!(host.sizes().of("t1"), (144, 36));

    view.update(cx, |this, cx| {
        this.select_host_kind(TWO, HerdrKind::Herdr2);
        cx.notify();
    });
    wait_until(&view, cx, "TWO is drawn", |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|s| {
            this.terminal.size.is_some_and(|size| {
                (s.frame.width, s.frame.height) == (size.surface_size.cols, size.surface_size.rows)
            })
        })
    });
    let drawn = view.read_with(cx, |this, _| this.terminal.size);
    let drawn = drawn.unwrap_or_else(|| panic!("no size")).surface_size;
    let sent = host.sizes().sent("t1");
    assert_eq!(sent.iter().filter(|sent| sent.attach).count(), 1);
    assert!(
        sent.iter()
            .all(|sent| sent.size == (drawn.cols, drawn.rows)),
        "{sent:?}"
    );
}
