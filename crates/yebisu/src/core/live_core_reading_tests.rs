//! What reads a Herdr 2 terminal beyond the screen, against a real core: Find,
//! Select All and copy mode; and the core's own id, by which the groups of
//! spaces know a session again. Opt in as in `live_core_tests.rs`.
use super::live_core_tests::{Sandbox, seen, type_text};
use crate::{
    app::Smoke,
    find::core_find::tests::{marked, reads, settle, shown, type_query},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

#[track_caller]
fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !view.read_with(cx, |this, _| done(this)) {
        assert!(Instant::now() < limit, "{what}: {}", seen(view, cx));
        cx.executor().advance_clock(Duration::from_millis(60));
        settle(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn join(view: &Entity<Smoke>, cx: &mut VisualTestContext, sandbox: &mut Sandbox) {
    let backend = sandbox.bridge();
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    until(view, cx, "the first pane", |this| {
        this.terminal.live.connected && shown(this).contains(['$', '#'])
    });
}

fn opened<'a>(
    cx: &'a mut TestAppContext,
    sandbox: &mut Sandbox,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(800.)));
    join(&view, cx, sandbox);
    (view, cx)
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    let item = cx.update(|_, cx| cx.read_from_clipboard());
    item.and_then(|item| item.text()).unwrap_or_default()
}

#[gpui::test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn live_core_find_select_all_and_copy_mode_reach_the_history(cx: &mut TestAppContext) {
    let mut sandbox = Sandbox::start();
    let (view, cx) = opened(cx, &mut sandbox);
    type_text(
        &view,
        cx,
        "clear; for i in $(seq 1000 1300); do echo n$i 日本; done\r",
    );
    until(&view, cx, "the last line", |this| {
        shown(this).contains("n1300")
    });
    settle(&view, cx);
    let bottom = view.read_with(cx, |this, _| shown(this));
    assert!(!bottom.contains("n1007 "), "no history: {bottom}");

    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
    type_query(&view, cx, "n1007");
    until(&view, cx, "the match", |this| {
        reads(this, "1 / 1") && marked(this).as_deref() == Some("n1007 日本")
    });
    cx.simulate_keystrokes("escape");
    until(&view, cx, "Find closed", |this| this.find.is_none());

    let wanted: Vec<_> = (1000..=1300).map(|n| format!("n{n} 日本")).collect();
    let numbered = |text: &str| -> Vec<String> {
        // Empty rows count: the core's replay has two of its own.
        let lines = text.lines().map(str::trim_end);
        lines
            .filter(|line| !line.starts_with('#'))
            .map(str::to_owned)
            .collect()
    };
    let copies = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.handoff.clipboard_writes)
    };
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
    // UIKit says so on the iPad once it took the search field's keyboard back.
    view.update(cx, |this, _| this.find_handoff.paused = false);
    let typing = |this: &Smoke| this.handoff.stamp.is_some();
    until(&view, cx, "the terminal has the keys", typing);
    let before = copies(&view, cx);
    cx.simulate_keystrokes("cmd-a");
    assert!(view.read_with(cx, |this, _| this.handoff.long.is_some()));
    cx.simulate_keystrokes("cmd-c");
    until(&view, cx, "everything", |this| {
        this.handoff.clipboard_writes > before
    });
    assert_eq!(numbered(&clipboard(cx)), wanted);

    let place = view.read_with(cx, |this, _| shown(this));
    // A jump over rows that were never drawn, then a few that are.
    for (keys, lines) in [
        ("g v shift-g k $ y", &wanted[..]),
        ("g g v j j $ y", &wanted[..3]),
    ] {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.cancel_selection(window, cx);
            });
        });
        settle(&view, cx);
        let before = copies(&view, cx);
        let started = view.update(cx, |this, _| this.run_action(Command::CopyMode));
        assert!(started.is_ok(), "{started:?}");
        cx.simulate_keystrokes(keys);
        until(&view, cx, keys, |this| {
            this.handoff.clipboard_writes > before
        });
        let got = clipboard(cx);
        assert_eq!(numbered(&got), lines, "{keys}");
    }
    // The pane is back where Find had left it.
    until(&view, cx, "back at the match", |this| shown(this) == place);
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

/// The id a session's core has over a new connection, and another core's.
#[gpui::test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn live_core_keeps_its_id_until_its_session_is_another_one(cx: &mut TestAppContext) {
    let mut sandbox = Sandbox::start();
    let (view, cx) = opened(cx, &mut sandbox);
    let id = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("no core"));
            core.core_id()
        })
    };
    let known = |this: &Smoke| {
        let core = this.terminal.core.as_ref();
        core.is_some_and(|core| core.core_id().is_some())
    };
    until(&view, cx, "the first id", known);
    let first = id(&view, cx);
    assert!(first.as_ref().is_some_and(|id| !id.is_empty()), "{first:?}");
    sandbox.cut();
    join(&view, cx, &mut sandbox);
    until(&view, cx, "the id again", known);
    assert_eq!(id(&view, cx), first, "a new connection");
    // The core keeps it with the session's state, so a restarted host still
    // has its groups; a session made anew under the name is another one.
    sandbox.cut();
    sandbox.restart(false);
    join(&view, cx, &mut sandbox);
    until(&view, cx, "the id after a restart", known);
    assert_eq!(id(&view, cx), first, "the core restarted");
    sandbox.cut();
    sandbox.restart(true);
    join(&view, cx, &mut sandbox);
    until(&view, cx, "the other id", known);
    assert_ne!(id(&view, cx), first, "another session of the same name");
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}
