//! The clipboard says "picture" and holds none (docs/device-check.md, P8
//! step 5): the paste is refused with its reason, the host gets neither a
//! picture, a path nor what was typed behind the paste, and no file of this
//! machine is opened, whatever names one. The next paste works.
use crate::handoff_switch_tests::rig::{NEW, Rig, image, noise, png};
use ::image::ImageFormat;
use gpui::{ClipboardEntry, ExternalPaths, TestAppContext};
use std::{
    fs::OpenOptions,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

const PASTE: &str = "shell-overflow-item-Paste";
const PASTE_IMAGE: &str = "shell-overflow-item-Paste image";

/// What is wrong, by item, over every case.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    fn check(&mut self, item: &str, row: &str, holds: bool, wrong: &str) {
        if !holds {
            self.0.push(format!("dc-log-p8/{item} {row}: {wrong}"));
        }
    }

    /// Pastes what was copied and types a word while the picture is looked at.
    /// The reason is read on the screen, also after the host's next update.
    fn refused(&mut self, rig: &mut Rig, item: &str, by: &'static str, reason: &'static str) {
        let gate = rig.hold_preparation();
        rig.menu(by);
        rig.commit("held-abc");
        gate.release();
        rig.cx.run_until_parked();
        let (busy, kept) = rig.view.read_with(rig.cx, |this, _| {
            let handoff = &this.handoff;
            let busy = handoff.preparing || handoff.workers != 0;
            (busy, !handoff.held.is_empty())
        });
        self.check(item, &rig.row, !busy, "still preparing");
        self.check(item, &rig.row, !kept, "the word is kept");
        for when in ["at once", "after the host's update"] {
            if let Err(said) = rig.said(reason) {
                let wrong = format!("not refused, {when}: {said}");
                self.check(item, &rig.row, false, &wrong);
            }
            rig.host_speaks();
        }
    }

    /// The next paste works, and the host received nothing else since `before`.
    fn only_the_next_paste(&mut self, rig: &mut Rig, item: &str, before: usize) {
        let terminal = if rig.core { "t1" } else { "w1:p1" };
        // A name of its own, so that the end of an earlier paste ends nothing.
        let lines = rig.fresh(0, terminal, &format!("after-{before}"));
        let got = rig.connections[0].received().split_off(before);
        let wrong = format!("the host got {got:?} for {lines:?}");
        self.check(item, &rig.row, got == lines, &wrong);
    }
}

fn encoded(png: &[u8], format: ImageFormat) -> Vec<u8> {
    let picture = ::image::load_from_memory(png).unwrap_or_else(|e| panic!("{e}"));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, format)
        .unwrap_or_else(|e| panic!("{format:?}: {e}"));
    bytes.into_inner()
}

fn half(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.truncate(bytes.len() / 2);
    bytes
}

#[gpui::test]
fn a_refused_image_sends_nothing_and_opens_no_file(cx: &mut TestAppContext) {
    let whole = noise(64, 64);
    let broken = [
        (
            "no picture at all",
            b"no picture at all".to_vec(),
            "Paste refused: invalid image",
        ),
        (
            "half a picture",
            half(whole.clone()),
            "Paste refused: image decode",
        ),
        (
            "half a GIF",
            half(encoded(&whole, ImageFormat::Gif)),
            "Paste refused: image decode",
        ),
        (
            "half a WebP",
            half(encoded(&whole, ImageFormat::WebP)),
            "Paste refused: image decode",
        ),
        // Its decoder would fill the rest with grey and say nothing.
        (
            "half a JPEG",
            half(encoded(&whole, ImageFormat::Jpeg)),
            "Paste refused: image decode",
        ),
    ];
    let files = Files::new();
    let mut report = Report::default();
    for core in [false, true] {
        let mut rig = Rig::new(cx, core, &["a"]);
        let herdr = if core { "Herdr 2" } else { "Herdr 1" };
        rig.shows("a", if core { "t1" } else { "w1:p1" });
        for (name, bytes, reason) in &broken {
            for by in [PASTE, PASTE_IMAGE] {
                rig.row = format!("[{name}, {by}, {herdr}]");
                let before = rig.connections[0].received().len();
                rig.copy(vec![image(bytes.clone())]);
                report.refused(&mut rig, "p8-5.6", by, reason);
                report.only_the_next_paste(&mut rig, "p8-5.8", before);
            }
        }
        // Only Paste image: an ordinary Paste on this host takes the names of
        // copied files for text, which the iPad's own reader never does.
        for (kind, file, last) in [
            ("a picture", &files.picture, false),
            ("a picture", &files.picture, true),
            ("a pipe", &files.pipe, false),
            ("a pipe", &files.pipe, true),
        ] {
            let order = if last { "last" } else { "first" };
            rig.row = format!("[the name of {kind} {order}, {herdr}]");
            let name = file.display().to_string();
            let mut entries = vec![
                image(name.clone().into_bytes()),
                ClipboardEntry::ExternalPaths(ExternalPaths([file.clone()].into_iter().collect())),
                ClipboardEntry::String(format!("file://{name}").into()),
            ];
            if last {
                entries.reverse();
            }
            let before = rig.connections[0].received().len();
            rig.copy(entries);
            let watch = Watch::new(&files.pipe);
            let reason = "Paste refused: invalid image";
            report.refused(&mut rig, "p8-5.9", PASTE_IMAGE, reason);
            report.only_the_next_paste(&mut rig, "p8-5.9", before);
            let opened = watch.opened();
            report.check("p8-5.9", &rig.row, !opened, "the pipe was opened");
        }
    }
    assert!(report.0.is_empty(), "\n{}", report.0.join("\n"));
    // The watch does notice a reader.
    let watch = Watch::new(&files.pipe);
    std::fs::read(&files.pipe).unwrap_or_else(|e| panic!("pipe: {e}"));
    assert!(watch.opened(), "dc-log-p8/p8-5.9: the watch sees nothing");
}

/// A picture and a named pipe that a paste could be led to.
struct Files {
    folder: PathBuf,
    picture: PathBuf,
    pipe: PathBuf,
}

impl Files {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("yebisu-refusal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("folder: {e}"));
        let (picture, pipe) = (folder.join("picture.png"), folder.join("pipe.png"));
        std::fs::write(&picture, png(NEW)).unwrap_or_else(|e| panic!("picture: {e}"));
        let made = Command::new("mkfifo").arg(&pipe).status();
        assert!(made.is_ok_and(|status| status.success()), "mkfifo");
        Self {
            folder,
            picture,
            pipe,
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Notices whoever opens the pipe for reading, and lets that reader go on: it
/// waits for a writer, and a writer that does not wait is refused (ENXIO) as
/// long as nobody reads.
struct Watch {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<bool>,
}

impl Watch {
    fn new(pipe: &Path) -> Self {
        const DO_NOT_WAIT: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 4 };
        const ENXIO: i32 = 6;
        let (stop, pipe) = (Arc::new(AtomicBool::new(false)), pipe.to_owned());
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            loop {
                let last = stopped.load(Ordering::Acquire);
                match OpenOptions::new()
                    .write(true)
                    .custom_flags(DO_NOT_WAIT)
                    .open(&pipe)
                {
                    Ok(_) => return true,
                    Err(error) => assert_eq!(error.raw_os_error(), Some(ENXIO), "{error}"),
                }
                if last {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Self { stop, thread }
    }

    fn opened(self) -> bool {
        self.stop.store(true, Ordering::Release);
        self.thread.join().unwrap_or_else(|_| panic!("the watch"))
    }
}
