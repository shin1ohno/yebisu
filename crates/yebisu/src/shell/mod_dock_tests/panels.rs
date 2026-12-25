//! Which mod the region shows is the person's: from the Mods list, the tab
//! row and the palette, beside the terminal or over it.
use super::*;
use crate::mod_view::{Error, ModKey, Scene};
use sheprd_client::protocol::ClientPaneInputEvent;

pub(super) fn named(name: &str, fixture: Fixture) -> crate::mod_view::Result<Scene> {
    fixture.adopt_as(name)
}

pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not painted"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn painted(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    let drawn = painted(cx, "shell-mod-dock");
    view.read_with(cx, |this, _| drawn.then(|| this.shell.mod_view.id.clone()))
}

fn mods(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> &'static str {
    let line = view.read_with(cx, |this, _| {
        let entry = this.mod_entries().into_iter().next();
        entry.and_then(|entry| entry.reason).unwrap_or_default()
    });
    Box::leak(line.into_boxed_str())
}

fn install(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    scene: crate::mod_view::Result<Scene>,
) {
    view.update(cx, |this, _| this.install_mod_scene(scene));
    redraw(view, cx);
}

fn resize(view: &Entity<Smoke>, cx: &mut VisualTestContext, width: f32, height: f32) {
    cx.simulate_resize(size(px(width), px(height)));
    redraw(view, cx);
}

fn drain(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(usize, EventKind)> {
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    events.iter().map(|e| (e.target, e.kind)).collect()
}

/// Opens the counter from the Mods list of a window without room for M2,
/// uses it, and goes back to the terminal.
fn opens_over_the_terminal(cx: &mut TestAppContext, width: f32, height: f32) {
    let (view, cx) = terminal(cx);
    resize(&view, cx, width, height);
    install(&view, cx, Fixture::Counter.adopt());
    assert!(!painted(cx, "shell-mod-dock"));
    drain(&view, cx);
    tap(cx, "shell-status-mods");
    tap(cx, "shell-mods-row-0");
    assert!(!view.read_with(cx, |this, _| this.shell.fit.mods_open));
    let dock = cx
        .debug_bounds("shell-mod-dock")
        .unwrap_or_else(|| panic!("the withdrawn region did not open"));
    assert_eq!(f32::from(dock.size.width), width);
    assert!(f32::from(dock.bottom()) <= height && f32::from(dock.size.height) > height / 2.);
    tap(cx, "mod-node-3");
    let events = drain(&view, cx);
    assert_eq!(
        events,
        [(0, EventKind::Visible(true)), (3, EventKind::Click)]
    );
    // Nothing typed goes to the terminal under it.
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window))
    };
    assert!(!focused(cx));
    tap(cx, "shell-mod-cover-close");
    assert!(!painted(cx, "shell-mod-dock") && !painted(cx, "shell-mod-cover"));
    assert!(focused(cx), "the keys did not come back");
    assert_eq!(drain(&view, cx), [(0, EventKind::Visible(false))]);
}

#[gpui::test]
fn issue_1337_a_withdrawn_panel_opens_from_the_mods_list(cx: &mut TestAppContext) {
    opens_over_the_terminal(cx, 605., 834.);
}

#[gpui::test]
fn issue_1720_a_mod_fills_a_narrow_window(cx: &mut TestAppContext) {
    opens_over_the_terminal(cx, 402., 874.);
}

#[gpui::test]
fn issue_1720_a_mod_fills_the_compact_frame(cx: &mut TestAppContext) {
    // The frame without a sidebar and a dock, as in a narrow Stage Manager
    // window.
    opens_over_the_terminal(cx, 340., 834.);
}

#[gpui::test]
fn issue_1720_another_mod_over_the_terminal_keeps_the_keys(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    resize(&view, cx, 402., 874.);
    install(&view, cx, named("a", Fixture::Counter));
    install(&view, cx, named("b", Fixture::Status));
    tap(cx, "shell-status-mods");
    tap(cx, "shell-mods-row-1");
    assert_eq!(shown(&view, cx).as_deref(), Some("b"));
    let terminal = cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window));
    assert!(!terminal, "typing goes to the covered terminal");
}

