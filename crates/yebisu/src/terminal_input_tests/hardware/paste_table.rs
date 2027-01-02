//! Herdr 1: what reaches the host and what is pasted, for each kind of thing
//! on the clipboard.
use super::{
    file_paste::{Stored, host, notice, paste, text},
    window::{events, herdr1},
    *,
};
use crate::{
    clipboard_file::tests::Folder,
    handoff::pictures::HEIC_DECODER,
    handoff_clipboard::{
        board::Held,
        cases::{Expected, cases, decoded_heic},
    },
};
use sheprd_client::protocol::ClientMessage;
use std::time::{Duration, Instant};

/// The files that came over SSH since the last call.
fn taken(stored: &Stored) -> Vec<(String, Vec<u8>)> {
    std::mem::take(&mut *stored.lock().unwrap_or_else(|e| e.into_inner()))
}

#[gpui::test]
fn each_kind_of_clipboard_item_on_herdr_1(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx, receipts) = herdr1(cx, false);
    let stored = host(&view, cx, |_, _| Ok(()));
    HEIC_DECODER.with(|slot| slot.set(Some(decoded_heic)));
    for case in cases(&folder) {
        let what = case.what;
        let _held = Held::new(case.items);
        view.update(cx, |this, cx| {
            this.poll_paste_notice(Instant::now() + Duration::from_secs(60), cx);
        });
        paste(&view, cx, "cmd-v");
        // The host's own bridge takes a picture and pastes it there.
        let mut bridged = None;
        if matches!(case.expected, Expected::Picture(..)) {
            while bridged.is_none() {
                match receipts.recv_timeout(Duration::from_secs(5)) {
                    Ok(ClientMessage::ClipboardImage {
                        extension, data, ..
                    }) => {
                        assert_eq!(extension, "png", "{what}");
                        bridged = Some(data);
                    }
                    Ok(_) => {}
                    Err(error) => panic!("{what}: no picture: {error}"),
                }
            }
        }
        let pasted = events(&view, cx, &receipts);
        let sent = taken(&stored);
        let said = notice(&view, cx);
        match case.expected {
            Expected::Text(words) => {
                assert_eq!((sent, pasted), (vec![], vec![text(words)]), "{what}");
                assert_eq!(said, "", "{what}");
            }
            Expected::Picture(width, height) => {
                assert_eq!((sent, pasted), (vec![], vec![]), "{what}");
                assert_eq!(said, "", "{what}");
                let png = bridged.unwrap_or_default();
                let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                    .unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!((image.width(), image.height()), (width, height), "{what}");
            }
            Expected::Files(files) => {
                let path = |(_, name, _): &(_, &str, _)| format!("/tmp/y\\ b/{name}");
                let paths: Vec<_> = files.iter().map(path).collect();
                let files = files
                    .into_iter()
                    .map(|(_, name, bytes)| (name.to_owned(), bytes));
                assert_eq!(sent, files.collect::<Vec<_>>(), "{what}");
                assert_eq!(pasted, [text(&paths.join(" "))], "{what}");
                assert_eq!(said, "", "{what}");
            }
            Expected::Refused(reason) => {
                assert_eq!((sent, pasted), (vec![], vec![]), "{what}");
                assert_eq!(said, reason, "{what}");
            }
        }
    }
    HEIC_DECODER.with(|slot| slot.set(None));
}
