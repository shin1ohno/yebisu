//! N panes through the real worker (T2/T3/T11 of the N-pane plan): commands
//! sent straight to the worker, bypassing the catalog, split any pane past
//! two and sixteen; Zoom, Close, Resize and a narrow column change only the
//! tree; the layout file brings the tree back.
use super::{Command, Session, pane_tree::Axis, store};
use crate::app::Smoke;
use crate::shell::single_pane::{ColumnMetrics, Mailbox};
use gpui::{TestAppContext, VisualTestContext};
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

type Receipts = mpsc::Receiver<(u32, Vec<u8>)>;

fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/core-panes-{name}-{}",
        std::process::id()
    ))
}

struct Rig {
    view: gpui::Entity<Smoke>,
    root: PathBuf,
    host: crate::core_mock::Host,
    column: Mailbox,
}

impl Rig {
    fn start(cx: &mut VisualTestContext, view: gpui::Entity<Smoke>, rig: &Rig) -> Receipts {
        let (backend, receipts) = rig
            .host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock: {e}"));
        let (root, column) = (rig.root.clone(), rig.column.clone());
        view.update(cx, |this, _| {
            this.select_host("core-panes");
            this.terminal.core_mode = true;
            let generation = this.terminal.link.reset();
            this.terminal.core = Some(
                Session::start(
                    "core-panes".into(),
                    generation,
                    this.terminal.link.inbox.clone(),
                    move || Ok(backend),
                    Some(root),
                    column,
                )
                .unwrap_or_else(|e| panic!("start: {e}")),
            );
        });
        receipts
    }

    fn send(&self, cx: &mut VisualTestContext, command: Command) {
        self.view.update(cx, |this, _| {
            this.terminal
                .core
                .as_ref()
                .unwrap_or_else(|| panic!("core"))
                .send(command)
                .unwrap_or_else(|e| panic!("send: {e}"));
        });
    }

