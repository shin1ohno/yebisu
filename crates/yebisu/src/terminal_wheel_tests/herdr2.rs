//! T10: Herdr 2. The core worker writes the wheel to the terminal of the
//! pane under the finger, focused or not, and never to an ended pane. The
//! mock core echoes input, so typing the mouse-reporting mode makes each
//! pane's emulator report the wheel as bytes on that pane's channel.
use super::*;
use crate::core::Command;

pub(super) const REPORT_MOUSE: &str = "\x1b[?1000h\x1b[?1006h";

pub(super) type CoreWire = mpsc::Receiver<(u32, Vec<u8>)>;
pub(super) type Writes = Vec<(u32, Vec<u8>)>;

pub(super) fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "core state: {} {:?} {:?}",
            view.read_with(cx, |this, _| this.terminal.live.status.clone()),
            view.read_with(cx, |this, _| this.core_tabs()),
            view.read_with(cx, |this, _| panes(this))
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn panes(this: &Smoke) -> Vec<String> {
    this.terminal
        .live
        .surface
        .as_ref()
        .map(|surface| surface.panes.iter().map(|p| p.pane_id.clone()).collect())
        .unwrap_or_default()
}

fn focused(this: &Smoke) -> Option<String> {
    this.terminal
        .live
        .snapshot
        .as_ref()?
        .focused_pane_id
        .clone()
}

fn command(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) {
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core session"))
            .send(command)
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
}

/// Types `text` into the focused pane. Returns that pane's channel and
/// every terminal write up to and including the typed text.
pub(super) fn typed(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &CoreWire,
    text: &str,
) -> (u32, Writes) {
    let destination = view.update(cx, |this, _| {
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"))
    });
    command(
        view,
        cx,
        Command::Input(destination, ClientPaneInputEvent::TextCommit(text.into())),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        if let Ok((channel, bytes)) = wire.recv_timeout(Duration::from_millis(5)) {
            let found = bytes == text.as_bytes();
            seen.push((channel, bytes));
            if found {
                return (channel, seen);
            }
        }
        assert!(Instant::now() < deadline, "{text:?} not written: {seen:?}");
    }
}

fn index(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str) -> usize {
    view.read_with(cx, |this, _| {
        panes(this)
            .iter()
            .position(|id| id == pane)
            .unwrap_or_else(|| panic!("pane {pane}"))
    })
}

fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str) {
    let index = index(view, cx, pane);
    command(view, cx, Command::Focus(index));
    pump(view, cx, |this| {
        focused(this).as_deref() == Some(pane) && this.terminal.input.ready
    });
}

/// The SGR wheel-up reports written on `channel`.
fn reports(writes: &Writes, channel: u32) -> usize {
    writes
        .iter()
        .filter(|(written, _)| *written == channel)
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).matches("\x1b[<64;").count())
        .sum()
}

fn wheel(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str, rows: f32) {
    let row = cell_height(view, cx);
    let at = over(view, cx, pane);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: pixels(0., rows * row),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: ScrollSource::Touch,
    });
}

/// A Herdr 2 session on the mock core. Each test names its own host: a
/// host's column measurements are shared between windows.
pub(super) fn start(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) -> CoreWire {
    let (backend, wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(view, cx, |this| this.terminal.live.connected);
    wire
}

/// A swipe over a Herdr 2 pane reaches its terminal through the worker.
#[gpui::test]
fn a_swipe_over_a_herdr2_pane_reaches_its_terminal(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-137-core-swipe");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let (channel, _) = typed(&view, cx, &wire, REPORT_MOUSE);
    typed(&view, cx, &wire, "settled");
    wheel(&view, cx, &pane, 2.);
    let (_, writes) = typed(&view, cx, &wire, "after-wheel");
    assert_eq!(reports(&writes, channel), 2, "{writes:?}");
}

fn wheel_up(lines: u16) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Mouse {
        kind: ClientMouseKind::ScrollUp,
        position: ClientMousePosition::Cell { column: 1, row: 1 },
        geometry: None,
        modifiers: 0,
        lines,
    }
}

