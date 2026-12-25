//! #1867, #47: a copied file on Herdr 1. Its own bridge takes pictures only,
//! so files go to the host as the photos of a message do, and the paste is
//! their paths. The Herdr 2 half is in `core/file_paste_tests.rs`.
use super::*;
use crate::{
    app::Smoke,
    clipboard_file::{
        Refused,
        tests::{Folder, missing, picture},
    },
    shell::compose_sheet::host_files::HostFile,
};
use gpui::{ClipboardEntry, ClipboardItem, Entity, VisualTestContext};
use sheprd_client::protocol::{ClientClipboardImageTarget, ClientMessage};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use window::{events, herdr1, keystroke, lift, press};
use yebisu_parity::compose::SendFailure;

pub(super) type Stored = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

fn copy(cx: &mut VisualTestContext, paths: &[PathBuf]) {
    let paths = gpui::ExternalPaths(paths.iter().cloned().collect());
    let entries = vec![
        ClipboardEntry::String("the names".to_owned().into()),
        ClipboardEntry::ExternalPaths(paths),
    ];
    cx.write_to_clipboard(ClipboardItem { entries });
}

pub(super) fn paste(view: &Entity<Smoke>, cx: &mut VisualTestContext, chord: &'static str) {
    let key = keystroke(chord, None);
    press(view, cx, key.clone(), false);
    lift(cx, key);
}

/// Stands for SSH: keeps each file, then does what `then` says.
pub(super) fn host(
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

pub(super) fn notice(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| {
        this.paste_notice_text().unwrap_or_default().to_owned()
    })
}

pub(super) fn text(text: &str) -> ClientPaneInputEvent {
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
        match receipts.recv_timeout(Duration::from_secs(5)) {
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
    assert_eq!(notice(&view, cx), "Paste failed: this host takes no files");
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
        notice(&view, cx),
        "b.txt: Paste failed: the host took no file over SSH (1 of 2 files sent, none pasted)"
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
        let said = notice(&view, cx);
        assert_eq!(said, crate::clipboard_file::CANCELLED, "{way}");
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

/// Herdr 1's connection holds the place of a paste for a minute, and all that
/// follows it waits. Ten files over a slow link take longer, so the place is
/// taken when the last of them is on the host.
#[gpui::test]
fn files_hold_no_place_in_the_line_while_they_are_sent(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths: Vec<_> = (0..10)
        .map(|index| folder.file(format!("{index}.txt"), b"a"))
        .collect();
    let (view, cx, receipts) = herdr1(cx, false);
    let handle = view.read_with(cx, |this, _| this.terminal.link.handle.clone());
    let handle = handle.unwrap_or_else(|| panic!("no handle"));
    let (seen, passed) = std::sync::mpsc::channel();
    let stored = host(&view, cx, move |count, _| {
        if count == 10 {
            // It gets through at once when nothing is in the line before it.
            let target = ClientClipboardImageTarget::Pane("w1:p1".into());
            let boot = "boot-v1";
            let place = handle
                .reserve_clipboard_input(boot, target)
                .unwrap_or_else(|e| panic!("{e}"));
            let done = place.cancellation_handle();
            place
                .complete_input(text("between"))
                .unwrap_or_else(|e| panic!("{e}"));
            let end = Instant::now() + Duration::from_secs(5);
            while !done.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = seen.send(done.is_finished());
        }
        Ok(())
    });
    copy(cx, &paths);
    paste(&view, cx, "cmd-v");
    assert_eq!(passed.try_recv(), Ok(true));
    assert_eq!(names(&stored).len(), 10);
    let all: Vec<_> = (1..=10)
        .map(|n| format!("/tmp/y\\ b/file-{n}.txt"))
        .collect();
    assert_eq!(
        events(&view, cx, &receipts),
        [text("between"), text(&all.join(" "))]
    );
}

#[gpui::test]
fn a_file_that_still_comes_is_waited_for_no_longer_than_its_paste(cx: &mut TestAppContext) {
    let (view, cx, _receipts) = herdr1(cx, false);
    for cancelled in [false, true] {
        let (_held, stopped) = missing(Refused::Cloud);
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

/// A selection, the background or a link that goes away while they are read,
/// with keys typed behind the paste. The next Paste works.
#[gpui::test]
fn files_of_a_terminal_that_was_left_are_not_sent(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a.txt", b"a"), folder.file("b.txt", b"b")];
    for way in ["select", "background", "link"] {
        let (view, cx, receipts) = herdr1(cx, false);
        let stored = host(&view, cx, |_, _| Ok(()));
        copy(cx, &paths);
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.start_paste(false, cx);
            assert!(this.handoff.preparing, "{}", this.terminal.live.status);
            match way {
                "select" => this.toggle_selection(),
                "background" => this.lifecycle(gpui::AppLifecyclePhase::Background, cx),
                _ => this.terminal.link.handle = None,
            }
        });
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.handoff.workers, 0, "{way}");
            assert!(!this.handoff.preparing && this.handoff.held.is_empty());
        });
        assert_ne!(notice(&view, cx), "", "{way}: no word");
        if way == "select" {
            assert!(names(&stored).is_empty());
            view.update(cx, |this, _| this.toggle_selection());
            paste(&view, cx, "cmd-v");
            assert_eq!(
                events(&view, cx, &receipts),
                [text("/tmp/y\\ b/file-1.txt /tmp/y\\ b/file-2.txt")]
            );
        } else {
            let pasted = |message| matches!(message, ClientMessage::ClientShellPaneInput { .. });
            assert!(!receipts.try_iter().any(pasted), "{way}");
        }
    }
}

#[gpui::test]
fn a_second_paste_of_files_is_refused_and_the_keys_keep_their_order(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx, receipts) = herdr1(cx, false);
    let stored = host(&view, cx, |_, _| Ok(()));
    copy(cx, &[folder.file("a.txt", b"a")]);
    view.update(cx, |this, cx| {
        this.terminal.size = None;
        this.start_paste(false, cx);
        let stamp = this.handoff.stamp.clone();
        let destination = stamp.unwrap_or_else(|| panic!("stamp")).destination;
        let mut key = |event| {
            let destination = destination.clone();
            this.send_terminal(GeneratedInput { destination, event })
        };
        assert!(key(text("one")));
        assert!(key(text("two")));
        this.start_paste(false, cx);
        assert_eq!(
            this.paste_notice_text(),
            Some("Paste refused: the one before is not finished")
        );
    });
    cx.run_until_parked();
    assert_eq!(names(&stored), ["file-1.txt"]);
    assert_eq!(
        events(&view, cx, &receipts),
        [text("/tmp/y\\ b/file-1.txt"), text("one"), text("two")]
    );
}
