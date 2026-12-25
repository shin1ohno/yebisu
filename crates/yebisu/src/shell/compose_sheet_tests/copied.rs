//! Copied files and TIFF pictures in a message: a picture is attached, and a
//! file has its place in the terminal.
use super::*;
use crate::clipboard_file::tests::{Folder, picture};
use crate::handoff_clipboard::board::{Held, Item, asked};
use gpui::{ClipboardEntry, ClipboardItem};

#[gpui::test]
fn a_message_takes_a_tiff_and_says_where_a_file_goes(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let path = folder.file("report.pdf", b"%PDF-1.7");
    let (view, cx, peer) = connected(cx, true);
    let field = open(&view, cx);
    cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
        gpui::ImageFormat::Tiff,
        picture(image::ImageFormat::Tiff),
    )));
    tap(cx, "compose-paste");
    let photos = |cx: &gpui::VisualTestContext| {
        field.read_with(cx, |field, _| field.composer().view().photos.len())
    };
    assert_eq!(photos(cx), 1);
    assert!(cx.debug_bounds("compose-thumbnail-0").is_some());
    let paths = gpui::ExternalPaths([path].into_iter().collect());
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::ExternalPaths(paths.clone())],
    });
    tap(cx, "compose-paste");
    assert_eq!((photos(cx), text(&view, cx)), (1, String::new()));
    let notice = view.read_with(cx, |this, _| {
        this.shell
            .compose
            .open
            .as_ref()
            .and_then(|open| open.notice.clone())
    });
    assert_eq!(
        notice.as_deref(),
        Some(crate::terminal_controls::clipboard::NO_FILES)
    );
    // Its name beside it is text, which a message takes.
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![
            ClipboardEntry::String("report.pdf".to_owned().into()),
            ClipboardEntry::ExternalPaths(paths),
        ],
    });
    tap(cx, "compose-paste");
    assert_eq!(text(&view, cx), "report.pdf");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

/// iPadOS downloads a file from iCloud when it is asked for one, which a
/// message has no use for.
#[gpui::test]
fn a_message_asks_the_ipad_for_no_file(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, true);
    open(&view, cx);
    let _held = Held::new(vec![Item {
        types: vec![("com.adobe.pdf", Vec::new())],
        ..Item::default()
    }]);
    tap(cx, "compose-paste");
    let notice = view.read_with(cx, |this, _| {
        let open = this.shell.compose.open.as_ref();
        open.and_then(|open| open.notice.clone())
    });
    assert_eq!(
        notice.as_deref(),
        Some(crate::terminal_controls::clipboard::NO_FILES)
    );
    assert_eq!(asked(), 0);
    assert_eq!(peer.received(&view, cx), [""; 0]);
}
