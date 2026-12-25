//! #1867, #47: a copied file on Herdr 1. Its own bridge takes pictures only,
//! so files go to the host as the photos of a message do, and the paste is
//! their paths. The Herdr 2 half is in `core/file_paste_tests.rs`.
use super::*;
use crate::{
    app::Smoke,
    handoff::files::tests::{Folder, picture},
    shell::compose_sheet::host_files::HostFile,
};
use gpui::{ClipboardEntry, ClipboardItem, Entity, VisualTestContext};
use sheprd_client::protocol::ClientMessage;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use window::{events, herdr1, keystroke, lift, press};
use yebisu_parity::compose::SendFailure;

type Stored = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

fn copy(cx: &mut VisualTestContext, paths: &[PathBuf]) {
    let paths = gpui::ExternalPaths(paths.iter().cloned().collect());
    let entries = vec![
        ClipboardEntry::String("the names".to_owned().into()),
        ClipboardEntry::ExternalPaths(paths),
    ];
    cx.write_to_clipboard(ClipboardItem { entries });
}

fn paste(view: &Entity<Smoke>, cx: &mut VisualTestContext, chord: &'static str) {
    let key = keystroke(chord, None);
    press(view, cx, key.clone(), false);
    lift(cx, key);
}

/// Stands for SSH: keeps each file, then does what `then` says.
fn host(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    then: impl Fn(usize, &AtomicBool) -> Result<(), SendFailure> + Send + Sync + 'static,
) -> Stored {
    let stored = Stored::default();
    let seen = stored.clone();
    view.update(cx, |this, _| {
        this.shell.compose.host_files = Some(Arc::new(move |file: HostFile<'_>, stop| {
            let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
            seen.push((file.name.to_owned(), file.bytes.to_vec()));
            then(seen.len(), stop).map(|()| format!("/tmp/y b/{}", file.name))
        }));
    });
    stored
}

fn names(stored: &Stored) -> Vec<String> {
    let stored = stored.lock().unwrap_or_else(|e| e.into_inner());
    stored.iter().map(|(name, _)| name.clone()).collect()
}

fn status(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| this.notifications.visible_status().to_owned())
}

fn text(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Paste(text.into())
}

#[gpui::test]
fn issue_1867_copied_files_are_uploaded_and_their_paths_pasted(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let pdf = folder.file("report 1.pdf", b"%PDF-1.7\n%%x");
    let note = folder.file("メモ.txt", b"note");
    let (view, cx, receipts) = herdr1(cx, false);
    let stored = host(&view, cx, |_, _| Ok(()));
    copy(cx, std::slice::from_ref(&pdf));
    // The focused pane runs Claude, so Control-V is a paste.
    for chord in ["cmd-v", "cmd-shift-v", "ctrl-v"] {
        paste(&view, cx, chord);
        assert_eq!(
            events(&view, cx, &receipts),
            [text("/tmp/y\\ b/file-1.pdf")],
            "{chord}"
        );
    }
    copy(cx, &[pdf, note]);
    paste(&view, cx, "cmd-v");
    assert_eq!(
        events(&view, cx, &receipts),
        [text("/tmp/y\\ b/file-1.pdf /tmp/y\\ b/file-2.txt")]
    );
    let stored = stored.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(stored[0].1, b"%PDF-1.7\n%%x");
    assert_eq!(stored[4], ("file-2.txt".into(), b"note".to_vec()));
}

#[gpui::test]
fn issue_47_one_copied_tiff_goes_over_herdr_1s_own_bridge(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let file = folder.file("shot.tiff", &picture(image::ImageFormat::Tiff));
    let (view, cx, receipts) = herdr1(cx, false);
    let stored = host(&view, cx, |_, _| Ok(()));
    while receipts.try_recv().is_ok() {}
    copy(cx, &[file]);
    paste(&view, cx, "cmd-v");
    let image = loop {
        match receipts.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(ClientMessage::ClipboardImage {
                extension, data, ..
            }) => break (extension, data),
            Ok(_) => {}
            Err(error) => panic!("no picture: {error}"),
        }
    };
    assert_eq!(image.0, "png");
    let image = image::load_from_memory_with_format(&image.1, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((image.width(), image.height()), (24, 32));
    assert!(names(&stored).is_empty());
}

#[gpui::test]
fn a_host_that_takes_no_files_gets_no_paste(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a.txt", b"a"), folder.file("b.txt", b"b")];
    let (view, cx, receipts) = herdr1(cx, false);
    copy(cx, &paths);
    paste(&view, cx, "cmd-v");
    assert_eq!(status(&view, cx), "Paste failed: this host takes no files");
    let stored = host(&view, cx, |count, _| {
        if count == 1 {
            Ok(())
        } else {
            Err(SendFailure::Upload)
        }
    });
    paste(&view, cx, "cmd-v");
    assert_eq!(names(&stored), ["file-1.txt", "file-2.txt"]);
    assert_eq!(
        status(&view, cx),
        "Paste failed: the host took no file over SSH"
    );
    assert_eq!(events(&view, cx, &receipts), []);
}