/// In a split, the worker writes the wheel to the named pane's terminal,
/// not the focused one, and to no pane that left the layout. Not rendered:
/// a drawn root would queue its own resize into the split's batch
/// (core/regression_tests.rs).
#[gpui::test]
fn the_core_writes_the_wheel_to_the_named_pane_in_a_split(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let wire = start(&view, cx, "issue-137-core-split");
    command(&view, cx, Command::Split);
    pump(&view, cx, |this| panes(this).len() == 2);
    let ids = view.read_with(cx, |this, _| panes(this));
    let second = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let (second_channel, _) = typed(&view, cx, &wire, REPORT_MOUSE);
    let stale = view.update(cx, |this, _| {
        crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"))
    });
    focus(&view, cx, &ids[0]);
    let (first_channel, _) = typed(&view, cx, &wire, REPORT_MOUSE);
    assert_ne!(first_channel, second_channel);
    typed(&view, cx, &wire, "settled");
    let wheel = |view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str| {
        let destination = view.update(cx, |this, _| {
            crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"))
        });
        command(
            view,
            cx,
            Command::Wheel {
                destination,
                pane: pane.into(),
                event: wheel_up(3),
            },
        );
    };
    wheel(&view, cx, &second);
    let (_, writes) = typed(&view, cx, &wire, "after-wheel");
    assert_eq!(reports(&writes, second_channel), 3, "{writes:?}");
    assert_eq!(reports(&writes, first_channel), 0, "{writes:?}");
    // Aimed at a layout that has changed since: nothing is written.
    command(
        &view,
        cx,
        Command::Wheel {
            destination: stale,
            pane: second.clone(),
            event: wheel_up(3),
        },
    );
    let (_, writes) = typed(&view, cx, &wire, "after-stale");
    assert_eq!(reports(&writes, second_channel), 0, "{writes:?}");

    // The second pane's program ends; its pane closes and gets nothing.
    focus(&view, cx, &second);
    typed(&view, cx, &wire, "exit\r");
    pump(&view, cx, |this| panes(this).len() == 1);
    wheel(&view, cx, &second);
    let (_, writes) = typed(&view, cx, &wire, "after-exit");
    assert!(
        writes.iter().all(|(channel, _)| *channel != second_channel),
        "{writes:?}"
    );
    view.read_with(cx, |this, _| {
        assert!(
            this.terminal.live.connected,
            "{}",
            this.terminal.live.status
        );
    });
}

/// Where the only pane is in its history, as published.
fn offset(this: &Smoke) -> Option<u64> {
    this.terminal
        .live
        .surface
        .as_ref()?
        .panes
        .first()?
        .scroll
        .map(|scroll| scroll.offset_from_bottom)
}

/// The lines the only pane holds, its history and its screen.
fn lines(this: &Smoke) -> Option<u64> {
    let surface = this.terminal.live.surface.as_ref()?;
    let scroll = surface.panes.first()?.scroll?;
    Some(scroll.max_offset_from_bottom + scroll.viewport_rows)
}

/// T33 (issue #137 PR 6): a Herdr 2 pane scrolled back shows Jump to
/// bottom; the tap and starting a composition return it to the bottom, and
/// nothing goes to a program that reads the mouse.
#[gpui::test]
fn herdr2_returns_to_the_bottom_unless_the_program_reads_the_mouse(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-137-core-bottom");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    // History: the mock core echoes what is typed.
    typed(&view, cx, &wire, &"history\r\n".repeat(80));
    // All of it, at the bottom: rows that arrive after the wheel would move
    // the offset of a scrolled-back pane.
    pump(&view, cx, |this| {
        offset(this) == Some(0) && lines(this).is_some_and(|lines| lines > 80)
    });
    let back = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        wheel(view, cx, &pane, 10.);
        pump(view, cx, |this| offset(this) == Some(10));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    back(&view, cx);
    let Some(at) = cx.debug_bounds("terminal-jump-bottom-0") else {
        panic!("Jump to bottom on a scrolled-back Herdr 2 pane");
    };
    cx.simulate_click(at.center(), Modifiers::none());
    pump(&view, cx, |this| offset(this) == Some(0));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("terminal-jump-bottom-0").is_none(),
        "gone at the bottom"
    );
    // Starting a composition returns it too (owner decision 6).
    back(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            gpui::EntityInputHandler::replace_and_mark_text_in_range(
                this, None, "k", None, window, cx,
            );
        })
    });
    pump(&view, cx, |this| offset(this) == Some(0));
    // A program that reads the mouse would read the wheel as reports.
    view.update(cx, |this, _| {
        this.terminal.input.composition = Default::default();
    });
    back(&view, cx);
    let returned = view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.panes[0].mouse_reporting = true;
        this.terminal.live.surface = Some(Arc::new(surface));
        this.scroll_to_bottom(&pane)
    });
    assert!(!returned, "no wheel for a program reading the mouse");
    let (_, writes) = typed(&view, cx, &wire, "after-guard");
    assert!(
        writes
            .iter()
            .all(|(_, bytes)| !String::from_utf8_lossy(bytes).contains("\x1b[<")),
        "{writes:?}"
    );
}

