//! What happens around a Herdr 2 image paste on its way: it belongs to the
//! terminal it was asked for, arrives there once with what was typed after
//! it, and nowhere else.
use super::*;
use crate::core::Command;
use gpui::{AppLifecyclePhase as Phase, VisualTestContext};

/// What a person does while the paste is on its way. None of it is the end of
/// the terminal the paste is for.
const MEANWHILE: [&str; 10] = [
    "nothing",
    "select a word",
    "select on",
    "select on and off",
    "palette",
    "search",
    "settings",
    "split",
    "another host",
    "another host and back",
];

fn meanwhile(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| match what {
            "nothing" => {}
            "select a word" => {
                let g = this.terminal.geometry;
                let cell = gpui::point(gpui::px(g.cell_width / 2.), gpui::px(g.cell_height / 2.));
                this.selection_down(
                    &gpui::MouseDownEvent {
                        position: g.grid.origin + cell,
                        button: gpui::MouseButton::Left,
                        click_count: 2,
                        modifiers: Default::default(),
                        first_mouse: false,
                    },
                    window,
                    cx,
                );
            }
            "select on" => this.toggle_selection(),
            "select on and off" => {
                this.toggle_selection();
                this.toggle_selection();
            }
            "palette" => assert!(this.toggle_palette(window, cx).is_ok()),
            "search" => {
                let anchor = this.search_anchor(gpui::point(gpui::px(1.), gpui::px(1.)));
                this.open_sidebar_search(anchor, window, cx);
                assert!(this.search_open(), "fixture: the search panel opened");
            }
            "settings" => this.begin_settings_modal(window, cx),
            "split" => this.core_command(Command::Split),
            "another host" => this.select_host("other-host"),
            "another host and back" => {
                this.select_host("other-host");
                this.select_host("paste-host");
            }
            other => panic!("{other}"),
        })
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
    view.update(cx, |this, _| {
        this.input_port.pastes.completion_gate = Some(task)
    });
    gate
}

