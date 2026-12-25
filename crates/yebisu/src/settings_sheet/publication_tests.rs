//! Real publication workers and receiving peers; no live host or credential calls.
use crate::app::Smoke;
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[gpui::test]
fn a_queued_core_paste_arrives_once_though_a_modal_opened(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (backend, wire) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.typing_is_live()
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    let (entered, arrived) = mpsc::sync_channel(1);
    let (release, resume) = mpsc::sync_channel(1);
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .send(crate::core::Command::PauseInput(
                crate::handoff::PublicationGate {
                    entered,
                    release: resume,
                },
            ))
            .unwrap_or_else(|e| panic!("{e}"));
    });
    arrived
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|e| panic!("{e}"));
    cx.write_to_clipboard(ClipboardItem::new_string("pasted before, ".into()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.input_port.focus.focus(window, cx);
            this.sync_input(None, cx);
            this.start_paste(false, cx);
            assert_eq!(this.input_port.pastes.clipboard_reads, 1);
            this.replace_and_mark_text_in_range(None, "composed, ", Some(0..1), window, cx);
            this.begin_settings_modal(window, cx);
            this.replace_text_in_range(None, "composed, ", window, cx); // UIKit ends it
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, "modal leak", window, cx);
            this.end_settings_modal(window, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.sync_input(None, cx);
            this.input_port.focus.focus(window, cx);
            this.replace_text_in_range(None, "after-barrier", window, cx);
        })
    });
    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"after-barrier") {
        cx.run_until_parked();
        let (_, payload) = wire
            .recv_timeout(Duration::from_secs(3))
            .unwrap_or_else(|e| panic!("{e}"));
        bytes.extend(payload);
    }
    // Pasted and composed in that terminal before the sheet opened, so it
    // goes there;
    // what the sheet got does not (docs/input-core.md).
    assert_eq!(
        String::from_utf8_lossy(&bytes),
        "pasted before, composed, after-barrier"
    );
}
