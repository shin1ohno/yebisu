//! A file copied in another app, pasted into a Herdr 2 terminal.
use super::*;

pub(super) struct Copied(std::path::PathBuf);

impl Copied {
    /// Copies a file as the Files app does: no text and no picture with it.
    pub(super) fn new(cx: &mut TestAppContext, name: &str, bytes: &[u8]) -> Self {
        // Two tests of one process may copy files of the same name.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let place = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("yebisu-{name}-{}-{place}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let copied = Self(folder);
        std::fs::write(copied.path(name), bytes).unwrap_or_else(|e| panic!("{e}"));
        copied.copy(cx, &[name], None);
        copied
    }

    pub(super) fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }

    pub(super) fn copy(&self, cx: &mut TestAppContext, names: &[&str], text: Option<&str>) {
        let paths = gpui::ExternalPaths(names.iter().map(|name| self.path(name)).collect());
        let text = text.map(|text| ClipboardEntry::String(text.to_owned().into()));
        let entries = std::iter::once(ClipboardEntry::ExternalPaths(paths))
            .chain(text)
            .collect();
        cx.write_to_clipboard(ClipboardItem { entries });
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn names(probe: &Probe) -> Vec<serde_json::Value> {
    let state = probe.lock();
    let names = state.puts.iter();
    names
        .map(|put| put["request"]["params"]["name"].clone())
        .collect()
}

#[gpui::test]
fn review_9918424168_a_copied_file_is_sent_and_its_host_path_pasted_once(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.push_back(None);
    connect(&view, cx, probe.clone(), Control::default(), "file-host");
    let copied = Copied::new(cx, "notes.txt", b"hello");
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    assert_eq!(names(&probe), ["notes.txt"]);
    assert_eq!(probe.lock().puts[0]["bytes"], json!(b"hello"));
    // Typed while it is sent: it follows the path, and nothing before that.
    key(&view, cx, "typed");
    assert!(inputs(&probe).is_empty());
    probe
        .lock()
        .releases
        .push((0, json!({"path":"/state with space/notes.txt","bytes":5})));
    wait(&view, cx, |this| {
        this.handoff.workers == 0 && probe.lock().inputs.len() == 2
    });
    assert_eq!(
        inputs(&probe),
        [
            br"/state\ with\ space/notes.txt".to_vec(),
            b"typed".to_vec()
        ]
    );
    // Text beside the file is its name or a preview, and Paste Image pastes
    // what there is.
    for (text, image_only) in [(Some("words"), false), (None, true)] {
        let before = inputs(&probe).len();
        copied.copy(cx, &["notes.txt"], text);
        admit(&view, cx, image_only);
        wait(&view, cx, |this| {
            this.handoff.workers == 0 && probe.lock().inputs.len() > before
        });
        assert_eq!(inputs(&probe).len(), before + 1);
        assert!(!inputs(&probe).contains(&b"words".to_vec()));
    }
    assert_eq!(names(&probe), ["notes.txt"; 3]);
}

#[gpui::test]
fn review_9918424168_a_file_that_cannot_be_sent_says_why_and_types_nothing(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "file-refused");
    let refused = |cx: &mut gpui::VisualTestContext, words: &str| {
        admit(&view, cx, false);
        wait(&view, cx, |this| this.handoff.workers == 0);
        let notice = view.update(cx, |this, _| {
            this.paste_notice_text()
                .map(str::to_owned)
                .unwrap_or_default()
        });
        assert!(notice.contains(words), "{notice}");
        assert!(inputs(&probe).is_empty());
    };
    {
        let _big = Copied::new(cx, "film.mov", &vec![0; CORE_IMAGE_LIMIT + 1]);
        refused(cx, "film.mov is too large; 2 MiB at most");
    }
    // Copied, then deleted.
    refused(cx, "film.mov is not downloaded");
    assert!(probe.lock().puts.is_empty());
    let _small = Copied::new(cx, "a.txt", b"hello");
    let unsafe_path = json!({"path":"/bad\npath","bytes":5});
    probe.lock().replies.push_back(Some(unsafe_path));
    refused(cx, "unsafe path from host");
    // It goes nowhere once the terminal it was for is left.
    probe.lock().replies.push_back(None);
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().puts.len() == 2);
    view.update(cx, |this, _| this.handoff.cancel());
    probe
        .lock()
        .releases
        .push((1, json!({"path":"/late","bytes":5})));
    wait(&view, cx, |this| this.handoff.workers == 0);
    // Input goes in order, so what was pasted would come before this key.
    key(&view, cx, "typed");
    wait(&view, cx, |_| !inputs(&probe).is_empty());
    assert_eq!(inputs(&probe), [b"typed".to_vec()]);
}

