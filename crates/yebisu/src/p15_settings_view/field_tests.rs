use super::PathField;
use gpui::{EntityInputHandler, TestAppContext, TextInputConfiguration};

#[gpui::test]
fn utf16_marked_text_and_retired_commit_are_local(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "/tmp/a  b-c", window, cx);
            assert_eq!(field.input.text, "/tmp/a  b-c");
            field.replace_and_mark_text_in_range(None, "変😀中", Some(1..3), window, cx);
            assert!(field.marked());
            assert_eq!(field.input.selected.end - field.input.selected.start, 2);
            let before = field.input.text.clone();
            field.retire(cx);
            field.replace_text_in_range(None, "late", window, cx);
            assert_eq!(field.input.text, before);
            assert!(!field.accepts_text_input(window, cx));
            assert!(!field.marked());
        });
    });
}

#[gpui::test]
fn oversized_replacement_is_refused_before_mutating_the_field(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "/tmp", window, cx);
            field.replace_text_in_range(None, &"x".repeat(4096), window, cx);
            assert_eq!(field.input.text, "/tmp");
            let config = field.text_input_configuration(window, cx);
            assert_eq!(config, TextInputConfiguration::default());
        });
    });
}

#[gpui::test]
fn closing_a_marked_field_rejects_late_commit_and_allows_fresh_terminal_input(
    cx: &mut TestAppContext,
) {
    const CHILD: &str = "YEBISU_FIELD_RETIRE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let executable = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => panic!("test executable: {error}"),
        };
        let status = std::process::Command::new(executable)
            .arg("--exact")
            .arg("p15_settings_view::field::tests::closing_a_marked_field_rejects_late_commit_and_allows_fresh_terminal_input")
            .env(CHILD, "1")
            .status();
        assert!(status.is_ok_and(|status| status.success()));
        return;
    }
    use crate::{app::Smoke, hosts::Store, mock_peer, settings_pages::Page};
    use gpui::{px, size};
    use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let root = std::env::temp_dir().join(format!("p15-field-retire-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    assert!(store.save_with_name("qa@localhost:2222", None).is_ok());
    if let Ok(mut selected) = crate::p15_settings_view::TEST_ROOT.lock() {
        *selected = Some(root.clone());
    } else {
        panic!("root lock");
    }
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, wire) = match mock_peer::connect_recorded(1) {
        Ok(value) => value,
        Err(error) => panic!("{error}"),
    };
    view.update(cx, |this, _| {
        this.select_host("qa@localhost:2222");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
        this.settings_page = Page::Appearance;
    });
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.surface.is_some() && this.handoff.stamp.is_some()
        }) {
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    let Some(path) = cx.debug_bounds("host-settings-path") else {
        panic!("path")
    };
    cx.simulate_click(path.center(), Default::default());
    cx.run_until_parked();
    let field = view.update(cx, |this, _| this.host_entry_field.clone());
    let Some(field) = field else {
        panic!("field entity")
    };
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "変😀中", Some(1..3), window, cx);
            assert!(field.marked());
        })
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.end_settings_modal(window, cx)));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "late-native-commit", window, cx);
            assert!(!field.accepts_text_input(window, cx));
        })
    });
    cx.run_until_parked();
    let Some(terminal) = cx.debug_bounds("terminal-input") else {
        panic!("terminal")
    };
    cx.simulate_click(terminal.center(), Default::default());
    cx.run_until_parked();
    cx.simulate_input("fresh-only");
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.refresh_terminal_input();
        this.flush_terminal();
    });
    cx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut inputs = Vec::new();
    while let Ok(message) = wire.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
            inputs.extend(events);
        }
    }
    let text: String = inputs
        .into_iter()
        .filter_map(|event| match event {
            ClientPaneInputEvent::TextCommit(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(text, "fresh-only");
    if let Ok(mut selected) = crate::p15_settings_view::TEST_ROOT.lock() {
        *selected = None;
    }
    let _ = fs::remove_dir_all(root);
}

#[gpui::test]
fn candidate_bounds_and_hit_testing_use_the_painted_line(cx: &mut TestAppContext) {
    use gpui::{Bounds, point, px};
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "/tmp/a  b-c", window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            let first = field.bounds_for_range(0..1, Bounds::default(), window, cx);
            let next = field.bounds_for_range(1..2, Bounds::default(), window, cx);
            let (Some(first), Some(next)) = (first, next) else {
                panic!("painted line bounds missing");
            };
            assert!(first.size.width > px(0.));
            assert!(next.left() > first.left());
            let origin = point(first.left(), first.top());
            assert_eq!(field.character_index_for_point(origin, window, cx), Some(0));
        });
    });
}

#[gpui::test]
fn candidate_bounds_follow_the_scrolled_caret(cx: &mut TestAppContext) {
    use gpui::{Bounds, point, px, size};
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
    cx.simulate_resize(size(px(120.), px(60.)));
    let path = format!("/tmp/{}", "x".repeat(100));
    let length = path.encode_utf16().count();
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, &path, window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            let Some(caret) = field.bounds_for_range(length..length, Bounds::default(), window, cx)
            else {
                panic!("scrolled caret bounds missing");
            };
            assert!(caret.left() >= px(0.));
            assert!(caret.right() <= px(120.));
            assert_eq!(
                field.character_index_for_point(point(caret.left(), caret.top()), window, cx),
                Some(length)
            );
        });
    });
}

/// The taps of a device session in the field. The path names a file on the
/// owner's host, so only what is no path is recorded.
#[gpui::test]
fn a_session_misses_a_silent_tap_in_the_path(cx: &mut TestAppContext) {
    use crate::{
        app::Smoke,
        device_check::{
            recorder::{
                self,
                tours::{leave, prove, turn},
            },
            tap::Tape,
        },
    };
    use gpui::AppContext as _;
    use yebisu_check::event::{Event, Field};
    let _turn = turn();
    let mut paths = 0;
    prove(&["p15_settings_view/field.rs"], &[], || {
        let smoke = cx.new(Smoke::new);
        let (field, cx) = cx.add_window_view(|_, cx| PathField::new(None, cx));
        let tape = Tape::start();
        cx.update(|window, cx| {
            smoke.update(cx, |smoke, cx| recorder::frame_begins(smoke, window, cx));
            field.update(cx, |field, cx| {
                field.focus.focus(window, cx);
                field.replace_and_mark_text_in_range(None, "変換", Some(0..1), window, cx);
                field.replace_text_in_range(None, "変換", window, cx);
                field.replace_text_in_range(None, "/home/me", window, cx);
                field.accepts_text_input(window, cx);
            });
            smoke.update(cx, |smoke, cx| {
                smoke.settings_modal = true;
                smoke.host_entry_focus = Some(field.read(cx).focus_handle());
                recorder::snapshot(smoke, window);
            });
        });
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("変換".into()));
        cx.simulate_keystrokes("cmd-v cmd-a cmd-c");
        cx.update(|window, cx| smoke.update(cx, |smoke, _| recorder::snapshot(smoke, window)));
        // No root of the app closes the frame here.
        recorder::frame_done();
        let events = leave(cx, &tape);
        let field = Field::SettingsFile;
        paths += events.iter().filter(|event| {
            matches!(event, Event::Commit { field: at, text, .. } if *at == field && text != "変換")
                || matches!(event, Event::Clipboard { text: Some(_), .. })
        }).count();
        events
    });
    assert_eq!(paths, 0, "a path was recorded");
}
