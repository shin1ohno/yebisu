use super::*;
use crate::core::Command;
use gpui::AppLifecyclePhase as Phase;

fn trigger(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, mode: usize) {
    if mode == 0 {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let g = this.terminal.geometry;
                this.selection_down(
                    &gpui::MouseDownEvent {
                        position: g.grid.origin
                            + gpui::point(
                                gpui::px(g.cell_width / 2.),
                                gpui::px(g.cell_height / 2.),
                            ),
                        button: gpui::MouseButton::Left,
                        click_count: 2,
                        modifiers: Default::default(),
                        first_mouse: false,
                    },
                    window,
                    cx,
                );
            })
        });
    } else if mode == 3 {
        for _ in 0..257 {
            key(view, cx, "overflow");
        }
    } else {
        if mode == 4 {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            view.update(cx, |this, cx| match mode {
                1 => this.toggle_selection(),
                2 => {
                    this.toggle_selection();
                    this.toggle_selection();
                }
                4 => {
                    this.terminal_focus.focus(window, cx);
                    assert!(this.toggle_palette(window, cx).is_ok());
                    this.sync_handoff();
                }
                5 => {
                    this.terminal.navigating = Some(crate::board::Navigation {
                        boot: "c0ffee".into(),
                        revision: 0,
                        target: crate::board::Target::Command,
                        request: "test".into(),
                    });
                    this.sync_handoff();
                }
                6 => this.core_command(Command::Focus(0)),
                7 => this.core_command(Command::Split),
                8 => this.select_host("other-host"),
                9 => {
                    this.select_host("other-host");
                    this.select_host("cancel-host");
                }
                _ => panic!("mode"),
            })
        });
    }
}

