//! Close Pane's question and Resize mode through the real view (T9/T14 of
//! the N-pane plan): catalog actions on a drawn Herdr 2 tab of three panes,
//! and Resize mode's line dragged by real pointer events.
use super::CLOSE_TARGET_CHANGED;
use crate::{app::Smoke, core::pane_tree};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, TouchDragEvent, TouchPhase, VisualTestContext, point, px, size,
};
use sheprd_commands::Command;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

type Wire = mpsc::Receiver<(u32, Vec<u8>)>;

fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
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
            "{what}: {}",
            view.read_with(cx, |this, _| this.terminal_status())
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn drawn_panes(this: &Smoke) -> usize {
    this.terminal
        .live
        .surface
        .as_ref()
        .map_or(0, |surface| surface.panes.len())
}

/// A drawn Herdr 2 tab of three panes, made through the catalog's Split.
fn three<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(2400.), px(1200.)));
    let (backend, wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock core: {e}"));
    view.update(cx, |this, cx| {
        this.shell
            .single_pane
            .set_mailbox(crate::shell::single_pane::Mailbox::detached());
        this.select_host(host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, "connected", |this| {
        this.terminal.live.connected && this.terminal.input.ready
    });
    for count in [2, 3] {
        pump(&view, cx, "split available", |this| {
            crate::actions::catalog(&this.terminal)
                .iter()
                .any(|a| a.info.command == Command::SplitRight && a.available)
        });
        view.update(cx, |this, _| {
            this.run_action(Command::SplitRight)
                .unwrap_or_else(|e| panic!("split {count}: {e}"));
        });
        pump(&view, cx, "split", |this| drawn_panes(this) == count);
    }
    (view, cx, wire)
}

/// The window point of divider `index`'s middle, and the line's column.
fn line_middle(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    index: usize,
) -> (Point<Pixels>, u16) {
    view.update(cx, |this, _| {
        let tab = this
            .core_tabs()
            .into_iter()
            .find(|tab| tab.active)
            .unwrap_or_else(|| panic!("tab"));
        let surface = this
            .terminal
            .live
            .surface
            .clone()
            .unwrap_or_else(|| panic!("surface"));
        let frame = (surface.frame.width, surface.frame.height);
        let geometry = this.terminal.geometry;
        let laid = pane_tree::layout(
            &tab.layout().unwrap_or_else(|| panic!("tree")),
            frame.0,
            frame.1,
            Some((geometry.cell_width, geometry.cell_height)),
        );
        let divider = &laid.dividers[index];
        let middle = f32::from(divider.from) + f32::from(divider.len) / 2.;
        (
            geometry.frame_point(frame, f32::from(divider.at) + 0.5, middle),
            divider.at,
        )
    })
}

fn root_line(this: &Smoke) -> Option<u16> {
    let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
    let surface = this.terminal.live.surface.clone()?;
    let laid = pane_tree::layout(
        &tab.layout()?,
        surface.frame.width,
        surface.frame.height,
        None,
    );
    laid.dividers.first().map(|divider| divider.at)
}

fn focused_tab(this: &Smoke) -> (usize, Vec<String>) {
    let tab = this
        .core_tabs()
        .into_iter()
        .find(|t| t.active)
        .unwrap_or_else(|| panic!("tab"));
    (tab.focused_pane, tab.panes)
}

#[gpui::test]
fn a_pointer_drag_in_resize_mode_moves_one_line(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-drag");
    let before = view.read_with(cx, |this, _| focused_tab(this));
    // Outside Resize mode a press on the line is the terminal's.
    let (start, at) = line_middle(&view, cx, 0);
    view.update(cx, |this, _| assert!(!this.resize_press(start)));
    view.update(cx, |this, cx| {
        this.run_action(Command::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode: {e}"));
        cx.notify();
    });
    // The handles' layer is hit-tested from the next drawn frame.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let grabbed = this.divider_at(start);
        let (_, surface) = this
            .terminal
            .coherent_frame()
            .unwrap_or_else(|| panic!("frame"));
        assert!(
            grabbed.is_some(),
            "no line under {start:?}: resize {:?} panes {} grid {:?}",
            this.shell.panes.resize,
            surface.panes.len(),
            this.terminal.geometry.grid
        );
    });
    let end = point(start.x + px(160.), start.y);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: start,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    view.read_with(cx, |this, _| {
        let drag = this
            .shell
            .panes
            .drag
            .clone()
            .unwrap_or_else(|| panic!("the press grabbed no line"));
        assert_eq!((drag.path.as_slice(), drag.index), (&[][..], 0));
    });
    cx.simulate_event(MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: end,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    pump(&view, cx, "line moved", |this| {
        root_line(this).is_some_and(|line| line > at + 5)
    });
    view.read_with(cx, |this, _| {
        // The same panes, the same focus: only the line moved.
        assert_eq!(focused_tab(this), before);
        assert!(this.shell.panes.drag.is_none());
        assert!(
            this.shell.panes.resize.is_some(),
            "Resize mode stays until Done"
        );
    });
    // Leaving Resize mode gives presses back to the terminal.
    view.update(cx, |this, _| {
        this.run_action(Command::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode off: {e}"));
        assert!(this.shell.panes.resize.is_none());
        assert!(!this.resize_press(start));
    });
}

#[gpui::test]
fn close_pane_asks_first_and_ends_only_the_pane_it_named(cx: &mut TestAppContext) {
    let (view, cx, wire) = three(cx, "panes-close");
    let target = view.update(cx, |this, _| {
        this.run_action(Command::ClosePane)
            .unwrap_or_else(|e| panic!("close: {e}"));
        let ask = this
            .shell
            .panes
            .close
            .clone()
            .unwrap_or_else(|| panic!("no question"));
        assert_eq!(ask.number, 3);
        ask.pane
    });
    // Asking ends nothing.
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    view.update(cx, |this, cx| this.poll_terminal(cx));
    assert_eq!(view.read_with(cx, |this, _| drawn_panes(this)), 3);
    while let Ok((channel, bytes)) = wire.try_recv() {
        assert!(
            channel != 0 || !String::from_utf8_lossy(&bytes).contains("terminal.kill"),
            "killed before the answer"
        );
    }
    view.update(cx, |this, _| {
        this.confirm_close_pane()
            .unwrap_or_else(|e| panic!("confirm: {e}"));
    });
    pump(&view, cx, "closed", |this| drawn_panes(this) == 2);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (channel, bytes) = wire
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("wire {e}"));
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if channel == 0 && text.contains("terminal.kill") {
            assert!(text.contains(&format!("\"{target}\"")), "{text}");
            break;
        }
        assert!(Instant::now() < deadline, "no kill");
    }
    // A question about a pane that went meanwhile refuses and ends nothing.
    view.update(cx, |this, _| {
        this.run_action(Command::ClosePane)
            .unwrap_or_else(|e| panic!("close: {e}"));
        let ask = this
            .shell
            .panes
            .close
            .clone()
            .unwrap_or_else(|| panic!("no question"));
        this.try_core_command(crate::core::Command::ClosePane(ask.pane))
            .unwrap_or_else(|e| panic!("direct close: {e}"));
    });
    pump(&view, cx, "closed again", |this| drawn_panes(this) <= 1);
    view.update(cx, |this, _| {
        let error = this.confirm_close_pane().err().map(|e| e.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.contains(CLOSE_TARGET_CHANGED)),
            "{error:?}"
        );
    });
}