/// Pastes with the hardware keyboard and waits until nothing is on its way.
fn command_v(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, puts: usize, probe: &Probe) {
    wait_for(view, cx, |this, _| input_frame_ready(this));
    cx.simulate_keystrokes("cmd-v");
    wait(view, cx, |this| {
        this.handoff.workers == 0 && probe.lock().puts.len() == puts
    });
}

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn issue_1823_command_v_pastes_a_copied_file(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "file-keys");
    draw(cx);
    view.update(cx, |this, _| assert!(this.terminal.open));
    let bytes = vec![7; 1024];
    let _copied = Copied::new(cx, "report.pdf", &bytes);
    let path = json!({"path":"/home/me/a (1)/report.pdf","bytes":1024});
    probe.lock().replies.push_back(Some(path));
    command_v(&view, cx, 1, &probe);
    wait(&view, cx, |_| probe.lock().inputs.len() == 1);
    assert_eq!(names(&probe), ["report.pdf"]);
    assert_eq!(probe.lock().puts[0]["bytes"], json!(bytes));
    assert_eq!(inputs(&probe), [br"/home/me/a\ \(1\)/report.pdf".to_vec()]);
}

#[gpui::test]
fn issue_629_several_files_go_in_order_and_are_pasted_once(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "file-several");
    let copied = Copied::new(cx, "report final.pdf", b"%PDF-1.7");
    std::fs::write(copied.path("a.csv"), b"a,b\n1\n").unwrap_or_else(|e| panic!("{e}"));
    copied.copy(cx, &["report final.pdf", "a.csv"], None);
    for (path, bytes) in [("/p/report final.pdf", 8), ("/p/a.csv", 6)] {
        let reply = json!({"path": path, "bytes": bytes});
        probe.lock().replies.push_back(Some(reply));
    }
    admit(&view, cx, false);
    wait(&view, cx, |this| {
        this.handoff.workers == 0 && probe.lock().inputs.len() == 1
    });
    assert_eq!(names(&probe), ["report final.pdf", "a.csv"]);
    let sent = |index: usize| probe.lock().puts[index]["bytes"].clone();
    assert_eq!((sent(0), sent(1)), (json!(b"%PDF-1.7"), json!(b"a,b\n1\n")));
    assert_eq!(inputs(&probe), [br"/p/report\ final.pdf /p/a.csv".to_vec()]);
    // One that is not there keeps all of them here; so does a crowd.
    let crowd = ["a.csv"; 11];
    for (files, words) in [
        (&["a.csv", "gone.csv"][..], "gone.csv is not downloaded"),
        (&crowd[..], "11 files; 10 at most"),
    ] {
        copied.copy(cx, files, None);
        admit(&view, cx, false);
        wait(&view, cx, |this| this.handoff.workers == 0);
        let notice = view.update(cx, |this, _| this.paste_notice_text().map(str::to_owned));
        assert!(
            notice.as_ref().is_some_and(|text| text.contains(words)),
            "{notice:?}"
        );
    }
    assert_eq!((names(&probe).len(), inputs(&probe).len()), (2, 1));
}