/// Issue #138: the sidebar's native search panel opening is a cancel source.
fn open_search(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext) {
    let fake = crate::shell::search::tests::fake::RecordedSearch::default();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.shell.search.set_presenter(Box::new(fake));
            let anchor = this.search_anchor(gpui::point(gpui::px(1.), gpui::px(1.)));
            this.open_sidebar_search(anchor, window, cx);
            assert!(this.search_open(), "fixture: the search panel opened");
        });
    });
}
fn preparation_gate(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
) -> Arc<std::sync::Mutex<(bool, Option<std::task::Waker>)>> {
    let gate = Arc::new(std::sync::Mutex::new((false, None::<std::task::Waker>)));
    let waiting = gate.clone();
    let task = cx
        .background_executor
        .spawn(std::future::poll_fn(move |cx| {
            let mut g = waiting.lock().unwrap_or_else(|e| e.into_inner());
            if g.0 {
                std::task::Poll::Ready(())
            } else {
                g.1 = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        }));
    view.update(cx, |this, _| this.handoff.completion_gate = Some(task));
    gate
}

/// The centre of a cell of row 10, below the edit bar that a beginning
/// selection puts over the first rows.
fn cell(
    view: &Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
    column: f32,
) -> gpui::Point<gpui::Pixels> {
    let g = view.read_with(cx, |this, _| this.terminal.geometry);
    g.grid.origin
        + gpui::point(
            gpui::px((column + 0.5) * g.cell_width),
            gpui::px(10.5 * g.cell_height),
        )
}

/// Three cells selected as a finger does it (11: touch and hold, then drag)
/// or a pointer with Start: Drag (12), through the window's own events.
fn drag_cells(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, mode: usize) {
    use gpui::{Modifiers, MouseButton, TouchEvent, TouchId, TouchPhase};
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (from, to) = (cell(view, cx, 0.), cell(view, cx, 3.));
    if mode == 11 {
        for (phase, position) in [
            (TouchPhase::Started, from),
            (TouchPhase::Moved, to),
            (TouchPhase::Ended, to),
        ] {
            cx.simulate_event(TouchEvent {
                id: TouchId(11),
                phase,
                position,
                predicted_position: None,
                force: None,
            });
            if phase == TouchPhase::Started {
                // Past GPUI's long-press time.
                cx.executor().advance_clock(Duration::from_millis(501));
            }
            cx.run_until_parked();
        }
    } else {
        view.update(cx, |this, _| this.handoff.drag_select = true);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
}

/// The items a cancel source stands for, named in every failure.
fn item(mode: usize) -> &'static str {
    match mode {
        0 | 11 | 12 => "dc-p11-154/154-4.4",
        1 | 2 => "dc-p11-154/154-4.5",
        _ => "cancel",
    }
}

#[gpui::test]
fn cancellation_sources_fence_preparation_and_waiting_put(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for preparing in [true, false] {
        for mode in 0..13 {
            let mut check = |holds: bool, what: String| {
                if !holds {
                    let item = item(mode);
                    wrong.push(format!(
                        "{item} [source {mode}, preparing {preparing}]: {what}"
                    ));
                }
            };
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let probe = Probe::default();
            probe.lock().replies.push_back(None);
            connect(&view, cx, probe.clone(), Control::default(), "cancel-host");
            let gate = preparing.then(|| preparation_gate(&view, cx));
            clipboard(cx, false);
            admit(&view, cx, true);
            if preparing {
                cx.run_until_parked();
            } else {
                wait(&view, cx, |_| probe.lock().puts.len() == 1);
            }
            let serial = view.update(cx, |this, _| this.handoff.serial);
            match mode {
                10 => open_search(&view, cx),
                11 | 12 => drag_cells(&view, cx, mode),
                _ => trigger(&view, cx, mode),
            }
            let now = view.update(cx, |this, _| this.handoff.serial);
            check(now != serial, "the paste is not given up".into());
            if matches!(mode, 11 | 12) {
                let cells = view.read_with(cx, |this, _| {
                    let selection = this.handoff.selection.as_ref();
                    selection.map(|s| (s.anchor, s.end, s.dragging))
                });
                let three = Some(((0, 10), (3, 10), false));
                check(cells == three, format!("selected {cells:?}"));
            }
            if let Some(gate) = gate {
                let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
                g.0 = true;
                if let Some(w) = g.1.take() {
                    w.wake();
                }
            } else {
                release(&probe, 0);
            }
            wait(&view, cx, |this| this.handoff.workers == 0);
            let got = inputs(&probe);
            check(got.is_empty(), format!("the host got {got:?}"));
            let puts = probe.lock().puts.len();
            check(puts == usize::from(!preparing), format!("{puts} pictures"));
            if matches!(mode, 0..=2 | 11 | 12) {
                // Cancel of the edit bar ends the selection. What the host gets
                // up to the next word is all it gets, so no late path either.
                cx.update(|window, cx| {
                    view.update(cx, |this, cx| this.cancel_selection(window, cx));
                });
                type_when_ready(&view, cx, "after");
                wait(&view, cx, |_| {
                    inputs(&probe).last().map(Vec::as_slice) == Some(b"after")
                });
                let got = inputs(&probe);
                let all = got == [b"after".to_vec()];
                check(all, format!("up to the next word the host got {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[gpui::test]
fn queued_cancel_preserves_already_released_keys_and_blocks_next_paste(cx: &mut TestAppContext) {
    for mode in [0, 1, 2, 4] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        let control = Control::default();
        let hooks = Arc::new(TestHooks::default());
        hooks.before_input.arm();
        connect(&view, cx, probe.clone(), control.clone(), "cancel-host");
        view.update(cx, |this, _| this.handoff.core_test = Some(hooks.clone()));
        clipboard(cx, false);
        admit(&view, cx, true);
        key(&view, cx, "one");
        key(&view, cx, "two");
        key(&view, cx, "three");
        wait(&view, cx, |_| {
            hooks.before_input.reached.load(Ordering::Acquire)
        });
        control.read.arm();
        wait(&view, cx, |_| control.read.reached.load(Ordering::Acquire));
        hooks.before_input.resume();
        wait(&view, cx, |this| this.handoff.workers == 0);
        start(&view, cx, true);
        assert_eq!(probe.lock().puts.len(), 1);
        trigger(&view, cx, mode);
        control.read.resume();
        wait(&view, cx, |_| probe.lock().inputs.len() == 3);
        assert_eq!(
            inputs(&probe),
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
    }
}

// Release the real old UI outcome only after the new connection is usable.
fn assert_reconnected_after_old_completion(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    old: &Probe,
    hooks: &TestHooks,
) {
    wait(view, cx, |_| {
        hooks.ui_completion.reached.load(Ordering::Acquire)
    });
    let new = Probe::default();
    connect(view, cx, new.clone(), Control::default(), "fresh-session");
    let (serial, generation, status) = view.update(cx, |this, _| {
        assert_eq!(this.handoff.workers, 1);
        assert!(this.handoff.held.is_empty());
        assert!(!this.handoff.preparing);
        assert!(this.terminal.live.connected);
        (
            this.handoff.serial,
            this.terminal.link.generation,
            this.terminal_status(),
        )
    });
    assert!(inputs(old).is_empty());
    assert!(inputs(&new).is_empty());
    hooks.ui_completion.resume();
    wait(view, cx, |this| this.handoff.workers == 0);
    view.update(cx, |this, _| {
        assert_eq!(this.handoff.serial, serial, "old completion changed serial");
        assert_eq!(this.terminal.link.generation, generation);
        assert_eq!(
            this.terminal_status(),
            status,
            "old completion changed new status"
        );
        assert!(this.handoff.held.is_empty());
        assert!(!this.handoff.preparing);
        assert!(this.terminal.live.connected);
    });
    assert!(inputs(old).is_empty());
    assert!(inputs(&new).is_empty());
    // Y29 cancelled via Select; leave that input-blocking mode explicitly.
    view.update(cx, |this, _| {
        if this.handoff.select_mode {
            this.toggle_selection();
        }
    });
    key(view, cx, "fresh");
    wait(view, cx, |_| new.lock().inputs.len() == 1);
    assert_eq!(inputs(&new), [b"fresh".to_vec()]);
    assert!(inputs(old).is_empty());
}

#[gpui::test]
fn partial_cancel_disconnects_and_finished_cancel_does_not_replay(cx: &mut TestAppContext) {
    for partial in [true, false] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        let control = Control::default();
        let hooks = Arc::new(TestHooks::default());
        hooks.before_input.arm();
        if partial {
            hooks.ui_completion.arm();
        }
        connect(&view, cx, probe.clone(), control.clone(), "cancel-host");
        view.update(cx, |this, _| this.handoff.core_test = Some(hooks.clone()));
        clipboard(cx, false);
        admit(&view, cx, true);
        if partial {
            key(&view, cx, "old-one");
            key(&view, cx, "old-two");
        }
        wait(&view, cx, |_| {
            hooks.before_input.reached.load(Ordering::Acquire)
        });
        if partial {
            control.writing.arm();
            control.write_mode.store(1, Ordering::Release);
        }
        hooks.before_input.resume();
        if partial {
            wait(&view, cx, |_| {
                control.writing.reached.load(Ordering::Acquire)
            });
        } else {
            wait(&view, cx, |this| {
                this.handoff.workers == 0 && probe.lock().inputs.len() == 1
            });
        }
        trigger(&view, cx, 1);
        if partial {
            control.writing.resume();
            wait(&view, cx, |this| {
                probe.eof.load(Ordering::Acquire) && !this.terminal.live.connected
            });
            assert_reconnected_after_old_completion(&view, cx, &probe, &hooks);
        } else {
            assert!(!probe.closed.load(Ordering::Acquire));
            assert_eq!(inputs(&probe).len(), 1);
        }
    }
}

#[gpui::test]
fn inactive_continues_but_background_closes_even_across_response_race(cx: &mut TestAppContext) {
    for mode in 0..3 {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        let control = Control::default();
        let hooks = Arc::new(TestHooks::default());
        if mode != 0 {
            hooks.ui_completion.arm();
        }
        probe.lock().replies.push_back(None);
        connect(&view, cx, probe.clone(), control.clone(), "lifecycle");
        view.update(cx, |this, _| this.handoff.core_test = Some(hooks.clone()));
        clipboard(cx, false);
        admit(&view, cx, true);
        if mode != 0 {
            key(&view, cx, "old-one");
            key(&view, cx, "old-two");
        }
        wait(&view, cx, |_| probe.lock().puts.len() == 1);
        if mode == 2 {
            control.after_read.arm();
            release(&probe, 0);
            wait(&view, cx, |_| {
                probe.replies_written.load(Ordering::Acquire) == 1
                    && control.after_read.reached.load(Ordering::Acquire)
            });
        }
        view.update(cx, |this, cx| {
            this.lifecycle(
                if mode == 0 {
                    Phase::Inactive
                } else {
                    Phase::Background
                },
                cx,
            )
        });
        if mode == 2 {
            control.after_read.resume();
        } else if mode == 0 {
            release(&probe, 0);
        }
        if mode == 0 {
            wait(&view, cx, |this| {
                this.handoff.workers == 0 && probe.lock().inputs.len() == 1
            });
        } else {
            // Y26 leaves put pending; Y31 has already written and read its reply.
            // Neither case may mistake a failed late response write for EOF.
            wait(&view, cx, |_| probe.eof.load(Ordering::Acquire));
            assert_eq!(
                probe.replies_written.load(Ordering::Acquire),
                usize::from(mode == 2)
            );
            assert!(inputs(&probe).is_empty());
            view.update(cx, |this, cx| {
                this.terminal.reconnect_pending = false;
                this.lifecycle(Phase::Active, cx);
            });
            assert_reconnected_after_old_completion(&view, cx, &probe, &hooks);
        }
    }
}

#[gpui::test]
fn old_completion_cannot_release_the_next_pastes_keys(cx: &mut TestAppContext) {
    for timeout in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let probe = Probe::default();
        probe.lock().replies.extend([None, None]);
        connect(&view, cx, probe.clone(), Control::default(), "old");
        let expire = timeout.then(|| {
            view.update(cx, |this, _| {
                this.handoff.core_timeout = Some(Duration::ZERO)
            });
            crate::core::paste_test_support::defer_outcome_timeout()
        });
        clipboard(cx, false);
        admit(&view, cx, true);
        wait(&view, cx, |_| probe.lock().puts.len() == 1);
        if let Some(expire) = expire {
            expire
                .send(())
                .unwrap_or_else(|e| panic!("start timeout: {e}"));
        } else {
            trigger(&view, cx, 1);
            start(&view, cx, true);
            assert_eq!(probe.lock().puts.len(), 1);
            release(&probe, 0);
        }
        wait(&view, cx, |this| this.handoff.workers == 0);
        view.update(cx, |this, _| {
            this.handoff.select_mode = false;
            this.terminal.input.fresh_gesture();
            this.handoff.core_timeout = None;
        });
        admit(&view, cx, true);
        wait(&view, cx, |_| probe.lock().puts.len() == 2);
        key(&view, cx, "second-a");
        key(&view, cx, "second-b");
        if timeout {
            release(&probe, 0);
        }
        view.update(cx, |this, _| {
            assert!(this.handoff.preparing);
            assert_eq!(this.handoff.held.len(), 2);
        });
        release(&probe, 1);
        wait(&view, cx, |this| {
            this.handoff.workers == 0 && probe.lock().inputs.len() == 3
        });
        assert_eq!(
            inputs(&probe),
            [
                b"/released-1.png".to_vec(),
                b"second-a".to_vec(),
                b"second-b".to_vec()
            ]
        );
    }
}

#[gpui::test]
fn two_hosts_and_detach_do_not_deliver_old_paths(cx: &mut TestAppContext) {
    for detach in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let first = Probe::default();
        first.lock().replies.push_back(None);
        connect(&view, cx, first.clone(), Control::default(), "first");
        clipboard(cx, false);
        admit(&view, cx, true);
        wait(&view, cx, |_| first.lock().puts.len() == 1);
        if detach {
            view.update(cx, |this, _| this.detach_core());
        }
        let second = Probe::default();
        connect(&view, cx, second.clone(), Control::default(), "second");
        release(&first, 0);
        wait(&view, cx, |this| this.handoff.workers == 0);
        assert!(inputs(&first).is_empty());
        assert!(inputs(&second).is_empty());
        view.update(cx, |this, _| this.select_host("first"));
        if detach {
            wait(&view, cx, |_| first.closed.load(Ordering::Acquire));
            let fresh = Probe::default();
            connect(&view, cx, fresh.clone(), Control::default(), "first");
            assert!(inputs(&fresh).is_empty());
            assert!(inputs(&first).is_empty());
        } else {
            // The left host stayed connected (owner, 2026-12-06): the next
            // key is the first thing it receives, so the cancelled paste's
            // path never reached it.
            assert!(!first.closed.load(Ordering::Acquire));
            type_when_ready(&view, cx, "fresh");
            wait(&view, cx, |_| !first.lock().inputs.is_empty());
            assert_eq!(inputs(&first), [b"fresh".to_vec()]);
            assert!(inputs(&second).is_empty());
        }
    }
}

/// Types `text` once the shown terminal is connected and its input stamp
/// belongs to the current selection.
fn type_when_ready(view: &Entity<Smoke>, cx: &mut TestAppContext, text: &str) {
    wait_for(view, cx, |this, _| {
        this.terminal.live.connected
            && input_frame_ready(this)
            && this
                .handoff
                .stamp
                .as_ref()
                .is_some_and(|stamp| stamp.selection == this.board.selection)
    });
    key(view, cx, text);
}

#[gpui::test]
fn queued_host_switch_keeps_old_connection_without_cross_host_input_or_completion(
    cx: &mut TestAppContext,
) {
    for delayed_completion in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let first = Probe::default();
        let control = Control::default();
        let hooks = Arc::new(TestHooks::default());
        hooks.before_input.arm();
        if delayed_completion {
            hooks.notification.arm();
        }
        connect(&view, cx, first.clone(), control.clone(), "first-queued");
        let finished = view.update(cx, |this, _| {
            this.handoff.core_test = Some(hooks.clone());
            this.terminal
                .core
                .as_ref()
                .unwrap_or_else(|| panic!("session"))
                .finished
                .clone()
        });
        clipboard(cx, false);
        admit(&view, cx, true);
        key(&view, cx, "old-one");
        key(&view, cx, "old-two");
        key(&view, cx, "old-three");
        wait(&view, cx, |_| {
            hooks.before_input.reached.load(Ordering::Acquire)
        });
        control.read.arm();
        wait(&view, cx, |_| control.read.reached.load(Ordering::Acquire));
        hooks.before_input.resume();
        wait(&view, cx, |this| {
            this.handoff
                .core_ticket
                .as_ref()
                .and_then(|ticket| ticket.delivery())
                == Some(sheprd_core_client::Delivery::Queued)
        });
        if !delayed_completion {
            wait(&view, cx, |this| this.handoff.workers == 0);
        }
        let second = Probe::default();
        connect(
            &view,
            cx,
            second.clone(),
            Control::default(),
            "second-queued",
        );
        let (serial, generation) = view.update(cx, |this, _| {
            (this.handoff.serial, this.terminal.link.generation)
        });
        // The left host stays connected (owner, 2026-12-06).
        control.read.resume();
        if delayed_completion {
            hooks.notification.resume();
        }
        wait(&view, cx, |this| this.handoff.workers == 0);
        assert!(!finished.load(Ordering::Acquire));
        assert!(!first.eof.load(Ordering::Acquire));
        // What the first host may have received by now is checked at the end.
        assert!(inputs(&second).is_empty());
        view.update(cx, |this, _| {
            assert_eq!(this.handoff.serial, serial);
            assert_eq!(this.terminal.link.generation, generation);
            assert!(this.handoff.held.is_empty());
            assert!(this.terminal.live.connected);
            assert!(!this.handoff.preparing);
        });
        key(&view, cx, "fresh");
        wait(&view, cx, |_| second.lock().inputs.len() == 1);
        assert_eq!(inputs(&second), [b"fresh".to_vec()]);
        // Back on the first host: keys its worker had already handed to the
        // SDK may arrive there, in order; the cancelled paste's path never.
        view.update(cx, |this, _| this.select_host("first-queued"));
        type_when_ready(&view, cx, "sentinel");
        wait(&view, cx, |_| {
            inputs(&first).last().map(Vec::as_slice) == Some(b"sentinel".as_slice())
        });
        let got = inputs(&first);
        let old = [
            b"old-one".to_vec(),
            b"old-two".to_vec(),
            b"old-three".to_vec(),
        ];
        let earlier = &got[..got.len() - 1];
        assert!(
            earlier.len() <= old.len() && earlier == &old[..earlier.len()],
            "first received {got:?}"
        );
        assert_eq!(inputs(&second), [b"fresh".to_vec()]);
        assert!(view.update(cx, |this, _| {
            this.terminal
                .core
                .as_ref()
                .is_some_and(|core| Arc::ptr_eq(&core.finished, &finished))
        }));
    }
}