#[gpui::test]
fn issue_246_one_tap_opens_and_closes_a_mod(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    assert!(!painted(cx, "shell-tab-mod-0"), "a button without a mod");
    assert!(!painted(cx, "shell-status-mods"), "Mods without a mod");
    install(&view, cx, Fixture::Counter.adopt());
    assert!(painted(cx, "shell-mod-dock"));
    tap(cx, "shell-tab-mod-0");
    assert_eq!((m2(&view, cx), shown(&view, cx)), (None, None));
    tap(cx, "shell-tab-mod-0");
    assert_eq!(shown(&view, cx).as_deref(), Some("fixture"));
    // Without room for it the tab row has no button; the list always has it.
    resize(&view, cx, 605., 834.);
    assert!(!painted(cx, "shell-tab-mod-0"));
    assert!(painted(cx, "shell-status-mods"));
    let more = cx.debug_bounds("shell-more");
    assert!(more.is_some_and(|more| more.right() <= px(605.)));
}

#[gpui::test]
fn issue_1045_each_mod_has_a_button_and_the_space_remembers(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    spaces::go(&view, cx, "w1");
    install(&view, cx, named("Status", Fixture::Status));
    install(&view, cx, named("Epic", Fixture::Counter));
    let labels = view.read_with(cx, |this, _| {
        let entries = this.mod_entries();
        entries.into_iter().map(|e| e.label).collect::<Vec<_>>()
    });
    assert_eq!(labels, ["Epic", "Status"]);
    assert!(painted(cx, "shell-tab-mod-0") && painted(cx, "shell-tab-mod-1"));
    // A mod that comes later does not push the open one away.
    assert_eq!(shown(&view, cx).as_deref(), Some("Status"));
    tap(cx, "shell-tab-mod-0");
    assert_eq!(shown(&view, cx).as_deref(), Some("Epic"));
    assert!(painted(cx, "mod-node-4"));
    tap(cx, "shell-tab-mod-0");
    assert_eq!(m2(&view, cx), None);
    spaces::go(&view, cx, "w2");
    tap(cx, "shell-tab-mod-1");
    assert_eq!(shown(&view, cx).as_deref(), Some("Status"));
    spaces::go(&view, cx, "w1");
    assert_eq!(shown(&view, cx), None, "the closed panel came back");
    spaces::go(&view, cx, "w2");
    assert_eq!(shown(&view, cx).as_deref(), Some("Status"));
}

#[gpui::test]
fn issue_168_one_action_shows_switches_and_hides(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    spaces::go(&view, cx, "w1");
    install(&view, cx, named("files", Fixture::List));
    install(&view, cx, named("changes", Fixture::Counter));
    let toggle = |id: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.toggle_mod_panel(id, window, cx));
        });
        cx.run_until_parked();
        shown(&view, cx)
    };
    let width = |cx: &mut VisualTestContext| {
        let layout = cx.update(|window, cx| view.read(cx).frame_layout(window));
        layout.terminal.rect().map_or(0., |rect| rect.width)
    };
    assert_eq!(toggle("files", cx), None);
    let alone = width(cx);
    assert_eq!(toggle("files", cx).as_deref(), Some("files"));
    assert_eq!(width(cx), alone - M2_RANGE.default);
    assert_eq!(toggle("changes", cx).as_deref(), Some("changes"));
    assert_eq!(toggle("changes", cx), None);
    assert_eq!(width(cx), alone);
    assert_eq!(toggle("files", cx).as_deref(), Some("files"));
    spaces::go(&view, cx, "w2");
    assert_eq!(shown(&view, cx).as_deref(), Some("files"));
}

#[gpui::test]
fn issue_168_the_palette_shows_and_hides_a_panel(cx: &mut TestAppContext) {
    // Beside the terminal, closed, and without room beside it (#1337).
    for (closed, width) in [(false, 1376.), (true, 1376.), (false, 605.)] {
        let (view, _receipts, cx) = recorded_terminal(cx);
        install(&view, cx, named("Files", Fixture::Counter));
        if closed {
            tap(cx, "shell-tab-mod-0");
        }
        resize(&view, cx, width, 834.);
        cx.update(|window, _| window.activate_window());
        input::ready(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|e| panic!("palette: {e}"));
            });
        });
        cx.run_until_parked();
        cx.simulate_input("right dock");
        cx.run_until_parked();
        assert!(painted(cx, "palette-panel-0"));
        let shows = closed || width < 1000.;
        let label = view.read_with(cx, |this, _| this.palette_panels()[0].label.clone());
        let verb = if shows { "Show" } else { "Hide" };
        assert_eq!(label, format!("{verb} Files · right dock"));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(shown(&view, cx).as_deref(), shows.then_some("Files"));
    }
}