#[gpui::test]
fn issue_810_a_refused_file_says_so_over_the_terminal_in_every_layout(cx: &mut TestAppContext) {
    for (width, height) in [(1180., 820.), (375., 812.)] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        let probe = Probe::default();
        connect(&view, cx, probe.clone(), Control::default(), "file-large");
        let copied = Copied::new(cx, "clip.mp4", &vec![1; 1024 * 1024]);
        std::fs::File::create(copied.path("long.mp4"))
            .and_then(|file| file.set_len(30 * 1024 * 1024))
            .unwrap_or_else(|e| panic!("{e}"));
        copied.copy(cx, &["long.mp4"], None);
        admit(&view, cx, false);
        wait(&view, cx, |this| this.handoff.workers == 0);
        // The next frames replace the status line, and the notice stays.
        for _ in 0..3 {
            view.update(cx, |this, cx| this.poll_terminal(cx));
        }
        draw(cx);
        let notice = cx
            .debug_bounds("paste-notice")
            .unwrap_or_else(|| panic!("nothing is shown at {width}"));
        let screen = gpui::Bounds::new(
            gpui::Point::default(),
            gpui::size(gpui::px(width), gpui::px(height)),
        );
        assert!(
            screen.contains(&notice.origin) && screen.contains(&notice.bottom_right()),
            "{notice:?} at {width}"
        );
        view.update(cx, |this, _| {
            let text = this.paste_notice_text().unwrap_or_default();
            assert_eq!(text, "Paste refused: long.mp4 is too large; 2 MiB at most");
        });
        assert!(probe.lock().puts.is_empty() && inputs(&probe).is_empty());
        // The host's own refusal is shown too, for a file and for a picture.
        let refusal = json!({"error":{"code":-32000,"message":"too big to send to studio\u{1b}[2J (16 MB at most)","data":{"kind":"invalid_params"}}});
        for picture in [false, true] {
            probe.lock().replies.push_back(Some(refusal.clone()));
            if picture {
                clipboard(cx, false);
            } else {
                copied.copy(cx, &["clip.mp4"], None);
            }
            admit(&view, cx, false);
            wait(&view, cx, |this| this.handoff.workers == 0);
            view.update(cx, |this, cx| {
                let text = this.paste_notice_text().unwrap_or_default();
                assert_eq!(text, "too big to send to studio (16 MB at most)");
                this.poll_paste_notice(Instant::now() + Duration::from_secs(9), cx);
                assert!(this.paste_notice_text().is_none(), "it stays for good");
            });
        }
        assert_eq!(names(&probe), ["clip.mp4", "paste.png"]);
        assert!(inputs(&probe).is_empty());
        copied.copy(cx, &["clip.mp4"], None);
        admit(&view, cx, false);
        wait(&view, cx, |this| {
            this.handoff.workers == 0 && probe.lock().inputs.len() == 1
        });
        draw(cx);
        assert!(cx.debug_bounds("paste-notice").is_none());
    }
}

#[gpui::test]
fn review_11353167347_a_file_that_is_not_there_is_named_and_nothing_is_sent(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    connect(&view, cx, probe.clone(), Control::default(), "file-cloud");
    let copied = Copied::new(cx, "report 1.pdf", b"%PDF-1.7");
    let reply = json!({"path":"/p/report 1.pdf","bytes":8});
    probe.lock().replies.push_back(Some(reply));
    admit(&view, cx, false);
    wait(&view, cx, |this| {
        this.handoff.workers == 0 && probe.lock().inputs.len() == 1
    });
    assert_eq!(probe.lock().puts[0]["bytes"], json!(b"%PDF-1.7"));
    assert_eq!(inputs(&probe), [br"/p/report\ 1.pdf".to_vec()]);
    let gone = std::fs::remove_file(copied.path("report 1.pdf"));
    assert!(gone.is_ok());
    admit(&view, cx, false);
    wait(&view, cx, |this| this.handoff.workers == 0);
    view.update(cx, |this, _| {
        let text = this.paste_notice_text().unwrap_or_default();
        assert_eq!(
            text,
            "Paste refused: report 1.pdf is not downloaded, or is no file"
        );
    });
    assert_eq!((names(&probe).len(), inputs(&probe).len()), (1, 1));
}

/// The bytes go to the host once and its path is typed, never the iPad's.
#[gpui::test]
fn issue_259_a_copied_pdf_is_the_hosts_path_and_never_the_ipads(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let probe = Probe::default();
    probe.lock().replies.push_back(None);
    connect(&view, cx, probe.clone(), Control::default(), "file-pdf");
    let bytes = vec![b'%'; 1200];
    let copied = Copied::new(cx, "report v1.pdf", &bytes);
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().puts.len() == 1);
    assert_eq!(probe.lock().puts[0]["bytes"], json!(bytes));
    let answer = json!({"path":"/state/report v1.pdf","bytes":1200});
    probe.lock().releases.push((0, answer));
    wait(&view, cx, |this| {
        this.handoff.workers == 0 && !probe.lock().inputs.is_empty()
    });
    assert_eq!(inputs(&probe), [br"/state/report\ v1.pdf".to_vec()]);
    let state = probe.lock();
    assert_eq!(state.puts.len(), 1);
    let own = copied.0.to_string_lossy().into_owned();
    assert!(!format!("{:?}", state.puts[0]["request"]).contains(&own));
}
