//! What reads a Herdr 2 terminal beyond the screen, against a real core: Find,
//! Select All and copy mode; and the core's own id, by which the groups of
//! spaces know a session again. Opt in as in `live_core_tests.rs`.
use super::{
    live_core_tests::{Sandbox, command, seen, type_text},
    observer::Observer,
};
use crate::find::rows::text;
use crate::{
    app::Smoke,
    find::core_find::tests::{marked, reads, settle, shown, type_query},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_backend::{
    ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, Size, Terminal as _,
};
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

/// Every row of `terminal`, history first, as a pane that only watches it
/// draws them.
fn watched(backend: &sheprd_core_client::CoreBackend, size: Size) -> Vec<String> {
    let mut observer =
        Observer::attach(backend, "t1", size, 10_000).unwrap_or_else(|e| panic!("observe: {e}"));
    let mut screen = crate::core::screen::Screen::default();
    let mut rows: Vec<String> = Vec::new();
    let mut turn = |observer: &mut Observer, up: u16| {
        let event = ClientPaneInputEvent::Mouse {
            kind: ClientMouseKind::ScrollUp,
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines: up,
        };
        if up > 0 {
            observer.input(&event).unwrap_or_else(|e| panic!("{e}"));
        }
        for _ in 0..20 {
            let updates = observer.next(Duration::from_millis(20));
            for update in updates.unwrap_or_else(|e| panic!("{e}")) {
                screen.apply(update);
            }
        }
        let frame = screen.frame.clone().unwrap_or_else(|| panic!("no frame"));
        let lines = frame.cells.chunks(usize::from(frame.width));
        let scroll = screen.scroll.unwrap_or_else(|| panic!("no scroll"));
        (lines.map(text).collect::<Vec<_>>(), scroll)
    };
    let (mut page, mut scroll) = turn(&mut observer, 0);
    loop {
        // The rows of this page that are above those already read.
        let above = scroll.offset + usize::from(scroll.rows) - rows.len();
        rows.splice(0..0, page.into_iter().take(above));
        if scroll.offset == scroll.history {
            return rows;
        }
        (page, scroll) = turn(&mut observer, scroll.rows);
    }
}

/// What an attach to a terminal with a history draws: a watched pane has the
/// terminal's rows and no other; one typed in has two empty ones
/// while pictures are off.
#[gpui::test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn live_core_an_attach_draws_the_terminals_rows(cx: &mut TestAppContext) {
    let mut sandbox = Sandbox::start();
    let (view, cx) = opened(cx, &mut sandbox);
    type_text(&view, cx, "clear; seq 1000 1300\r");
    until(&view, cx, "the last line", |this| {
        shown(this).contains("1300")
    });
    settle(&view, cx);
    let pane = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        let pane = view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref();
            surface.map(|surface| surface.panes[0].clone())
        });
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let scroll = pane.scroll.unwrap_or_else(|| panic!("no scroll"));
        let rect = pane.inner_rect;
        let rows = scroll.max_offset_from_bottom + u64::from(rect.height);
        (
            rows,
            Size::new(rect.width, rect.height).unwrap_or_else(|e| panic!("{e}")),
        )
    };
    let (before, size) = pane(&view, cx);
    let bridge = sandbox.bridge();
    for guess in [size, Size::new(60, 20).unwrap_or(size)] {
        let rows = watched(&bridge, guess);
        let numbers: Vec<String> = (1000..=1300).map(|n| n.to_string()).collect();
        assert_eq!(rows[..301], numbers, "{guess:?}");
    }
    // Without pictures the pinned client crate reads a pane this iPad types in
    // (sheprd-core-client, backend/terminal.rs, `CoreTerminal::next`), and
    // feeds the paint as it comes. Once it leaves the two rows out, so must
    // `OWN_ROWS` in `read_all.rs` go.
    for (pictures, more) in [(true, 0), (false, 2)] {
        view.update(cx, |this, _| {
            this.shell.single_pane.pictures().set(pictures);
        });
        sandbox.cut();
        join(&view, cx, &mut sandbox);
        command(&view, cx, crate::core::Command::FocusAddress("t1".into()));
        until(&view, cx, "the history again", |this| {
            shown(this).contains("1300")
        });
        settle(&view, cx);
        let (after, _) = pane(&view, cx);
        assert_eq!(after, before + more, "pictures {pictures}");
    }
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