#[gpui::test]
fn the_menu_lists_every_pane(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-menu");
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    // G9: a row for the third pane, besides Pane 1 and Pane 2.
    assert!(cx.debug_bounds("shell-overflow-item-Pane 3").is_some());
    for selector in [
        "shell-overflow-item-Next pane",
        "shell-overflow-item-Zoom pane",
        "shell-overflow-item-Close pane…",
        "shell-overflow-item-Resize panes",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn a_finger_drag_in_resize_mode_moves_one_line(cx: &mut TestAppContext) {
    let (view, cx, _wire) = three(cx, "panes-touch");
    let before = view.read_with(cx, |this, _| focused_tab(this));
    let (start, at) = line_middle(&view, cx, 1);
    view.update(cx, |this, cx| {
        this.run_action(Command::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode: {e}"));
        cx.notify();
    });
    view.update(cx, |this, _| this.terminal.refuse("about the act before"));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let end = point(start.x - px(160.), start.y);
    for (phase, position) in [
        (TouchPhase::Started, start),
        (TouchPhase::Moved, point(start.x - px(80.), start.y)),
        (TouchPhase::Ended, end),
    ] {
        cx.simulate_event(TouchDragEvent {
            phase,
            start_position: start,
            position,
        });
    }
    let reason = view.read_with(cx, |this, _| this.terminal.reason().map(str::to_owned));
    assert_eq!(reason, None, "the drag is the next act");
    // The second line moved left; the panes and the focus did not change.
    pump(&view, cx, "line moved", |this| {
        second_line(this).is_some_and(|line| line + 5 < at)
    });
    view.read_with(cx, |this, _| {
        assert_eq!(focused_tab(this), before);
        assert!(this.shell.panes.drag.is_none());
    });
}

fn second_line(this: &Smoke) -> Option<u16> {
    let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
    let surface = this.terminal.live.surface.clone()?;
    let laid = pane_tree::layout(
        &tab.layout()?,
        surface.frame.width,
        surface.frame.height,
        None,
    );
    laid.dividers.get(1).map(|divider| divider.at)
}

#[gpui::test]
fn resize_and_close_block_secondary_menu_touch_select_and_url_card(cx: &mut TestAppContext) {
    use crate::{
        edit_menu::{Availability, MenuPresenter, MenuToken},
        handoff_view::touch_selection_fixture::{drag, select_on},
        terminal_links::touch::Blocker,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    #[derive(Default)]
    struct CounterPresenter {
        presented: Arc<AtomicU64>,
    }
    impl MenuPresenter for CounterPresenter {
        fn publish(&mut self, _: gpui::AnyWindowHandle, _: Option<Availability>) {}
        fn present(&mut self, _: gpui::AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
            let token = self.presented.fetch_add(1, Ordering::Relaxed) + 1;
            Some(MenuToken::Recorded(token))
        }
        fn dismiss(&mut self, _: gpui::AnyWindowHandle, _: MenuToken) {}
        fn revoked(&self, _: gpui::AnyWindowHandle, _: MenuToken) -> Option<String> {
            None
        }
    }

    let (view, cx, _wire) = three(cx, "panes-cross");
    cx.update(|window, app| {
        window.activate_window();
        view.update(app, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    let presented = Arc::new(AtomicU64::new(0));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(CounterPresenter {
            presented: presented.clone(),
        });
    });

    // Positive control: secondary click presents and URL cards are unblocked on the bare terminal.
    cx.update(|window, app| {
        assert_eq!(view.read(app).url_card_blocker(Some(window)), None);
    });
    let center = view.read_with(cx, |this, _| this.terminal.geometry.grid.center());
    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    assert_eq!(presented.load(Ordering::Relaxed), 1);

    let (start, at) = line_middle(&view, cx, 1);
    view.update(cx, |this, cx| {
        this.run_action(Command::ResizeMode)
            .unwrap_or_else(|e| panic!("resize mode: {e}"));
        cx.notify();
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    assert_eq!(
        presented.load(Ordering::Relaxed),
        1,
        "secondary click leaked over Resize mode"
    );
    cx.update(|window, app| {
        assert_eq!(
            view.read(app).url_card_blocker(Some(window)),
            Some(Blocker::PaneControls)
        );
    });

    for (phase, position) in [
        (TouchPhase::Started, start),
        (TouchPhase::Moved, point(start.x - px(80.), start.y)),
        (TouchPhase::Ended, point(start.x - px(160.), start.y)),
    ] {
        cx.simulate_event(TouchDragEvent {
            phase,
            start_position: start,
            position,
        });
    }
    pump(&view, cx, "resize moved", |this| {
        second_line(this).is_some_and(|line| line + 5 < at)
    });
    // Even if Select mode is armed during Resize mode, Resize still owns touch drags.
    select_on(&view, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    // A finger drag inside the focused pane is blocked while Resize mode is active.
    let (focus_from, focus_to) = view.read_with(cx, |this, _| {
        let surface = this
            .terminal
            .live
            .surface
            .as_ref()
            .unwrap_or_else(|| panic!("surface"));
        let pane = surface
            .panes
            .iter()
            .find(|pane| pane.focused)
            .unwrap_or_else(|| panic!("focused pane"));
        let frame = (surface.frame.width, surface.frame.height);
        let g = this.terminal.geometry;
        (
            g.frame_point(
                frame,
                f32::from(pane.inner_rect.x) + 2.5,
                f32::from(pane.inner_rect.y) + 1.5,
            ),
            g.frame_point(
                frame,
                f32::from(pane.inner_rect.x) + 10.5,
                f32::from(pane.inner_rect.y) + 1.5,
            ),
        )
    });
    drag(&view, cx, 70, focus_from, &[focus_to]);
    view.read_with(cx, |this, _| {
        assert!(
            this.handoff.selection.is_none(),
            "TouchDrag selected while Resize mode was active"
        );
    });

    // Leaving Resize mode hands touch drags back to Select mode and keeps Fix B's edit bar.
    view.update(cx, |this, cx| {
        this.shell.panes.resize = None;
        this.shell.panes.drag = None;
        cx.notify();
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    drag(&view, cx, 71, focus_from, &[focus_to]);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(
            this.handoff.selection.is_some(),
            "Select drag did not claim touch after Resize Done"
        );
    });
    assert!(
        cx.debug_bounds("edit-bar").is_some(),
        "edit bar missing after drag"
    );

    cx.update(|window, app| {
        view.update(app, |this, cx| {
            this.toggle_selection();
            this.cancel_selection(window, cx);
            this.run_action(Command::ClosePane)
                .unwrap_or_else(|e| panic!("close pane: {e}"));
        });
        window.refresh();
    });
    cx.run_until_parked();
    let card = cx
        .debug_bounds("pane-close")
        .unwrap_or_else(|| panic!("pane-close bounds"));
    cx.simulate_mouse_down(card.center(), MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(card.center(), MouseButton::Right, Modifiers::default());
    assert_eq!(
        presented.load(Ordering::Relaxed),
        1,
        "secondary click leaked over Close pane confirmation"
    );
    cx.update(|window, app| {
        assert_eq!(
            view.read(app).url_card_blocker(Some(window)),
            Some(Blocker::PaneControls)
        );
    });
}

/// The taps of a device session on the menu's rows, a pane's among them.
#[gpui::test]
fn a_session_misses_a_silent_tap_on_the_menu(cx: &mut TestAppContext) {
    use crate::device_check::{
        recorder::tours::{leave, prove, turn},
        tap::Tape,
    };
    let _turn = turn();
    let files = ["shell/overflow_menu.rs", "shell/pane_controls.rs"];
    let elsewhere = [("shell/overflow_menu.rs", "@picked(\"overflow\", label)")];
    prove(&files, &elsewhere, || {
        let tape = Tape::start();
        let (view, cx, _wire) = three(cx, "panes-tap");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        tape.take();
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        cx.run_until_parked();
        let row = cx.debug_bounds("shell-overflow-item-Pane 3");
        let row = row.unwrap_or_else(|| panic!("no row of a pane"));
        cx.simulate_click(row.center(), Modifiers::none());
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            let tab = this.core_tabs().into_iter().find(|tab| tab.active);
            let tab = tab.unwrap_or_else(|| panic!("no tab"));
            this.ask_close_pane(tab.panes[0].clone());
            cx.notify();
        });
        cx.run_until_parked();
        // The lines between the panes, in Resize mode.
        view.update(cx, |this, cx| {
            this.shell.panes.close = None;
            let resized = this.run_action(Command::ResizeMode);
            resized.unwrap_or_else(|e| panic!("resize: {e}"));
            cx.notify();
        });
        cx.run_until_parked();
        // The layout's own facts come whenever its worker publishes them.
        let mut events = leave(cx, &tape);
        events.retain(|event| {
            use yebisu_check::event::Event;
            match event {
                Event::Menu { .. } => true,
                Event::Drawn { part, .. } => {
                    part.starts_with("menu:")
                        || part.starts_with("dialog:")
                        || part.starts_with("resize_line:")
                }
                _ => false,
            }
        });
        events
    });
}