/// The paste is cancelled, or another pane or program takes the terminal's
/// place, while the first file is on its way.
#[gpui::test]
fn a_file_paste_that_lost_its_terminal_pastes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a.txt", b"a"), folder.file("b.txt", b"b")];
    for way in ["cancel", "boot", "reading"] {
        let (view, cx, receipts) = herdr1(cx, false);
        let (inbox, stop) = view.read_with(cx, |this, _| {
            (
                this.terminal.link.inbox.clone(),
                Arc::new(Mutex::new(None::<Arc<AtomicBool>>)),
            )
        });
        let (cancel, held) = (stop.clone(), inbox.clone());
        let old = held.lock().map(|live| live.snapshot.clone()).ok().flatten();
        let stored = host(&view, cx, move |_, flag| {
            let set = Ordering::Release;
            if way == "cancel" {
                // As `Handoff::cancel` does from the UI thread.
                let paste = cancel.lock().unwrap_or_else(|e| e.into_inner());
                paste
                    .as_ref()
                    .unwrap_or_else(|| panic!("no flag"))
                    .store(true, set);
                assert!(flag.load(Ordering::Acquire));
            } else {
                // The upload holds no lock of the UI.
                let mut live = held.try_lock().unwrap_or_else(|e| panic!("{e}"));
                live.snapshot = None;
            }
            Ok(())
        });
        copy(cx, &paths);
        let (records, recorded) = std::sync::mpsc::sync_channel(1 << 12);
        view.update(cx, |this, cx| {
            this.observation = crate::observation::Observation::injected(records);
            this.terminal.size = None;
            this.start_paste(false, cx);
            assert!(this.handoff.preparing, "{}", this.terminal.live.status);
            *stop.lock().unwrap_or_else(|e| e.into_inner()) = this.handoff.stop.clone();
            if way == "reading" {
                this.handoff.cancel();
                let stop = stop.lock().unwrap_or_else(|e| e.into_inner());
                // What an upload under way looks at.
                assert!(
                    stop.as_ref()
                        .is_some_and(|stop| stop.load(Ordering::Acquire))
                );
            }
        });
        cx.run_until_parked();
        let expected: &[&str] = match way {
            "cancel" => &["file-1.txt"],
            "boot" => &["file-1.txt", "file-2.txt"],
            _ => &[],
        };
        assert_eq!(names(&stored), expected, "{way}");
        // Refused before it left, not taken back in time.
        let result = recorded
            .try_iter()
            .find(|record| record["kind"] == "p8-paste-result")
            .unwrap_or_else(|| panic!("{way}: no result"));
        assert!(result["result"]["Err"].is_string(), "{way}: {result}");
        if let Ok(mut live) = inbox.lock() {
            live.snapshot = old;
        }
        assert_eq!(view.read_with(cx, |this, _| this.handoff.workers), 0);
        assert_eq!(events(&view, cx, &receipts), [], "{way}");
    }
}

/// Herdr 1 holds the place of a paste for a minute. The files that are left
/// are of no use after it.
#[gpui::test]
fn a_file_paste_that_lost_its_place_sends_no_further_file(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a.txt", b"a"), folder.file("b.txt", b"b")];
    let (view, cx, receipts) = herdr1(cx, false);
    let place = Arc::new(Mutex::new(None));
    let taken = place.clone();
    let stored = host(&view, cx, move |_, _| {
        let place: &Mutex<Option<sheprd_client::clipboard::ClipboardImageCancellation>> = &taken;
        if let Some(place) = place.lock().unwrap_or_else(|e| e.into_inner()).take() {
            place.cancel();
        }
        Ok(())
    });
    copy(cx, &paths);
    view.update(cx, |this, cx| {
        this.terminal.size = None;
        this.start_paste(false, cx);
        *place.lock().unwrap_or_else(|e| e.into_inner()) = this.handoff.cancellation.take();
    });
    cx.run_until_parked();
    assert_eq!(names(&stored), ["file-1.txt"]);
    assert_eq!(status(&view, cx), "Paste failed: the upload took too long");
    assert_eq!(events(&view, cx, &receipts), []);
}

#[gpui::test]
fn a_file_that_still_comes_is_waited_for_no_longer_than_its_paste(cx: &mut TestAppContext) {
    let (view, cx, _receipts) = herdr1(cx, false);
    for cancelled in [false, true] {
        cx.write_to_clipboard(ClipboardItem { entries: vec![] });
        let stopped = crate::handoff::files::tests::coming();
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.start_paste(false, cx);
            assert_eq!(this.handoff.workers, 1, "{}", this.terminal.live.status);
            if cancelled {
                this.handoff.cancel();
            }
        });
        cx.run_until_parked();
        assert_eq!(stopped.load(Ordering::Acquire), cancelled);
    }
}
