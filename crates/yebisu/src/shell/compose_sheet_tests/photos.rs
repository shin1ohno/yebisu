//! Photos in a message: one paste holds the text and every path, on both
//! hosts, and a photo that cannot go never takes the draft with it.
use super::*;
use crate::{core_mock::paste::Probe, shell::compose_sheet::host_files::HostFile};
use gpui::VisualTestContext;
use sheprd_client::protocol::ClientMessage;
use std::sync::{Arc, Mutex};
use yebisu_parity::compose::SendFailure;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    out.into_inner()
}

/// Copies a picture, and pastes it with the sheet's button.
fn paste_picture(cx: &mut VisualTestContext, width: u32, height: u32) {
    let copied = Payload::Image(png(width, height));
    crate::handoff_clipboard::INJECTED.with(|slot| *slot.borrow_mut() = Some(Ok(copied)));
    tap(cx, "compose-paste");
    cx.run_until_parked();
}

fn bracketed() -> Probe {
    Probe {
        bracketed: true,
        ..Default::default()
    }
}

#[gpui::test]
fn one_paste_holds_the_text_and_the_path_of_every_photo(cx: &mut TestAppContext) {
    let probe = bracketed();
    let (view, cx, peer) = connected_to(cx, true, probe.clone());
    open(&view, cx);
    type_text(&view, cx, "compare these");
    for side in [10, 20, 30] {
        paste_picture(cx, side, 10);
    }
    // The second photo goes away again, so it is not uploaded.
    tap(cx, "compose-remove-1");
    press_return(&view, cx, true);
    tap(cx, "compose-send");
    assert_eq!(
        peer.wait(&view, cx, 2),
        [
            "paste:compare these /state\\ with\\ space/paste-0.png \
             /state\\ with\\ space/paste-1.png",
            "key:enter"
        ]
    );
    settle(&view, cx);
    let state = probe.lock();
    let names: Vec<_> = state
        .puts
        .iter()
        .map(|put| put["request"]["params"]["name"].clone())
        .collect();
    assert_eq!(names, ["photo-1.png", "photo-2.png"]);
    for (put, width) in state.puts.iter().zip([10, 30]) {
        let bytes: Vec<u8> =
            serde_json::from_value(put["bytes"].clone()).unwrap_or_else(|error| panic!("{error}"));
        let sent = image::load_from_memory(&bytes).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(sent.width(), width);
    }
    drop(state);
    view.read_with(cx, |this, _| {
        assert!(this.shell.compose.desk.drafts().is_empty());
    });
}

#[gpui::test]
fn a_host_that_refuses_a_photo_gets_nothing_and_the_draft_keeps_it(cx: &mut TestAppContext) {
    let probe = bracketed();
    let error = serde_json::json!({"error": {"code": -32000, "message": "disk full"}});
    probe.lock().replies.push_back(Some(error));
    let (view, cx, peer) = connected_to(cx, true, probe.clone());
    open(&view, cx);
    type_text(&view, cx, "look");
    paste_picture(cx, 10, 10);
    press_return(&view, cx, true);
    tap(cx, "compose-send");
    settle(&view, cx);
    assert_eq!(peer.received(&view, cx), [""; 0]);
    let field = open(&view, cx);
    field.read_with(cx, |field, _| {
        let view = field.composer().view();
        assert_eq!((view.text, view.photos.len()), ("look", 1));
        assert_eq!(view.failure, Some(SendFailure::Upload));
        assert!(view.can_send);
    });
    assert!(cx.debug_bounds("compose-thumbnail-0").is_some());
    tap(cx, "compose-send");
    assert_eq!(
        peer.wait(&view, cx, 2),
        ["paste:look /state\\ with\\ space/paste-1.png", "key:enter"]
    );
}

#[gpui::test]
fn herdr_1_gets_one_paste_after_the_files_are_on_the_host(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let stored = Arc::new(Mutex::new(Vec::new()));
    let seen = stored.clone();
    view.update(cx, |this, _| {
        this.shell.compose.host_files = Some(Arc::new(move |file: HostFile<'_>, _| {
            let mut seen = seen.lock().unwrap_or_else(|error| error.into_inner());
            seen.push((file.host.to_owned(), file.name.to_owned(), file.bytes.len()));
            Ok(format!("/tmp/y b/{}", file.name))
        }));
    });
    open(&view, cx);
    type_text(&view, cx, "line one\nline two");
    paste_picture(cx, 10, 10);
    paste_picture(cx, 20, 10);
    press_return(&view, cx, true);
    tap(cx, "compose-send");
    assert_eq!(
        peer.wait(&view, cx, 2),
        [
            "paste:line one\nline two\n/tmp/y\\ b/photo-1.png /tmp/y\\ b/photo-2.png",
            "key:enter"
        ]
    );
    let stored = stored.lock().unwrap_or_else(|error| error.into_inner());
    assert!(
        stored
            .iter()
            .all(|(host, _, size)| host == "compose" && *size > 0)
    );
    assert_eq!(stored.len(), 2);
}

