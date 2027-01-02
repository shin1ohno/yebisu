//! Where the sheet and its button are when there is little room.
use super::*;
use crate::handoff::Payload;
use gpui::{Bounds, Pixels, VisualTestContext};
use yebisu_parity::compose::SendFailure;

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

pub(super) fn paste_picture(cx: &mut VisualTestContext) {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    crate::handoff_clipboard::INJECTED
        .with(|slot| *slot.borrow_mut() = Some(Ok(Payload::Image(out.into_inner()))));
    tap(cx, "compose-paste");
    cx.run_until_parked();
}

/// The heights are what a docked keyboard leaves of an iPad mini and of an
/// 11-inch iPad on its side; the widths are Slide Over and Split View. The last
/// is the 11-inch iPad with the app's text at 200%.
#[gpui::test]
fn every_button_stays_on_the_screen_above_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, &"a line of text\n".repeat(40));
    for (photo, notice) in [(false, false), (true, false), (true, true)] {
        if photo && !notice {
            paste_picture(cx);
        }
        for (width, height) in [
            (1180., 380.),
            (1133., 340.),
            (590., 380.),
            (507., 380.),
            (375., 380.),
            (340., 420.),
            (597., 210.),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            if notice {
                view.update(cx, |this, cx| {
                    this.tell_compose_notice(SendFailure::MaybeSent.to_string(), cx);
                });
            }
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("compose-notice").is_some(), notice);
            let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
            for part in [
                "compose-close",
                "compose-discard",
                "compose-text",
                "compose-photo",
                "compose-screenshot",
                "compose-paste",
                "compose-dictate",
                "compose-return",
                "compose-send",
            ] {
                let drawn = bounds(cx, part);
                assert_eq!(
                    drawn.intersect(&window),
                    drawn,
                    "{part} at {width}x{height}, photo {photo}, notice {notice}"
                );
            }
        }
    }
}

/// The keyboard comes up under a long message, and goes down again.
#[gpui::test]
fn the_caret_stays_in_view_when_the_keyboard_comes_up(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, &"a line of text\n".repeat(11));
    for height in [380., 1000., 500., 340.] {
        cx.simulate_resize(size(px(1200.), px(height)));
        cx.run_until_parked();
        let caret = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                let end = field.composer().editor().len_utf16();
                field
                    .bounds_for_range(end..end, Bounds::default(), window, cx)
                    .unwrap_or_else(|| panic!("not painted"))
            })
        });
        let shown = bounds(cx, "compose-text");
        assert_eq!(caret.intersect(&shown), caret, "{height}");
    }
}

/// In a compact window the button is an icon. While photos go to the host a
/// tap on it stops them, so it must not look like the way to a new message.
#[gpui::test]
fn the_icon_says_when_a_tap_stops_the_upload(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    view.update(cx, |this, _| {
        this.shell.compose.host_files = Some(std::sync::Arc::new(
            |_: host_files::HostFile<'_>, stop: &std::sync::atomic::AtomicBool| {
                while !stop.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(SendFailure::Cancelled)
            },
        ));
    });
    cx.simulate_resize(size(px(340.), px(1000.)));
    open(&view, cx);
    paste_picture(cx);
    tap(cx, "compose-send");
    until(&view, cx, |this| this.compose_label() == "Cancel sending");
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-compose-cancel").is_some());
    // It is the only way to stop it, so nothing takes its place.
    cx.simulate_resize(size(px(230.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-compose-cancel").is_some());
    tap(cx, "shell-compose");
    settle(&view, cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-compose-cancel").is_none());
    assert!(view.read_with(cx, |this, _| this.compose_has_draft()));
}

#[gpui::test]
fn discard_frees_the_photos(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    open(&view, cx);
    paste_picture(cx);
    let held =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.shell.compose.photos.len());
    assert_eq!(held(cx), 1);
    tap(cx, "compose-close");
    assert_eq!(held(cx), 1, "the draft has it");
    open(&view, cx);
    tap(cx, "compose-discard");
    tap(cx, "compose-discard");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    assert_eq!(held(cx), 0);
}
