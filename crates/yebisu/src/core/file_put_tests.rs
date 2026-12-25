//! A file copied in another app, pasted into a Herdr 2 terminal.
use super::*;

struct Copied(std::path::PathBuf);

impl Copied {
    /// Copies a file as the Files app does: no text and no picture with it.
    fn new(cx: &mut TestAppContext, name: &str, bytes: &[u8]) -> Self {
        let folder = std::env::temp_dir().join(format!("yebisu-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let copied = Self(folder);
        std::fs::write(copied.path(name), bytes).unwrap_or_else(|e| panic!("{e}"));
        copied.copy(cx, name, None);
        copied
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }

    fn copy(&self, cx: &mut TestAppContext, name: &str, text: Option<&str>) {
        let paths = gpui::ExternalPaths([self.path(name)].into_iter().collect());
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

fn names(probe: &Probe) -> Vec<serde_json::Value> {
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
    // Text beside the file stays text, and Paste Image takes no file.
    copied.copy(cx, "notes.txt", Some("words"));
    admit(&view, cx, false);
    wait(&view, cx, |_| probe.lock().inputs.len() == 3);
    copied.copy(cx, "notes.txt", None);
    admit(&view, cx, true);
    wait(&view, cx, |this| this.handoff.workers == 0);
    assert_eq!(inputs(&probe)[2], b"words");
    assert_eq!(probe.lock().puts.len(), 1);
    assert_eq!(inputs(&probe).len(), 3);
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
        let status = view.update(cx, |this, _| this.terminal.live.status.clone());
        assert!(status.contains(words), "{status}");
        assert!(inputs(&probe).is_empty());
    };
    {
        let _big = Copied::new(cx, "film.mov", &vec![0; CORE_IMAGE_LIMIT + 1]);
        refused(cx, "film.mov was not sent");
    }
    // Copied, then deleted.
    refused(cx, "film.mov was not read");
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
    assert!(inputs(&probe).is_empty());
}