#[gpui::test]
fn herdr_1_without_files_over_ssh_uses_its_bridge_and_says_so(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    view.update(cx, |this, _| {
        this.shell.compose.host_files =
            Some(Arc::new(|_: HostFile<'_>, _| Err(SendFailure::Upload)));
    });
    open(&view, cx);
    type_text(&view, cx, "look");
    paste_picture(cx, 10, 10);
    press_return(&view, cx, true);
    send(&view, cx);
    let mut order = Vec::new();
    let Wire::Legacy(messages) = &peer.wire else {
        panic!("not Herdr 1")
    };
    until(&view, cx, |_| {
        for message in messages.try_iter() {
            match message {
                ClientMessage::ClipboardImage { extension, .. } => order.push(extension),
                ClientMessage::ClientShellPaneInput { events, .. } => {
                    order.extend(events.iter().map(|event| format!("{event:?}")));
                }
                _ => {}
            }
        }
        order.len() >= 3
    });
    assert_eq!(order[..2], ["png", "Paste(\" look\")"]);
    assert!(order[2].contains("Enter"));
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(
            this.notifications
                .visible_status()
                .contains("several pastes")
        );
    });
}

#[gpui::test]
fn issue_1096_and_591_photos_show_in_their_own_shape_and_stay_with_the_draft(
    cx: &mut TestAppContext,
) {
    let (view, cx, _peer) = connected(cx, false);
    cx.simulate_resize(size(px(834.), px(1194.)));
    open(&view, cx);
    let text = "请把这张截图里的错误修好然后再运行测试";
    mark(&view, cx, text);
    type_text(&view, cx, text);
    paste_picture(cx, 660, 1480);
    paste_picture(cx, 1480, 660);
    cx.run_until_parked();
    let bounds = |cx: &mut VisualTestContext, name: &'static str| {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not drawn"))
    };
    for (card, picture, ratio) in [
        ("compose-photo-0", "compose-thumbnail-0", 660. / 1480.),
        ("compose-photo-1", "compose-thumbnail-1", 1480. / 660.),
    ] {
        let (card, picture) = (bounds(cx, card), bounds(cx, picture));
        assert_eq!(picture.intersect(&card), picture, "inside its card");
        let height = f32::from(picture.size.height);
        assert!((f32::from(picture.size.width) - height * ratio).abs() < 1.);
        assert!(picture.size.width <= px(96.) && picture.size.height <= px(96.));
        for other in ["compose-text", "compose-send", "compose-return"] {
            assert!(!card.intersects(&bounds(cx, other)), "{other}");
        }
    }
    tap(cx, "compose-close");
    let field = open(&view, cx);
    field.read_with(cx, |field, _| {
        assert_eq!(field.composer().view().text, text);
        assert_eq!(field.composer().view().photos.len(), 2);
    });
    let _ = bounds(cx, "compose-thumbnail-1");
}

#[gpui::test]
fn a_file_that_is_no_picture_blocks_send_until_it_is_removed(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, true);
    open(&view, cx);
    type_text(&view, cx, "look");
    let broken = Payload::Image(b"not a picture".to_vec());
    crate::handoff_clipboard::INJECTED.with(|slot| *slot.borrow_mut() = Some(Ok(broken)));
    tap(cx, "compose-paste");
    press_return(&view, cx, false);
    tap(cx, "compose-send");
    assert!(view.read_with(cx, |this, _| this.compose_open()));
    assert!(cx.debug_bounds("compose-notice").is_some());
    tap(cx, "compose-remove-0");
    tap(cx, "compose-send");
    assert_eq!(peer.wait(&view, cx, 1), ["paste:look"]);
}

#[gpui::test]
fn a_ninth_photo_is_refused(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    for _ in 0..9 {
        paste_picture(cx, 4, 4);
    }
    field.read_with(cx, |field, _| {
        assert_eq!(field.composer().view().photos.len(), 8);
        assert!(field.composer().view().notice.is_some());
    });
}

/// The button in the status bar stops an upload that takes too long.
#[gpui::test]
fn a_cancelled_upload_pastes_nothing_and_keeps_the_draft(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    view.update(cx, |this, _| {
        this.shell.compose.host_files = Some(Arc::new(
            |_: HostFile<'_>, stop: &std::sync::atomic::AtomicBool| {
                while !stop.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(SendFailure::Upload)
            },
        ));
    });
    open(&view, cx);
    type_text(&view, cx, "look");
    paste_picture(cx, 10, 10);
    tap(cx, "compose-send");
    until(&view, cx, |this| this.compose_label() == "Cancel sending");
    tap(cx, "shell-status-compose");
    settle(&view, cx);
    assert_eq!(peer.received(&view, cx), [""; 0]);
    let field = open(&view, cx);
    field.read_with(cx, |field, _| {
        let view = field.composer().view();
        assert_eq!((view.text, view.photos.len()), ("look", 1));
        assert_eq!(view.failure, Some(SendFailure::Cancelled));
        assert!(view.can_send);
    });
}