fn notch(cx: &mut VisualTestContext, at: Point<Pixels>, turns: f32) {
    let lines = f32::from(crate::upstream::wheel::PLATFORM_NOTCH_LINES) * turns;
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., lines)),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
}

/// herdr-app #1381: one notch of a mouse wheel over a remote pane hung the
/// app. A notch is three lines there and back, and three reports for a
/// program that reads the mouse, with nothing after them.
#[gpui::test]
fn issue_1381_one_wheel_notch_moves_a_herdr2_pane_three_lines(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-1381-notch");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let (channel, _) = typed(&view, cx, &wire, &"history\r\n".repeat(90));
    pump(&view, cx, |this| {
        offset(this) == Some(0) && lines(this).is_some_and(|lines| lines > 90)
    });
    let at = over(&view, cx, &pane);
    for (turn, rows) in [(1., 3), (-1., 0)] {
        notch(cx, at, turn);
        pump(&view, cx, |this| offset(this) == Some(rows));
        // And it rests there.
        let rested = Instant::now() + Duration::from_millis(100);
        while Instant::now() < rested {
            pump(&view, cx, |_| true);
            assert_eq!(view.read_with(cx, |this, _| offset(this)), Some(rows));
        }
    }
    typed(&view, cx, &wire, REPORT_MOUSE);
    pump(&view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| surface.panes[0].mouse_reporting)
    });
    typed(&view, cx, &wire, "settled");
    notch(cx, at, 1.);
    let (_, writes) = typed(&view, cx, &wire, "after-notch");
    assert_eq!(reports(&writes, channel), 3, "{writes:?}");
    let others = writes
        .iter()
        .map(|(_, bytes)| String::from_utf8_lossy(bytes))
        .flat_map(|text| {
            let parts = text.split_inclusive('M').map(str::to_owned);
            parts.collect::<Vec<_>>()
        })
        .filter(|part| !part.starts_with("\x1b[<64;"))
        .collect::<Vec<_>>();
    assert_eq!(others, ["after-notch"], "{writes:?}");
}

/// herdr-app #1457 on Herdr 2: the click is written as the reports the
/// program asked for.
#[gpui::test]
fn issue_1457_a_click_is_reported_to_a_herdr2_program(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-1457-core-click");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let (channel, _) = typed(&view, cx, &wire, REPORT_MOUSE);
    pump(&view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| surface.panes[0].mouse_reporting)
    });
    typed(&view, cx, &wire, "settled");
    let at = over(&view, cx, &pane);
    cx.simulate_click(at, Modifiers::none());
    let (_, writes) = typed(&view, cx, &wire, "after-click");
    let sent = writes
        .iter()
        .filter(|(written, _)| *written == channel)
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        .collect::<String>();
    assert_eq!(sent, "\x1b[<0;11;6M\x1b[<0;11;6mafter-click");
}

/// Moves a pointer with no button down over 100 cells of `pane`.
fn hover(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    pane: &str,
    before: impl Fn(&mut VisualTestContext),
) {
    let start = over(view, cx, pane);
    let (width, height) = view.read_with(cx, |this, _| {
        let geometry = this.terminal.geometry;
        (geometry.cell_width, geometry.cell_height)
    });
    for step in 0..100 {
        let (column, row) = (step % 20, step / 20);
        let by = point(px(column as f32 * width), px(row as f32 * height));
        before(cx);
        cx.simulate_mouse_move(start + by, None, Modifiers::none());
    }
    cx.run_until_parked();
}

/// herdr-app #1582: moving the pointer over a pane whose program tracks the
/// mouse took the terminal's size from another window. Here a hover sends
/// the host nothing at all.
#[gpui::test]
fn issue_1582_a_hover_sends_a_herdr2_pane_nothing(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let host = crate::core_mock::Host::default();
    let (backend, wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("issue-1582-hover");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    typed(&view, cx, &wire, "\x1b[?1003h\x1b[?1006h");
    pump(&view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| surface.panes[0].mouse_reporting)
    });
    typed(&view, cx, &wire, "settled");
    host.sizes().clear();
    hover(&view, cx, &pane, |_| {});
    let (_, writes) = typed(&view, cx, &wire, "after-hover");
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(host.sizes().sent(&pane), [], "no attach and no resize");
}

/// The same on Herdr 1, whose server encodes the reports.
#[gpui::test]
fn issue_1582_a_hover_sends_a_herdr1_pane_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    messages(&view, cx, &wire);
    // `ready` lets input through, and has the paint send the same size again.
    hover(&view, cx, FOCUSED, |cx| ready(&view, cx));
    let mut sent = messages(&view, cx, &wire);
    sent.retain(|message| !matches!(message, ClientMessage::ClientShellResize { .. }));
    assert!(sent.is_empty(), "{sent:?}");
}

