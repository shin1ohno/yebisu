//! A launch after one that crashed or froze opens nothing by itself. Every
//! launch here goes through the files a real one reads and writes.
use super::*;
use crate::launch_restore::guard::SETTLED;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The state directory, and how often a host was asked for its servers.
struct Root(PathBuf, Arc<AtomicUsize>);

impl Root {
    /// A state directory whose record shows `pro-dev`'s `default` space.
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("yebisu-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let record = Record {
            selected: Some(herdr2(TWO, HERDR2_SESSION)),
            others: vec![herdr1(ONE)],
        };
        store::save(&root, &record).unwrap_or_else(|e| panic!("save: {e}"));
        Self(root, Arc::default())
    }

    fn marked(&self) -> bool {
        self.0.join("yebisu-launch-unfinished").exists()
    }

    /// The writer is a thread of its own.
    #[track_caller]
    fn wait_marked(&self, marked: bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.marked() != marked {
            assert!(Instant::now() < deadline, "the mark is not {marked}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Starts the app over `root`. An app that is dropped without a phase ends as a crash does.
fn start<'a>(
    root: &Root,
    cx: &'a mut TestAppContext,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = smoke(cx);
    view.update(cx, |this, cx| {
        launch(this, None, true, never_called());
        let asked = root.1.clone();
        this.launch.running_probe = Some(Arc::new(move |_| {
            asked.fetch_add(1, Ordering::Relaxed);
            Ok(BTreeSet::new())
        }));
        this.board.hidden.insert(ONE.into(), herdr1_peer());
        this.launch_from(root.0.clone(), cx);
        this.launch.writer = store::Writer::start(root.0.clone()).ok();
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| this.poll_terminal(cx));
    cx.run_until_parked();
    (view, cx)
}

fn dialed(this: &Smoke) -> bool {
    let hidden = this.board.hidden.get(ONE);
    this.terminal.core.is_some() || hidden.is_some_and(|view| view.test_client.is_none())
}

#[gpui::test]
fn issue_1683_a_launch_after_a_crash_waits_for_one_tap(cx: &mut TestAppContext) {
    let root = Root::new("crash");
    {
        let (view, cx) = start(&root, cx);
        // Nothing went wrong before: the record opens as it always did.
        view.read_with(cx, |this, _| assert!(dialed(this)));
        root.wait_marked(true);
    }
    assert_eq!(root.1.swap(0, Ordering::Relaxed), 1);
    let (view, cx) = start(&root, cx);
    view.update(cx, |this, cx| {
        assert!(!dialed(this), "the content that crashed is opened again");
        assert_eq!(root.1.swap(0, Ordering::Relaxed), 0, "a host was asked");
        assert!(this.terminal.open && this.terminal.core_mode);
        assert_eq!(this.terminal.reconnect.target, TWO);
        assert_eq!(this.terminal.live.status, UNFINISHED);
        assert!(
            this.terminal_empty_state()
                .is_some_and(|empty| empty.reconnect)
        );
        // Hosts opens over it, so the host can be deleted.
        assert!(this.open_hosts(cx) && this.shell.hosts_sheet.visible());
        this.hosts_close(cx);
        // A return from Background is no tap. (Only the test put a view for
        // the hidden host there.)
        this.board.hidden.clear();
        this.lifecycle(AppLifecyclePhase::Background, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        this.poll_terminal(cx);
        assert!(!dialed(this), "a return opened it");
        this.terminal.core_test_backend = Some(core_peer().0);
        this.reconnect_from_chrome(cx);
        assert!(this.terminal.core.is_some(), "the tap dials");
        assert!(this.terminal.core_test_backend.is_none(), "once");
    });
}

#[gpui::test]
fn issue_2123_launches_that_never_settle_stay_closed_until_one_does(cx: &mut TestAppContext) {
    let root = Root::new("freeze");
    drop(start(&root, cx));
    drop(start(&root, cx));
    {
        let (view, cx) = start(&root, cx);
        let now = Instant::now();
        view.update(cx, |this, cx| {
            assert!(!dialed(this));
            assert!(this.terminal.live.status.ends_with("tap Reconnect"));
            // Nothing was opened, so nothing shows that it can be.
            this.poll_launch_restore_at(now, cx);
            this.poll_launch_restore_at(now + SETTLED * 2, cx);
            this.terminal.core_test_backend = Some(core_peer().0);
            this.reconnect_from_chrome(cx);
        });
        assert!(root.marked());
        wait_until(&view, cx, "the first frame", |this| {
            this.terminal.live.connected
        });
        let now = now + SETTLED * 3;
        view.update(cx, |this, cx| {
            this.poll_launch_restore_at(now, cx);
            this.poll_launch_restore_at(now + SETTLED - Duration::from_secs(1), cx);
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(root.marked(), "settled before its time");
        view.update(cx, |this, cx| {
            this.poll_launch_restore_at(now + SETTLED, cx);
        });
        root.wait_marked(false);
    }
    let (view, cx) = start(&root, cx);
    view.read_with(cx, |this, _| assert!(dialed(this), "still closed"));
}

/// iPadOS ends an app that was left without a word, so each of these is the
/// last the app hears. The app switcher makes the scene inactive before the
/// swipe; closing the window disconnects it.
#[gpui::test]
fn issue_1683_a_quick_close_costs_no_tap(cx: &mut TestAppContext) {
    use AppLifecyclePhase::{Active, Background, Disconnected, Inactive};
    for (index, phases) in [
        &[Inactive][..],
        &[Inactive, Background],
        &[Inactive, Background, Disconnected],
        &[Disconnected],
        // Back, and away again.
        &[Inactive, Background, Active, Inactive],
    ]
    .into_iter()
    .enumerate()
    {
        // After a launch that went well, and after one that crashed.
        for crashed in [false, true] {
            let root = Root::new(&format!("quick-{index}-{crashed}"));
            if crashed {
                drop(start(&root, cx));
                root.wait_marked(true);
            }
            {
                let (view, cx) = start(&root, cx);
                view.read_with(cx, |this, _| assert_eq!(dialed(this), !crashed));
                for phase in phases {
                    view.update(cx, |this, cx| this.lifecycle(*phase, cx));
                }
                root.wait_marked(false);
            }
            let (view, cx) = start(&root, cx);
            view.read_with(cx, |this, _| {
                assert!(dialed(this), "{phases:?} after a crash: {crashed}");
            });
        }
    }
}

static HELD: AtomicUsize = AtomicUsize::new(0);

struct Held;

impl Drop for Held {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Ordering::SeqCst);
    }
}

fn granted() -> Option<store::Hold> {
    HELD.fetch_add(1, Ordering::SeqCst);
    Some(Box::new(Held))
}

/// A suspended app writes nothing more: background time is held from the
/// moment it is left until the mark is off the disk.
#[gpui::test]
fn issue_1683_the_app_is_not_suspended_before_its_mark_is_gone(cx: &mut TestAppContext) {
    let root = Root::new("pending");
    // Left before the record is read, then while the writer is busy.
    let (view, cx) = smoke(cx);
    view.update(cx, |this, cx| {
        launch(this, None, true, never_called());
        this.launch.background = Some(granted);
        this.launch_from(root.0.clone(), cx);
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
    });
    assert_eq!(HELD.load(Ordering::SeqCst), 1, "suspended while it loads");
    cx.run_until_parked();
    let released = |count: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while HELD.load(Ordering::SeqCst) != count {
            assert!(Instant::now() < deadline, "not {count} held");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    released(0);
    assert!(!root.marked(), "marked after it was left");
    view.update(cx, |this, cx| this.lifecycle(AppLifecyclePhase::Active, cx));
    root.wait_marked(true);
    let resume = view.update(cx, |this, cx| {
        let writer = this.launch.writer.as_ref();
        let resume = writer.unwrap_or_else(|| panic!("no writer")).pause();
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        this.lifecycle(AppLifecyclePhase::Background, cx);
        resume
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(root.marked());
    assert_eq!(HELD.load(Ordering::SeqCst), 1, "suspended with its mark");
    drop(resume);
    released(0);
    assert!(!root.marked(), "background time ended before the mark did");
}

/// Command-Q on a Mac, or iPadOS ending an app that still runs: the app hears
/// that it quits and no phase.
#[gpui::test]
fn issue_1683_a_quit_is_no_crash(cx: &mut TestAppContext) {
    let root = Root::new("quit");
    // The view stays: the app quits with its window open.
    let _view = start(&root, cx).0;
    root.wait_marked(true);
    // Through the test's own context: the quit frees the window's.
    cx.quit();
    assert!(!root.marked(), "the process ends when the quit returns");
}

#[gpui::test]
fn issue_1683_leaving_the_app_is_no_crash(cx: &mut TestAppContext) {
    let root = Root::new("left");
    {
        let (view, cx) = start(&root, cx);
        let phase = |phase, cx: &mut VisualTestContext| {
            view.update(cx, |this, cx| this.lifecycle(phase, cx));
        };
        phase(AppLifecyclePhase::Inactive, cx);
        root.wait_marked(false);
        // Back before it settled: the watch goes on.
        phase(AppLifecyclePhase::Active, cx);
        root.wait_marked(true);
        phase(AppLifecyclePhase::Inactive, cx);
        phase(AppLifecyclePhase::Background, cx);
        root.wait_marked(false);
    }
    let (view, cx) = start(&root, cx);
    view.read_with(cx, |this, _| assert!(dialed(this), "a normal end"));
}

/// The demo works after a crash too, and says nothing about the saved
/// terminal: that one still waits for its tap.
#[gpui::test]
fn issue_1683_the_demo_does_not_open_what_crashed(cx: &mut TestAppContext) {
    let root = Root::new("demo");
    drop(start(&root, cx));
    let (view, cx) = start(&root, cx);
    view.update_in(cx, |this, window, cx| {
        // Only the test put a view for the hidden host there.
        this.board.hidden.clear();
        this.start_demo(window, cx);
    });
    let connected = |this: &Smoke| this.terminal.live.connected;
    wait_until(&view, cx, "the demo", connected);
    let now = Instant::now();
    view.update(cx, |this, cx| {
        this.poll_launch_restore_at(now, cx);
        this.poll_launch_restore_at(now + SETTLED, cx);
        assert!(this.launch.guard.holds(), "the demo ended the wait");
        this.lifecycle(AppLifecyclePhase::Disconnected, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        assert!(this.launch.guard.holds());
    });
    wait_until(&view, cx, "the demo again", connected);
    view.update_in(cx, |this, window, cx| {
        this.leave_demo(window, cx);
        assert!(!dialed(this), "leaving the demo opened it");
    });
}