#[gpui::test]
fn a_paste_arrives_once_whatever_the_person_does_meanwhile(cx: &mut TestAppContext) {
    for stage in ["prepared", "uploaded", "pasted"] {
        for what in MEANWHILE {
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let probe = Probe::default();
            let hooks = Arc::new(TestHooks::default());
            if stage != "prepared" {
                probe.lock().replies.push_back(None);
            }
            if stage == "pasted" {
                hooks.before_input.arm();
            }
            connect(&view, cx, probe.clone(), Control::default(), "paste-host");
            view.update(cx, |this, _| {
                this.input_port.pastes.core_test = Some(hooks.clone())
            });
            let gate = (stage == "prepared").then(|| preparation_gate(&view, cx));
            clipboard(cx, false);
            admit(&view, cx, true);
            key(&view, cx, "after");
            match stage {
                "prepared" => cx.run_until_parked(),
                _ => wait(&view, cx, |_| probe.lock().puts.len() == 1),
            }
            if stage == "pasted" {
                release(&probe, 0);
                wait(&view, cx, |_| {
                    hooks.before_input.reached.load(Ordering::Acquire)
                });
            }
            meanwhile(&view, cx, what);
            assert!(inputs(&probe).is_empty(), "{stage}, {what}: overtaken");
            if let Some(gate) = gate {
                let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
                g.0 = true;
                if let Some(w) = g.1.take() {
                    w.wake();
                }
            } else if stage == "uploaded" {
                release(&probe, 0);
            } else {
                hooks.before_input.resume();
            }
            wait(&view, cx, |_| probe.lock().inputs.len() == 2);
            let path = if stage == "prepared" {
                br"/state\ with\ space/paste-0.png".to_vec()
            } else {
                b"/released-0.png".to_vec()
            };
            assert_eq!(inputs(&probe), [path, b"after".to_vec()], "{stage}, {what}");
            assert_eq!(probe.lock().puts.len(), 1);
        }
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
    let (generation, status) = view.update(cx, |this, _| {
        assert_eq!(this.input_port.pastes.running, 1);
        assert!(!this.typing_waits());
        (
            this.terminal.link.generation,
            this.terminal.live.status.clone(),
        )
    });
    hooks.ui_completion.resume();
    wait(view, cx, |this| this.input_port.pastes.running == 0);
    view.update(cx, |this, _| {
        assert_eq!(this.terminal.link.generation, generation);
        assert_eq!(
            this.terminal.live.status, status,
            "old completion changed new status"
        );
        assert!(this.terminal.live.connected);
    });
    assert!(inputs(old).is_empty());
    assert!(inputs(&new).is_empty());
    key(view, cx, "fresh");
    wait(view, cx, |_| new.lock().inputs.len() == 1);
    assert_eq!(inputs(&new), [b"fresh".to_vec()]);
    assert!(inputs(old).is_empty());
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
        view.update(cx, |this, _| {
            this.input_port.pastes.core_test = Some(hooks.clone())
        });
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
                this.input_port.pastes.running == 0 && probe.lock().inputs.len() == 1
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
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.extend([None, None]);
    connect(&view, cx, probe.clone(), Control::default(), "old");
    view.update(cx, |this, _| {
        this.input_port.pastes.core_timeout = Some(Duration::ZERO)
    });
    let expire = crate::core::paste_test_support::defer_outcome_timeout();
    clipboard(cx, false);
    admit(&view, cx, true);
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    expire
        .send(())
        .unwrap_or_else(|e| panic!("start timeout: {e}"));
    wait(&view, cx, |this| this.input_port.pastes.running == 0);
    view.update(cx, |this, _| this.input_port.pastes.core_timeout = None);
    admit(&view, cx, true);
    wait(&view, cx, |_| probe.lock().puts.len() == 2);
    key(&view, cx, "second-a");
    key(&view, cx, "second-b");
    release(&probe, 0);
    assert!(view.update(cx, |this, _| this.typing_waits()));
    release(&probe, 1);
    wait(&view, cx, |this| {
        this.input_port.pastes.running == 0 && probe.lock().inputs.len() == 3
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

#[gpui::test]
fn a_path_reaches_the_host_it_was_uploaded_to_or_none(cx: &mut TestAppContext) {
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
        wait(&view, cx, |this| this.input_port.pastes.running == 0);
        if detach {
            wait(&view, cx, |_| first.closed.load(Ordering::Acquire));
            assert!(inputs(&first).is_empty());
            let fresh = Probe::default();
            connect(&view, cx, fresh.clone(), Control::default(), "first");
            assert!(inputs(&fresh).is_empty());
        } else {
            // The host that was left stayed connected (owner, 2026-12-06).
            assert!(!first.closed.load(Ordering::Acquire));
            view.update(cx, |this, _| this.select_host("first"));
            type_when_ready(&view, cx, "fresh");
            wait(&view, cx, |_| first.lock().inputs.len() == 2);
            assert_eq!(
                inputs(&first),
                [b"/released-0.png".to_vec(), b"fresh".to_vec()]
            );
        }
        assert!(inputs(&second).is_empty());
    }
}

/// Types `text` once the shown terminal takes it.
fn type_when_ready(view: &Entity<Smoke>, cx: &mut TestAppContext, text: &str) {
    wait_for(view, cx, |this, cx| {
        this.sync_input(None, cx);
        this.terminal.live.connected && input_frame_ready(this)
    });
    key(view, cx, text);
}

#[gpui::test]
fn a_host_that_is_left_gets_the_rest_and_the_next_one_nothing_of_it(cx: &mut TestAppContext) {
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
            this.input_port.pastes.core_test = Some(hooks.clone());
            this.terminal
                .core
                .as_ref()
                .unwrap_or_else(|| panic!("session"))
                .finished
                .clone()
        });
        clipboard(cx, false);
        admit(&view, cx, true);
        for text in ["old-one", "old-two", "old-three"] {
            key(&view, cx, text);
        }
        wait(&view, cx, |_| {
            hooks.before_input.reached.load(Ordering::Acquire)
        });
        control.read.arm();
        wait(&view, cx, |_| control.read.reached.load(Ordering::Acquire));
        hooks.before_input.resume();
        wait(&view, cx, |this| {
            this.input_port.pastes.delivery() == Some(sheprd_core_client::Delivery::Queued)
                || !delayed_completion && this.input_port.pastes.running == 0
        });
        let second = Probe::default();
        connect(
            &view,
            cx,
            second.clone(),
            Control::default(),
            "second-queued",
        );
        control.read.resume();
        if delayed_completion {
            hooks.notification.resume();
        }
        wait(&view, cx, |_| first.lock().inputs.len() == 4);
        assert!(!finished.load(Ordering::Acquire));
        assert!(!first.eof.load(Ordering::Acquire));
        assert!(inputs(&second).is_empty());
        key(&view, cx, "fresh");
        wait(&view, cx, |_| second.lock().inputs.len() == 1);
        view.update(cx, |this, _| this.select_host("first-queued"));
        type_when_ready(&view, cx, "back");
        wait(&view, cx, |_| first.lock().inputs.len() == 5);
        assert_eq!(
            inputs(&first),
            [
                br"/state\ with\ space/paste-0.png".as_slice(),
                b"old-one",
                b"old-two",
                b"old-three",
                b"back"
            ]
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

/// The connection is given up while the image is on its way, and the person is
/// told that the paste is lost. The worker can hear of that later than the
/// person, or not at all, as here: the path, which nobody waits for any more,
/// is not typed in front of what is typed then.
#[gpui::test]
fn a_path_nobody_waits_for_any_more_is_not_typed(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.push_back(None);
    connect(&view, cx, probe.clone(), Control::default(), "given-up");
    clipboard(cx, false);
    admit(&view, cx, true);
    key(&view, cx, "lost");
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    view.update(cx, |this, cx| {
        this.terminal.live.connected = false;
        this.sync_input(None, cx);
        assert!(!this.typing_waits(), "it waits for a terminal that is gone");
        assert!(this.actions.key_status.is_some(), "nobody was told");
        this.poll_input_transport(Instant::now(), cx);
        this.terminal.live.connected = true;
        this.sync_input(None, cx);
    });
    release(&probe, 0);
    wait(&view, cx, |this| this.input_port.pastes.running == 0);
    type_when_ready(&view, cx, "fresh");
    wait(&view, cx, |_| !inputs(&probe).is_empty());
    assert_eq!(inputs(&probe), [b"fresh".to_vec()]);
}

/// The same while the image is still made smaller: nothing of it leaves the
/// iPad.
#[gpui::test]
fn an_image_nobody_waits_for_any_more_is_not_uploaded(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "given-up");
    let gate = preparation_gate(&view, cx);
    clipboard(cx, false);
    admit(&view, cx, true);
    key(&view, cx, "lost");
    view.update(cx, |this, cx| {
        this.terminal.live.connected = false;
        this.sync_input(None, cx);
        assert!(!this.typing_waits(), "it waits for a terminal that is gone");
        assert!(this.actions.key_status.is_some(), "nobody was told");
        this.terminal.live.connected = true;
        this.sync_input(None, cx);
    });
    {
        let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
        gate.0 = true;
        if let Some(waker) = gate.1.take() {
            waker.wake();
        }
    }
    wait(&view, cx, |this| this.input_port.pastes.running == 0);
    type_when_ready(&view, cx, "fresh");
    wait(&view, cx, |_| !inputs(&probe).is_empty());
    assert_eq!(inputs(&probe), [b"fresh".to_vec()]);
    assert!(probe.lock().puts.is_empty());
}