#[path = "herdr2_click.rs"]
mod click;
/// herdr-app #277 on Herdr 2, whose emulator holds the history: the thumb
/// dragged to the top shows its oldest row, and dragged back its newest.
#[gpui::test]
fn issue_277_the_scroll_thumb_drags_a_herdr2_pane(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-277-thumb");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    typed(&view, cx, &wire, &"history\r\n".repeat(150));
    pump(&view, cx, |this| {
        offset(this) == Some(0) && lines(this).is_some_and(|lines| lines > 150)
    });
    let most = |this: &Smoke| {
        let surface = this.terminal.live.surface.as_ref()?;
        Some(surface.panes.first()?.scroll?.max_offset_from_bottom)
    };
    let (top, bottom) = thumb::track(&view, cx, &pane);
    thumb::drag(&view, cx, bottom, top);
    pump(&view, cx, |this| {
        offset(this).is_some() && offset(this) == most(this)
    });
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_none()));
    thumb::drag(&view, cx, top, bottom);
    pump(&view, cx, |this| offset(this) == Some(0));
    let (_, writes) = typed(&view, cx, &wire, "after-thumb");
    assert_eq!(writes.len(), 1, "nothing for the program: {writes:?}");
}

/// herdr-app #160 on Herdr 2: a page up and down the emulator's own history,
/// with nothing written for the program; on the alternate screen, which has
/// no history, and for one that reads the mouse, the key is written.
#[gpui::test]
fn issue_160_page_keys_scroll_a_herdr2_pane(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-160-pages");
    pump(&view, cx, |this| this.terminal.input.ready);
    view.update(cx, |this, _| this.feel.page_keys_scroll = true);
    typed(&view, cx, &wire, &"history\r\n".repeat(150));
    pump(&view, cx, |this| {
        offset(this) == Some(0) && lines(this).is_some_and(|lines| lines > 150)
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
        })
    });
    let rows = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface
            .and_then(|surface| surface.panes.first()?.scroll)
            .map(|scroll| scroll.viewport_rows)
    });
    cx.simulate_keystrokes("pageup");
    pump(&view, cx, |this| offset(this) == rows);
    cx.simulate_keystrokes("pagedown");
    pump(&view, cx, |this| offset(this) == Some(0));
    let (_, writes) = typed(&view, cx, &wire, "after-pages");
    assert_eq!(writes.len(), 1, "nothing for the program: {writes:?}");
    for (on, off) in [("\x1b[?1049h", "\x1b[?1049l"), (REPORT_MOUSE, "")] {
        typed(&view, cx, &wire, on);
        pump(&view, cx, |this| {
            let surface = this.terminal.live.surface.as_ref();
            surface
                .and_then(|surface| surface.panes.first())
                .is_some_and(|pane| {
                    pane.mouse_reporting
                        || pane.scroll.is_none_or(|s| s.max_offset_from_bottom == 0)
                })
        });
        cx.simulate_keystrokes("pageup");
        let (_, writes) = typed(&view, cx, &wire, "after-key");
        assert_eq!(writes[0].1, b"\x1b[5~", "{on:?}: {writes:?}");
        view.read_with(cx, |this, _| {
            assert_eq!(offset(this).unwrap_or_default(), 0, "{on:?}")
        });
        if !off.is_empty() {
            typed(&view, cx, &wire, off);
        }
    }
}

/// herdr-app #659, #2070: a pager or an editor draws on the alternate screen,
/// which has no history. The swipe reaches it as arrow keys, one a row.
#[gpui::test]
fn issue_659_a_swipe_over_a_herdr2_pager_sends_it_arrow_keys(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = start(&view, cx, "issue-659-pager");
    pump(&view, cx, |this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        focused(this).unwrap_or_else(|| panic!("focus"))
    });
    let (channel, _) = typed(&view, cx, &wire, "\x1b[?1049h");
    typed(&view, cx, &wire, "settled");
    for (rows, arrow) in [(3., "\x1b[A"), (-2., "\x1b[B")] {
        wheel(&view, cx, &pane, rows);
        let (_, writes) = typed(&view, cx, &wire, "after-wheel");
        let sent = writes
            .iter()
            .filter(|(written, _)| *written == channel)
            .map(|(_, bytes)| String::from_utf8_lossy(bytes))
            .collect::<String>();
        let arrows = arrow.repeat(rows.abs() as usize);
        assert_eq!(sent, format!("{arrows}after-wheel"), "{writes:?}");
    }
}
