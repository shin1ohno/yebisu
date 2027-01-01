//! The clipboard says "picture" and holds none (docs/device-check.md, P8
//! step 5): the paste is refused with its reason, the host gets neither a
//! picture, a path nor what was typed behind the paste, and no file of this
//! machine is opened, whatever names one. The next paste works.
use crate::handoff_switch_tests::rig::{NEW, Rig, image, noise, png};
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

/// Pastes what was copied and types a word while the picture is looked at.
/// The reason is read before the terminal is polled again: the next output of
/// the host puts its own status in its place.
fn refused(rig: &mut Rig, id: &str, item: &'static str, reason: &'static str) {
    let gate = rig.hold_preparation();
    rig.menu(item);
    rig.commit("held-abc");
    gate.release();
    rig.cx.run_until_parked();
    let row = rig.row.clone();
    rig.view.read_with(rig.cx, |this, _| {
        let handoff = &this.handoff;
        let busy = handoff.preparing || handoff.workers != 0;
        assert!(!busy, "{id} {row}: still preparing");
        assert!(handoff.held.is_empty(), "{id} {row}: the word is kept");
    });
    assert_eq!(rig.said(reason), Ok(()), "{id} {row}: refused");
}

/// The host received the next paste and nothing else.
fn only_the_next_paste(rig: &mut Rig, item: &str, count: usize) {
    let terminal = if rig.core { "t1" } else { "w1:p1" };
    let before = rig.connections[0].received().len();
    let lines = rig.fresh(0, terminal, &count.to_string());
    let got = rig.connections[0].received();
    assert_eq!(got[before..], lines, "{item} {}", rig.row);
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
            whole[..whole.len() / 2].to_vec(),
            "Paste refused: image decode",
        ),
    ];
    let files = Files::new();
    for core in [false, true] {
        let mut rig = Rig::new(cx, core, &["a"]);
        rig.shows("a", if core { "t1" } else { "w1:p1" });
        let mut count = 0;
        for (name, bytes, reason) in &broken {
            for item in [PASTE, PASTE_IMAGE] {
                rig.row = format!("[{name}, {item}, Herdr 2 {core}]");
                let before = rig.connections[0].received();
                rig.copy(vec![image(bytes.clone())]);
                refused(&mut rig, "dc-log-p8/p8-5.6", item, reason);
                assert_eq!(
                    rig.connections[0].received(),
                    before,
                    "dc-log-p8/p8-5.8 {}",
                    rig.row
                );
                count += 1;
                only_the_next_paste(&mut rig, "dc-log-p8/p8-5.8", count);
            }
        }
        // Only Paste image: an ordinary Paste on this host takes the names of
        // copied files for text, which the iPad's own reader never does.
        for (file, last) in [
            (&files.picture, false),
            (&files.picture, true),
            (&files.pipe, false),
            (&files.pipe, true),
        ] {
            let name = file.display().to_string();
            rig.row = format!("[{name}, the picture entry last {last}, Herdr 2 {core}]");
            let mut entries = vec![
                image(name.clone().into_bytes()),
                ClipboardEntry::ExternalPaths(ExternalPaths([file.clone()].into_iter().collect())),
                ClipboardEntry::String(format!("file://{name}").into()),
            ];
            if last {
                entries.reverse();
            }
            rig.copy(entries);
            let watch = Watch::new(&files.pipe);
            refused(
                &mut rig,
                "dc-log-p8/p8-5.9",
                PASTE_IMAGE,
                "Paste refused: invalid image",
            );
            count += 1;
            only_the_next_paste(&mut rig, "dc-log-p8/p8-5.9", count);
            assert!(!watch.opened(), "dc-log-p8/p8-5.9 {}: opened", rig.row);
        }
    }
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
