//! A copied file on Herdr 2: it goes to the host first, and the paste is its
//! path there. The Herdr 1 half is in `terminal_input_tests/hardware/file_paste.rs`.
use super::{
    cancellations::{preparation_gate, trigger},
    *,
};
use crate::{
    clipboard_file::{
        Refused,
        tests::{Folder, heic, missing, picture},
    },
    handoff::pictures::HEIC_DECODER,
};
use std::path::PathBuf;

const PDF: &[u8] = b"%PDF-1.7\n%%x";

/// Copies files as a file manager does: beside them their names as text, and
/// a small picture of the first.
fn copy(cx: &mut TestAppContext, paths: &[PathBuf], alone: bool) {
    let mut entries = Vec::new();
    if !alone {
        entries.push(ClipboardEntry::String("the names".to_owned().into()));
        entries.push(ClipboardEntry::Image(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            png(),
        )));
    }
    entries.push(ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
        paths.iter().cloned().collect(),
    )));
    cx.write_to_clipboard(ClipboardItem { entries });
}

fn sent(probe: &Probe) -> Vec<(String, Vec<u8>)> {
    let state = probe.lock();
    let one = |put: &serde_json::Value| {
        let name = put["request"]["params"]["name"].as_str().map(str::to_owned);
        let bytes = serde_json::from_value(put["bytes"].clone());
        (
            name.unwrap_or_else(|| panic!("name")),
            bytes.unwrap_or_else(|e| panic!("bytes: {e}")),
        )
    };
    state.puts.iter().map(one).collect()
}

fn notice(view: &Entity<Smoke>, cx: &mut TestAppContext) -> String {
    view.read_with(cx, |this, _| {
        this.paste_notice_text().unwrap_or_default().to_owned()
    })
}

#[gpui::test]
fn issue_1867_a_copied_file_is_uploaded_and_its_path_pasted(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let path = folder.file("report 1.pdf", PDF);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe {
        bracketed: true,
        ..Probe::default()
    };
    connect(&view, cx, probe.clone(), Control::default(), "file-host");
    let mut done = 0;
    for alone in [true, false] {
        // Paste, and Paste image, which pastes what there is.
        for image_only in [false, true] {
            copy(cx, std::slice::from_ref(&path), alone);
            admit(&view, cx, image_only);
            wait(&view, cx, |this| {
                this.handoff.workers == 0 && probe.lock().inputs.len() > done
            });
            assert_eq!(
                sent(&probe)[done..],
                [("report 1.pdf".into(), PDF.to_vec())]
            );
            let pasted = format!("\u{1b}[200~/state\\ with\\ space/paste-{done}.png\u{1b}[201~");
            assert_eq!(inputs(&probe)[done..], [pasted.into_bytes()]);
            done += 1;
        }
    }
    assert_eq!(notice(&view, cx), "");
}

#[gpui::test]
fn issue_1867_several_files_are_one_paste_of_their_paths(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [
        folder.file("報告 書\n1.pdf", PDF),
        folder.file("photo.tiff", &picture(image::ImageFormat::Tiff)),
        folder.file("-rf", b"flags"),
    ];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "files-host");
    copy(cx, &paths, false);
    admit(&view, cx, false);
    key(&view, cx, "typed");
    wait(&view, cx, |_| probe.lock().inputs.len() == 2);
    let path = |index: usize| format!("/state\\ with\\ space/paste-{index}.png");
    assert_eq!(
        inputs(&probe),
        [
            format!("{} {} {}", path(0), path(1), path(2)).into_bytes(),
            b"typed".to_vec()
        ]
    );
    let sent = sent(&probe);
    let names: Vec<_> = sent.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["報告 書1.pdf", "photo.png", "-rf"]);
    assert_eq!(
        image::guess_format(&sent[1].1).ok(),
        Some(image::ImageFormat::Png)
    );
}

/// A picture that the clipboard has only as TIFF or HEIC.
#[gpui::test]
fn issue_47_a_tiff_or_heic_picture_is_pasted_as_png(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "tiff-host");
    // The iPad decodes HEIC. This stands for it; the choice and the way after
    // it are the real ones.
    HEIC_DECODER.with(|slot| slot.set(Some(|_| Ok(picture(image::ImageFormat::Jpeg)))));
    for kind in 0..3 {
        match kind {
            0 => cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
                gpui::ImageFormat::Tiff,
                picture(image::ImageFormat::Tiff),
            ))),
            1 => crate::handoff_clipboard::INJECTED.with(|slot| {
                cx.write_to_clipboard(ClipboardItem { entries: vec![] });
                *slot.borrow_mut() = Some(Ok(Payload::Image(heic(24, 32))));
            }),
            _ => copy(cx, &[folder.file("IMG_1.HEIC", &heic(24, 32))], true),
        }
        admit(&view, cx, false);
        wait(&view, cx, |this| {
            this.handoff.workers == 0 && probe.lock().inputs.len() > kind
        });
        let (name, bytes) = sent(&probe).remove(kind);
        assert_eq!(name, "paste.png");
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .unwrap_or_else(|e| panic!("kind {kind}: {e}"));
        assert_eq!((image.width(), image.height()), (24, 32));
    }
    HEIC_DECODER.with(|slot| slot.set(None));
}