#[gpui::test]
fn issue_1331_the_list_says_why_a_mod_failed_and_turns_it_off(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let refused = Error::UnsupportedOp("chart".into());
    install(&view, cx, Err(refused));
    tap(cx, "shell-status-mods");
    assert!(painted(cx, "shell-mods-state-0"));
    assert_eq!(mods(&view, cx), "chart is not supported yet");
    tap(cx, "shell-mods-switch-0");
    assert_eq!(m2(&view, cx), None);
    install(&view, cx, Fixture::Counter.adopt());
    assert!(
        !painted(cx, "shell-mod-dock"),
        "a mod that is off was drawn"
    );
    assert!(!painted(cx, "shell-tab-mod-0"));
    assert_eq!(view.read_with(cx, |this, _| this.mod_entries().len()), 1);
    tap(cx, "shell-mods-switch-0");
    assert!(painted(cx, "shell-mod-dock"));
}

#[gpui::test]
fn issue_1331_a_mod_that_is_not_shown_can_be_turned_off(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, named("a", Fixture::Counter));
    install(&view, cx, named("b", Fixture::Status));
    tap(cx, "shell-status-mods");
    tap(cx, "shell-mods-switch-1");
    let off = view.read_with(cx, |this, _| {
        let entries = this.mod_entries();
        entries.into_iter().map(|e| e.off).collect::<Vec<_>>()
    });
    assert_eq!(off, [false, true]);
    assert_eq!(shown(&view, cx).as_deref(), Some("a"));
}

#[gpui::test]
fn issue_1806_a_mods_key_runs_below_the_bindings_of_the_host(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, named("chat", Fixture::Counter));
    view.update(cx, |this, _| {
        this.shell.mod_view.keys = vec![ModKey {
            action: "open".into(),
            chord: "ctrl+shift+a".into(),
        }];
    });
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-a ctrl-a");
    cx.run_until_parked();
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let names: Vec<_> = events.iter().map(|e| (e.kind, e.key.as_deref())).collect();
    assert_eq!(names, [(EventKind::Command, Some("open"))]);
}

/// The mod `id` with the key ctrl+shift+a.
fn install_with_key(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &str) {
    install(view, cx, named(id, Fixture::Counter));
    view.update(cx, |this, _| {
        this.shell.mod_view.keys = vec![ModKey {
            action: "open".into(),
            chord: "ctrl+shift+a".into(),
        }];
    });
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1806_a_mods_key_is_not_typed_into_the_terminal(cx: &mut TestAppContext) {
    let (view, receipts, cx) = recorded_terminal(cx);
    install_with_key(&view, cx, "chat");
    input::ready(&view, cx);
    cx.simulate_keystrokes("ctrl-shift-a");
    cx.simulate_input("x");
    cx.run_until_parked();
    let mut typed = Vec::new();
    while typed.last() != Some(&ClientPaneInputEvent::TextCommit("x".into())) {
        let message = receipts
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("only {typed:?} arrived: {e}"));
        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
            typed.extend(events.into_iter().filter(|event| {
                matches!(
                    event,
                    ClientPaneInputEvent::Key { .. } | ClientPaneInputEvent::TextCommit(_)
                )
            }));
        }
    }
    assert_eq!(typed.len(), 1, "{typed:?}");
}

#[gpui::test]
fn a_mods_key_does_not_wait_for_a_line_that_is_down(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install_with_key(&view, cx, "chat");
    // Its panel is closed, so nothing draws it dimmed.
    tap(cx, "shell-tab-mod-0");
    view.update(cx, |this, _| {
        this.shell.mod_view.events.drain();
        this.terminal.live.connected = false;
    });
    let ran = view.update(cx, |this, _| {
        let key = gpui::Keystroke::parse("ctrl-shift-a").unwrap_or_else(|e| panic!("{e}"));
        this.run_mod_key(&key)
    });
    assert!(!ran);
    assert_eq!(
        drain(&view, cx),
        [],
        "it would run after the next connection"
    );
}

#[gpui::test]
fn issue_1652_a_key_of_a_mod_behind_another_carries_the_terminal(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install_with_key(&view, cx, "chat");
    install(&view, cx, named("other", Fixture::Status));
    tap(cx, "shell-tab-mod-1");
    assert_eq!(shown(&view, cx).as_deref(), Some("other"));
    spaces::go(&view, cx, "w7");
    cx.simulate_keystrokes("ctrl-shift-a");
    cx.run_until_parked();
    tap(cx, "shell-tab-mod-0");
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let command = events.iter().find(|e| e.kind == EventKind::Command);
    let origin = command.and_then(|event| event.origin.clone());
    let space = origin.and_then(|origin| origin.space.clone());
    assert_eq!(space.as_deref(), Some("w7"));
}