    /// Polls the view until `done` holds for its live state.
    fn until(
        &self,
        cx: &mut VisualTestContext,
        what: &str,
        done: impl Fn(&crate::live::Live) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if self.view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.live.connected && done(&this.terminal.live)
            }) {
                return;
            }
            let status = self
                .view
                .update(cx, |this, _| this.terminal.live.status.clone());
            assert!(Instant::now() < deadline, "{what}: {status}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn saved(&self) -> store::Saved {
        store::load_workspace(Some(&self.root), "core-panes", "default")
            .unwrap_or_else(|e| panic!("saved: {e}"))
            .tabs
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("tab"))
            .layout
    }

    fn stop(&self, cx: &mut VisualTestContext) {
        let finished = self.view.update(cx, |this, _| {
            this.terminal
                .core
                .take()
                .unwrap_or_else(|| panic!("session"))
                .finished
                .clone()
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        while !finished.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "worker did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn panes(live: &crate::live::Live) -> usize {
    live.surface.as_ref().map_or(0, |s| s.panes.len())
}

fn ids(saved: &store::Saved) -> Vec<&str> {
    saved.ids.iter().map(|id| id.as_str()).collect()
}

/// `[ t1 | t2 / t4 | t3 ]`: split right twice, then split the middle pane
/// (neither first nor last) down.
fn four(cx: &mut VisualTestContext, rig: &Rig) {
    rig.send(
        cx,
        Command::Resize(Size::new(200, 60).unwrap_or_else(|e| panic!("{e}"))),
    );
    rig.until(cx, "first pane", |live| live.status.contains("1 pane(s)"));
    rig.send(cx, Command::SplitInDirection(false));
    rig.until(cx, "two", |live| live.status.contains("2 pane(s)"));
    rig.send(cx, Command::SplitInDirection(false));
    rig.until(cx, "three", |live| live.status.contains("3 pane(s)"));
    rig.send(cx, Command::Focus(1));
    rig.until(cx, "focus", |live| live.status.contains("active 2"));
    rig.send(cx, Command::SplitInDirection(true));
    rig.until(cx, "four", |live| {
        live.status.contains("4 pane(s)") && live.status.contains("Mixed") && panes(live) == 4
    });
}

#[gpui::test]
fn the_worker_splits_any_pane_past_two_and_sixteen(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("many"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let saved = rig.saved();
    let four = ids(&saved);
    assert_eq!(four.len(), 4);
    assert_eq!(saved.active, 2, "the new pane is focused");
    let tree = saved.tree.clone().unwrap_or_else(|| panic!("tree"));
    // `[ a | b / new | c ]`: the middle pane was split, nothing else moved.
    assert_eq!(tree.parent_axis(four[2]), Some(Axis::Column));
    assert_eq!(tree.parent_axis(four[1]), Some(Axis::Column));
    assert_eq!(tree.parent_axis(four[3]), Some(Axis::Row));
    assert_eq!(tree.parent_axis(four[0]), Some(Axis::Row));
    for i in 4..17 {
        rig.send(cx, Command::SplitInDirection(i % 2 == 0));
        let want = format!("{} pane(s)", i + 1);
        rig.until(cx, &want, |live| live.status.contains(&want));
    }
    let saved = rig.saved();
    assert_eq!(saved.ids.len(), 17);
    let mut distinct = ids(&saved);
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 17, "every split runs its own terminal");
    assert!(
        saved
            .tree
            .as_ref()
            .is_some_and(super::pane_tree::Node::valid)
    );
    // Input reaches the seventeenth terminal, the one focused now.
    let destination = view.update(cx, |this, _| {
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"))
    });
    rig.send(
        cx,
        Command::Input(destination, ClientPaneInputEvent::TextCommit("N17".into())),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (channel, bytes) = receipts
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("wire {e}"));
        if bytes == b"N17" {
            assert_eq!(channel, 17, "the newest attachment received it");
            break;
        }
        assert!(Instant::now() < deadline, "no N17");
    }
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[gpui::test]
fn zoom_close_and_resize_change_only_the_tree(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("ops"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let receipts = Rig::start(cx, view, &rig);
    four(cx, &rig);
    // Zoom draws the focused pane alone; the tree stays.
    rig.send(cx, Command::ToggleZoom);
    rig.until(cx, "zoomed", |live| {
        live.status.contains("Zoomed") && panes(live) == 1
    });
    assert!(rig.saved().zoomed);
    assert_eq!(rig.saved().ids.len(), 4);
    rig.send(cx, Command::ToggleZoom);
    rig.until(cx, "unzoomed", |live| {
        live.status.contains("Mixed") && panes(live) == 4
    });
    // A step moves only the focused pane's line.
    let before = rig.saved().tree.unwrap_or_else(|| panic!("tree"));
    rig.send(cx, Command::ResizePane(super::pane_tree::Direction::Down));
    let deadline = Instant::now() + Duration::from_secs(30);
    while rig.saved().tree.as_ref() == Some(&before) {
        rig.until(cx, "resize", |_| true);
        assert!(Instant::now() < deadline, "resize step did not land");
    }
    let stepped = rig.saved().tree.unwrap_or_else(|| panic!("tree"));
    assert_eq!(stepped.terminals(), before.terminals());
    // A drag of the root's first line to a third of the frame.
    let (cols, rows) = rig.view.update(cx, |this, _| {
        let surface = this
            .terminal
            .live
            .surface
            .clone()
            .unwrap_or_else(|| panic!("surface"));
        (surface.frame.width, surface.frame.height)
    });
    let line = |rig: &Rig| {
        let laid = super::pane_tree::layout(
            &rig.saved().layout().unwrap_or_else(|| panic!("tree")),
            cols,
            rows,
            None,
        );
        (
            laid.dividers[0].at,
            laid.dividers[1].at - laid.dividers[0].at,
        )
    };
    let (before, _) = line(&rig);
    let at = before / 2;
    rig.send(
        cx,
        Command::MoveDivider {
            path: Vec::new(),
            index: 0,
            at,
        },
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        rig.until(cx, "drag", |_| true);
        // The root's first line moved left; the middle pane grew by as much.
        let (after, middle) = line(&rig);
        if after + 5 < before {
            assert!(middle > before / 2, "{after} {middle}");
            break;
        }
        assert!(Instant::now() < deadline, "drag did not land: {after}");
    }
    // Close the inner leaf: its column collapses, the pane before it is
    // focused, and only its terminal is killed.
    let all = ids(&rig.saved())
        .iter()
        .map(|id| (*id).to_owned())
        .collect::<Vec<_>>();
    rig.send(cx, Command::ClosePane(all[2].clone()));
    rig.until(cx, "closed", |live| {
        live.status.contains("3 pane(s)") && panes(live) == 3
    });
    let saved = rig.saved();
    assert_eq!(ids(&saved), [&*all[0], &*all[1], &*all[3]]);
    assert_eq!(saved.active, 1);
    assert_eq!(
        saved.layout().and_then(|tree| tree.parent_axis(&all[1])),
        Some(Axis::Row)
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (channel, bytes) = receipts
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("wire {e}"));
        let text = String::from_utf8_lossy(&bytes);
        if channel == 0 && text.contains("terminal.kill") {
            assert!(text.contains(&format!("\"{}\"", all[2])), "{text}");
            break;
        }
        assert!(Instant::now() < deadline, "no kill");
    }
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[gpui::test]
fn a_narrow_column_draws_one_pane_and_the_tree_comes_back(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("narrow"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let metrics = |width: f32| ColumnMetrics {
        width,
        height: 900.0,
        cell_width: 8.0,
        cell_height: 16.0,
        focus_only: false,
    };
    // Below the two-pane width: one pane, all four stay in the tab.
    rig.column.publish(Some(metrics(500.0)));
    rig.send(
        cx,
        Command::Resize(Size::new(60, 50).unwrap_or_else(|e| panic!("{e}"))),
    );
    rig.until(cx, "one pane", |live| {
        live.status.contains("One pane") && panes(live) == 1
    });
    assert_eq!(rig.saved().ids.len(), 4);
    // A split while one pane is drawn is still created (Option C).
    rig.send(cx, Command::SplitInDirection(false));
    rig.until(cx, "five", |live| {
        live.status.contains("5 pane(s)") && live.status.contains("One pane")
    });
    // Without the narrow column the tree comes back (the minimum against a
    // measured column is `screen_tests::tree`'s).
    rig.column.publish(None);
    rig.send(
        cx,
        Command::Resize(Size::new(290, 54).unwrap_or_else(|e| panic!("{e}"))),
    );
    rig.until(cx, "tiled", |live| {
        live.status.contains("5 pane(s)") && panes(live) == 5
    });
    rig.stop(cx);
    // The layout file brings the same tree back on the next connection.
    let saved = rig.saved();
    let _receipts = Rig::start(cx, view, &rig);
    rig.send(
        cx,
        Command::Resize(Size::new(290, 54).unwrap_or_else(|e| panic!("{e}"))),
    );
    rig.until(cx, "restored", |live| {
        live.status.contains("5 pane(s)") && panes(live) == 5
    });
    let again = rig.saved();
    assert_eq!(ids(&again), ids(&saved));
    assert_eq!(again.tree, saved.tree);
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// yebisu's connect command may start the core, and a new terminal takes the
/// core's environment: neither may bring one of yebisu's own, such as the
/// NO_COLOR that turned every program's colours off.
#[gpui::test]
fn issue_514_new_terminals_and_the_core_get_no_environment_of_yebisus(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("environment"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view, &rig);
    rig.send(
        cx,
        Command::Resize(Size::new(200, 60).unwrap_or_else(|e| panic!("{e}"))),
    );
    rig.until(cx, "first pane", |live| live.status.contains("1 pane(s)"));
    rig.send(cx, Command::SplitInDirection(false));
    rig.until(cx, "split", |live| live.status.contains("2 pane(s)"));
    rig.send(cx, Command::NewTab);
    rig.until(cx, "new tab", |live| live.status.contains("1 pane(s)"));
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
    let runs = rig.host.asked("terminal.run");
    assert!(runs.len() >= 2, "a split and a tab: {runs:?}");
    for run in &runs {
        let env = &run["env"];
        assert!(
            env.is_null() || env.as_object().is_some_and(serde_json::Map::is_empty),
            "{run}"
        );
    }
    for (name, script) in crate::core::remote_scripts() {
        for word in ["NO_COLOR", "TERM=", "env ", "export "] {
            assert!(
                !script.contains(word) || name != "connect",
                "{name}: {word}"
            );
        }
    }
}