#[gpui::test]
fn a_file_that_cannot_be_read_uploads_and_pastes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let good = folder.file("good.txt", b"good");
    let docs = folder.path("docs");
    std::fs::create_dir(&docs).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "refuse-host");
    for (paths, reason) in [
        (
            vec![folder.path("gone")],
            "Paste refused: gone is not downloaded, or is no file",
        ),
        (vec![good.clone(), docs], "Paste refused: docs is a folder"),
    ] {
        copy(cx, &paths, false);
        admit(&view, cx, false);
        key(&view, cx, "discard");
        wait(&view, cx, |this| this.handoff.workers == 0);
        // The status line of the terminal says something else soon.
        view.update(cx, |this, _| this.terminal.live.status = "Connected".into());
        assert_eq!(notice(&view, cx), reason);
    }
    assert!(probe.lock().puts.is_empty());
    assert!(inputs(&probe).is_empty());
    // The next paste is free to go.
    copy(cx, &[good], true);
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().inputs.len() == 1);
}

#[gpui::test]
fn a_second_file_that_the_host_refuses_pastes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a", b"a"), folder.file("b", b"b")];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    let refused = json!({"error":{"code":-32000,"message":"disk full"}});
    probe
        .lock()
        .replies
        .extend([Some(json!({"path":"/a","bytes":1})), Some(refused)]);
    connect(&view, cx, probe.clone(), Control::default(), "full-host");
    copy(cx, &paths, true);
    admit(&view, cx, false);
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert_eq!(probe.lock().puts.len(), 2);
    assert!(inputs(&probe).is_empty());
    assert_eq!(
        notice(&view, cx),
        "b: disk full (1 of 2 files sent, none pasted)"
    );
}

/// Every way that ends a picture paste ends one of files: while they are
/// read, and while the first is on its way. The second is not sent then.
#[gpui::test]
fn a_cancelled_file_paste_pastes_nothing_and_sends_no_more(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a", b"a"), folder.file("b", b"b")];
    for reading in [true, false] {
        for mode in 0..10 {
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let probe = Probe::default();
            probe.lock().replies.push_back(None);
            connect(&view, cx, probe.clone(), Control::default(), "cancel-host");
            let gate = reading.then(|| preparation_gate(&view, cx));
            copy(cx, &paths, false);
            admit(&view, cx, false);
            if reading {
                cx.run_until_parked();
            } else {
                wait(&view, cx, |_| probe.lock().puts.len() == 1);
            }
            trigger(&view, cx, mode);
            if let Some(gate) = gate {
                let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
                gate.0 = true;
                if let Some(waker) = gate.1.take() {
                    waker.wake();
                }
            } else {
                release(&probe, 0);
            }
            wait(&view, cx, |this| this.handoff.workers == 0);
            assert!(inputs(&probe).is_empty(), "reading {reading}, way {mode}");
            assert_eq!(probe.lock().puts.len(), usize::from(!reading));
        }
    }
}

#[gpui::test]
fn a_file_that_still_comes_is_waited_for_no_longer_than_its_paste(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "late-host");
    for cancelled in [false, true] {
        let (_held, stopped) = missing(Refused::Cloud);
        view.update(cx, |this, cx| {
            this.start_paste(false, cx);
            assert_eq!(this.handoff.workers, 1, "{}", this.terminal.live.status);
            if cancelled {
                this.handoff.cancel();
            }
        });
        wait(&view, cx, |this| this.handoff.workers == 0);
        assert_eq!(stopped.load(Ordering::Acquire), cancelled);
    }
}

/// A slow link takes longer for three files than one file may take.
#[gpui::test]
fn each_file_has_its_own_time_to_arrive(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = ["a", "b", "c"].map(|name| folder.file(name, b"x"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.extend([None, None, None]);
    connect(&view, cx, probe.clone(), Control::default(), "slow-host");
    copy(cx, &paths, true);
    let one = Duration::from_secs(2);
    view.update(cx, |this, _| this.handoff.core_timeout = Some(one));
    admit(&view, cx, false);
    for index in 0..3 {
        wait(&view, cx, |_| probe.lock().puts.len() == index + 1);
        std::thread::sleep(one / 2);
        release(&probe, index);
    }
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert_eq!(notice(&view, cx), "");
    wait(&view, cx, |_| probe.lock().inputs.len() == 1);
}

/// The host stored less than it was sent, for example on a full disk.
#[gpui::test]
fn a_file_that_the_host_cut_is_not_pasted(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let paths = [folder.file("a", b"a"), folder.file("b", b"bb")];
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.extend([
        Some(json!({"path":"/a","bytes":1})),
        Some(json!({"path":"/b","bytes":1})),
    ]);
    connect(&view, cx, probe.clone(), Control::default(), "cut-host");
    copy(cx, &paths, true);
    admit(&view, cx, false);
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert!(inputs(&probe).is_empty());
    assert_eq!(notice(&view, cx), "Paste failed: unexpected host answer");
}

/// The connection's worker looks once more, for a change that the UI has not
/// seen yet. A sheet that opened in between ends a paste too.
#[test]
fn files_go_only_to_the_very_place_that_they_were_pasted_in() {
    use crate::{core::Render, terminal_input::Destination};
    let place = |generation, epoch, boot: &str, pane: &str| Destination {
        generation,
        epoch,
        boot: boot.into(),
        target: crate::terminal::InputTarget::Pane(pane.into()),
    };
    let then = place(1, 1, "boot", "a");
    assert!(Render::Paths.takes(&then, &then));
    for now in [
        place(2, 1, "boot", "a"),
        place(1, 2, "boot", "a"),
        place(1, 1, "other", "a"),
        place(1, 1, "boot", "b"),
    ] {
        assert!(!Render::Paths.takes(&now, &then), "{now:?}");
    }
}
