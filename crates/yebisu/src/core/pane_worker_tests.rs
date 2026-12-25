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

/// A tab that has no name of its own is called after what runs in it now:
/// the program's title, else the program. Neither stays once it ended.
#[gpui::test]
fn issue_1446_a_tab_is_named_after_what_runs_now(cx: &mut TestAppContext) {
    use super::status::{PollPlan, StatusSource};
    use serde_json::json;
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let host = crate::core_mock::Host::default();
    let runs =
        |program: &str| json!({"foreground": {"pid": 9, "name": program, "argv": [program]}});
    for (id, extra) in [
        ("t1", json!({"title": "Claude Code"})),
        (
            "t2",
            json!({"title": "Claude Code", "name": "Release notes"}),
        ),
    ] {
        host.doc().describe(id, extra);
        host.doc().describe(id, runs("claude"));
    }
    let (backend, _receipts) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    view.update(cx, |this, _| {
        this.select_host("core-names");
        this.terminal.core_mode = true;
        let generation = this.terminal.link.reset();
        this.terminal.core = Some(
            Session::start_with(
                "core-names".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                PollPlan {
                    source: StatusSource::Core,
                    period: Duration::from_millis(20),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let labels = |cx: &mut VisualTestContext, want: [&str; 2]| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let shown = view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.core_tabs()
                    .into_iter()
                    .map(|tab| tab.label)
                    .collect::<Vec<_>>()
            });
            // Each tab has one pane, which is called the same.
            let panes = view.read_with(cx, |this, _| {
                let core = this.terminal.core.as_ref();
                let core = core.unwrap_or_else(|| panic!("core"));
                let names = core.given_names(this.terminal.live.input_epoch);
                ["t1", "t2"].map(|id| names.get(id).cloned().unwrap_or_default())
            });
            if shown == want && panes == want {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{shown:?} and {panes:?}, not {want:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let focus = |cx: &mut VisualTestContext, id: &str| {
        view.update(cx, |this, _| {
            this.terminal
                .core
                .as_ref()
                .unwrap_or_else(|| panic!("core"))
                .send(Command::FocusAddress(id.into()))
                .unwrap_or_else(|e| panic!("send: {e}"));
        });
    };
    // Both terminals get an iPad-only tab.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.connected
    }) {
        assert!(Instant::now() < deadline, "not connected");
        std::thread::sleep(Duration::from_millis(5));
    }
    let spawned = view.read_with(cx, |this, _| this.core_tabs()[0].id.clone());
    focus(cx, "t1");
    focus(cx, "t2");
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .send(Command::CloseTab(spawned))
            .unwrap_or_else(|e| panic!("send: {e}"));
    });
    labels(cx, ["Claude Code", "Release notes"]);
    // `/exit`: the title of the agent stays, the shell runs.
    host.doc().describe("t1", runs("-zsh"));
    host.doc().describe("t2", runs("-zsh"));
    labels(cx, ["zsh", "Release notes"]);
    host.doc().describe("t1", runs("codex"));
    host.doc().describe("t2", runs("codex"));
    labels(cx, ["codex", "Release notes"]);
    host.doc().describe("t1", json!({"title": "fix the tests"}));
    labels(cx, ["fix the tests", "Release notes"]);
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

/// herdr-app #386: moving to a neighbour while zoomed shows the neighbour
/// alone at once; the split is never drawn between, and an edge changes
/// nothing.
#[gpui::test]
fn issue_386_moving_while_zoomed_never_shows_the_split(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("zoom-move"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let all = ids(&rig.saved())
        .iter()
        .map(|id| (*id).to_owned())
        .collect::<Vec<_>>();
    let tree = rig.saved().tree;
    rig.send(cx, Command::ToggleZoom);
    rig.until(cx, "zoomed", |live| {
        live.status.contains("Zoomed") && panes(live) == 1
    });
    let drawn = |live: &crate::live::Live| {
        let panes = live.surface.iter().flat_map(|surface| &surface.panes);
        panes.map(|pane| pane.pane_id.clone()).collect::<Vec<_>>()
    };
    // `[ 0 | 1 / 2 | 3 ]`, from the lower middle pane.
    use sheprd_commands::Command as Action;
    for (action, to) in [
        (Action::FocusRight, 3),
        (Action::FocusLeft, 1),
        (Action::FocusDown, 2),
        (Action::FocusUp, 1),
        (Action::FocusLeft, 0),
    ] {
        view.update(cx, |this, _| {
            this.run_action(action)
                .unwrap_or_else(|e| panic!("{action:?}: {e}"));
        });
        let seen = std::cell::RefCell::new(Vec::new());
        rig.until(cx, "the neighbour", |live| {
            seen.borrow_mut().push(drawn(live));
            drawn(live) == [all[to].clone()]
        });
        for shown in seen.into_inner() {
            assert_eq!(shown.len(), 1, "{action:?} drew {shown:?}");
        }
        let saved = rig.saved();
        assert!(saved.zoomed, "{action:?} ended Zoom");
        assert_eq!((saved.active, &saved.tree), (to, &tree), "{action:?}");
    }
    // The first pane has nothing to its left.
    view.update(cx, |this, _| {
        assert!(this.run_action(Action::FocusLeft).is_err(), "an edge moved");
        assert_eq!(drawn(&this.terminal.live), [all[0].clone()]);
    });
    assert!(rig.saved().zoomed);
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// herdr-app #2135: a power loss left the layout file full of zeros. The
/// host still opens; the file is set aside, and a later save is read back.
#[gpui::test]
fn issue_2135_a_zero_filled_layout_file_does_not_block_the_host(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("zeros"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let hex = "core-panes".bytes().map(|b| format!("{b:02x}"));
    let file = rig
        .root
        .join(format!("core-{}-default.json", hex.collect::<String>()));
    std::fs::create_dir_all(&rig.root).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&file, [0; 700]).unwrap_or_else(|e| panic!("{e}"));
    let _receipts = Rig::start(cx, view, &rig);
    rig.until(cx, "the host", |live| live.status.contains("1 pane(s)"));
    assert_eq!(rig.saved().ids.len(), 1);
    let aside = std::fs::read(file.with_extension("damaged"));
    let aside = aside.unwrap_or_else(|e| panic!("set aside: {e}"));
    assert_eq!(aside, [0; 700]);
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// A tap on another agent of a zoomed tab: the zoom follows the focus, so
/// the keys never go to a pane that is not drawn.
#[gpui::test]
fn issue_503_focusing_a_hidden_pane_of_a_zoomed_tab_shows_it(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("zoom-focus"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    rig.send(cx, Command::Focus(3));
    rig.until(cx, "the last pane", |live| live.status.contains("active 4"));
    rig.send(cx, Command::ToggleZoom);
    rig.until(cx, "zoomed", |live| {
        live.status.contains("Zoomed") && panes(live) == 1
    });
    let hidden = ids(&rig.saved())[1].to_owned();
    rig.send(cx, Command::FocusAddress(hidden.clone()));
    rig.until(cx, "the tapped agent has the focus", |live| {
        live.snapshot
            .as_ref()
            .is_some_and(|s| s.focused_pane_id.as_deref() == Some(&hidden))
    });
    let destination = view.update(cx, |this, _| {
        let surface = this
            .terminal
            .live
            .surface
            .clone()
            .unwrap_or_else(|| panic!("surface"));
        let drawn = surface
            .panes
            .iter()
            .map(|pane| pane.pane_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(drawn, [&*hidden], "the focused pane is not the drawn one");
        assert!(this.terminal.live.status.contains("Zoomed"));
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"))
    });
    assert!(rig.saved().zoomed, "the tab is still zoomed");
    // The mock numbers the attachments from 1, in order, and each screen
    // names its own: the pane's program is drawn, not only its id.
    let attached = rig.host.doc().attachments();
    let channel = attached
        .iter()
        .rposition(|address| *address == hidden)
        .map_or(0, |index| index as u32 + 1);
    let own = format!("· pane {channel} ");
    rig.until(cx, "the tapped agent's screen", |live| {
        live.surface.as_ref().is_some_and(|surface| {
            let cells = surface.frame.cells.iter();
            let text = cells.map(|cell| cell.symbol.as_str()).collect::<String>();
            text.contains(&own)
        })
    });
    rig.send(
        cx,
        Command::Input(destination, ClientPaneInputEvent::TextCommit("503".into())),
    );
    loop {
        let (to, bytes) = receipts
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("wire {e}"));
        if bytes == b"503" {
            assert_eq!(to, channel, "{attached:?}");
            break;
        }
    }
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

/// herdr-app #1593: a resize that cannot change anything says why, and the
/// commands are off with that reason while one pane is drawn.
#[gpui::test]
fn issue_1593_a_resize_that_changes_nothing_says_why(cx: &mut TestAppContext) {
    use super::pane_tree::Direction;
    use sheprd_commands::Command as Action;
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("resize-why"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let metrics = |width: f32| ColumnMetrics {
        width,
        height: 960.0,
        cell_width: 8.0,
        cell_height: 16.0,
        focus_only: false,
    };
    rig.column.publish(Some(metrics(1600.0)));
    let tree = rig.saved().tree;
    // The line moves as far as the pane beside it allows, then says so.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.update(cx, |this, _| {
        this.terminal.live.status.contains("can't move further")
    }) {
        assert!(Instant::now() < deadline, "the line never stops");
        rig.send(cx, Command::ResizePane(Direction::Right));
        std::thread::sleep(Duration::from_millis(60));
        rig.until(cx, "a step", |_| true);
    }
    assert_ne!(rig.saved().tree, tree, "the line moved as far as it could");
    let offered = |cx: &mut VisualTestContext, command: Action| {
        view.update(cx, |this, _| {
            let rows = crate::actions::catalog(&this.terminal);
            let row = rows.into_iter().find(|row| row.info.command == command);
            let row = row.unwrap_or_else(|| panic!("{command:?}"));
            (row.available, row.reason.unwrap_or_default())
        })
    };
    assert!(offered(cx, Action::ResizeRight).0);
    assert!(offered(cx, Action::ResizeMode).0);
    view.update(cx, |this, _| {
        this.run_action(Action::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode: {e}"));
    });
    rig.column.publish(Some(metrics(500.0)));
    rig.send(
        cx,
        Command::Resize(Size::new(60, 50).unwrap_or_else(|e| panic!("{e}"))),
    );
    // The last refusal stays on the status line until the user acts.
    rig.until(cx, "one pane", |live| panes(live) == 1);
    let tree = rig.saved().tree;
    rig.send(cx, Command::ResizePane(Direction::Right));
    rig.until(cx, "the reason", |live| {
        live.status.contains("Only one pane is shown")
    });
    assert_eq!(rig.saved().tree, tree);
    for command in [Action::ResizeRight, Action::ResizeUp, Action::ResizeMode] {
        let (available, reason) = offered(cx, command);
        assert!(!available, "{command:?}");
        assert!(reason.contains("Only one pane is shown"), "{reason}");
    }
    // The arrows of Resize mode have nothing to move any more either.
    let resizing = view.update_in(cx, |this, window, cx| {
        let _ = this.render_pane_controls(window, cx);
        this.shell.panes.resize.is_some()
    });
    assert!(!resizing, "the Resize bar stays with no line to move");
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// herdr-app #1589: a command pressed on a pane never runs on another one
/// that took its place, and quick presses in a row still run in order.
#[gpui::test]
fn issue_1589_a_split_never_lands_on_the_pane_that_took_over(cx: &mut TestAppContext) {
    use sheprd_commands::Command as Action;
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("aimed"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let press = |cx: &mut VisualTestContext, action: Action| {
        view.update(cx, |this, _| {
            this.run_action(action)
                .unwrap_or_else(|e| panic!("{action:?}: {e}"));
        });
    };
    for action in [Action::SplitRight, Action::Zoom, Action::ResizeUp] {
        let before = rig.saved();
        let focused = ids(&before)[before.active].to_owned();
        let runs = rig.host.doc().runs().len();
        // The view still shows the pane when the command is pressed.
        rig.send(cx, Command::ClosePane(focused.clone()));
        press(cx, action);
        rig.until(cx, "the refusal", |live| {
            live.status.contains("pane changed")
                && live
                    .snapshot
                    .as_ref()
                    .is_some_and(|shown| shown.panes.len() == before.ids.len() - 1)
        });
        let after = rig.saved();
        assert_eq!(after.ids.len(), before.ids.len() - 1, "{action:?}");
        assert!(!ids(&after).contains(&&*focused));
        assert!(!after.zoomed, "{action:?}");
        assert_eq!(rig.host.doc().runs().len(), runs, "{action:?} ran a shell");
        if after.ids.len() == 3 {
            // Two quick presses: the second is for the pane the first made.
            press(cx, Action::SplitDown);
            press(cx, Action::SplitDown);
            press(cx, Action::PreviousPane);
            press(cx, Action::Zoom);
            rig.until(cx, "both splits", |live| {
                live.status.contains("5 pane(s)") && live.status.contains("Zoomed")
            });
            rig.send(cx, Command::ToggleZoom);
            rig.until(cx, "tiled", |live| panes(live) == 5);
        }
    }
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// herdr-app #1648 with tabs only the iPad has: the whole tab goes beside
/// the pane in use, its rows and columns and its terminals with it.
#[gpui::test]
fn issue_1648_an_ipad_only_tab_moves_beside_the_pane_in_use(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("move-tab"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let receipts = Rig::start(cx, view.clone(), &rig);
    four(cx, &rig);
    let first = view.read_with(cx, |this, _| this.core_tabs().remove(0));
    rig.send(cx, Command::NewTab);
    rig.until(cx, "a tab", |live| live.status.contains("1 pane(s)"));
    let tabs = view.read_with(cx, |this, _| this.core_tabs());
    assert_eq!(tabs.len(), 2);
    // The open tab cannot move beside itself; the menu says so.
    view.update(cx, |this, _| {
        let (command, reason) = this.tab_move(&tabs[1].id);
        assert!(command.is_none() && reason.is_some());
        let (command, reason) = this.tab_move(&first.id);
        assert_eq!(reason, None);
        this.core_command(command.unwrap_or_else(|| panic!("no move")));
    });
    rig.until(cx, "five panes", |live| {
        live.status.contains("5 pane(s)") && panes(live) == 5
    });
    let saved = rig.saved();
    let all = [&tabs[1].panes[..], &first.panes[..]].concat();
    assert_eq!(ids(&saved), all);
    assert_eq!(saved.active, 0, "the pane in use stays in use");
    let tree = saved.tree.unwrap_or_else(|| panic!("tree"));
    assert!(tree.valid());
    assert_eq!(tree.parent_axis(&first.panes[1]), Some(Axis::Column));
    let tabs = view.read_with(cx, |this, _| this.core_tabs());
    assert_eq!(tabs.len(), 1);
    // Every terminal still runs, and none was ended on the way.
    while let Ok((channel, bytes)) = receipts.recv_timeout(Duration::from_millis(100)) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(channel != 0 || !text.contains("terminal.kill"), "{text}");
    }
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// Reports about commands that follow each other at once.
#[path = "pane_worker_tests/quick.rs"]
mod quick;

/// A pane squeezed as far as it goes, with wide characters in it, before any
/// column was measured; then a window one cell wide. The worker lives on.
#[gpui::test]
fn issue_1593_wide_characters_survive_the_narrowest_pane(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let rig = Rig {
        view: view.clone(),
        root: root("squeeze"),
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let _receipts = Rig::start(cx, view.clone(), &rig);
    let size = |cols| Command::Resize(Size::new(cols, 24).unwrap_or_else(|e| panic!("{e}")));
    let print = |cx: &mut VisualTestContext, text: &str| {
        let destination = view.update(cx, |this, _| {
            crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"))
        });
        // The mock echoes what it reads.
        let event = ClientPaneInputEvent::TextCommit(text.into());
        rig.send(cx, Command::Input(destination, event));
        rig.until(cx, "the echo", |live| {
            let surface = live.surface.as_ref();
            surface.is_some_and(|s| s.frame.cells.iter().any(|cell| cell.symbol == "漢"))
        });
    };
    rig.send(cx, size(40));
    rig.until(cx, "first pane", |live| live.status.contains("1 pane(s)"));
    rig.send(cx, Command::SplitInDirection(false));
    rig.until(cx, "two", |live| panes(live) == 2);
    print(cx, "漢字漢字");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.update(cx, |this, _| {
        this.terminal.live.status.contains("can't move further")
    }) {
        assert!(Instant::now() < deadline, "the line never stops");
        rig.send(cx, Command::ResizePane(super::pane_tree::Direction::Right));
        std::thread::sleep(Duration::from_millis(60));
        rig.until(cx, "a step", |_| true);
    }
    view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.clone();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        assert_eq!(surface.panes.len(), 2, "both panes are still drawn");
        let widths = surface.panes.iter().map(|pane| pane.rect.width);
        assert_eq!(widths.min(), Some(2));
    });
    rig.send(cx, Command::ToggleZoom);
    rig.until(cx, "zoomed", |live| live.status.contains("Zoomed"));
    rig.send(cx, size(1));
    rig.until(cx, "the thin window", |live| {
        live.surface.as_ref().is_some_and(|s| s.frame.width == 2)
    });
    rig.send(cx, size(40));
    rig.until(cx, "the wide window", |live| {
        live.surface.as_ref().is_some_and(|s| s.frame.width == 40)
    });
    print(cx, "漢");
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}
