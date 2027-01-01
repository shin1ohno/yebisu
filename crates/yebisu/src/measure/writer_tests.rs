//! The files: their names, their limits, and how they go.
use super::{
    super::line::{Device, Keyboard},
    *,
};
use crate::measure::reading::directory;

fn head(begin: Ms) -> Head {
    Head {
        begin,
        pressed: false,
        new: false,
        device: None,
        front: true,
    }
}

fn writer(name: &str) -> (Writer, PathBuf) {
    let root = directory(name);
    (Writer::new(root.clone(), Arc::default()), root)
}

impl Writer {
    fn given(&mut self, message: Message) {
        self.take(message).unwrap_or_else(|e| panic!("{e}"));
    }

    fn sent(&mut self, file: u64, times: usize) {
        for _ in 0..times {
            let line = Line::Sent { agent: 1 };
            self.given(Message::Line { file, at: 1, line });
        }
    }
}

fn names(root: &Path) -> Vec<String> {
    let name = |path: PathBuf| path.file_name()?.to_str().map(str::to_owned);
    files(root).into_iter().filter_map(name).collect()
}

#[test]
fn a_file_is_named_by_its_time_and_made_with_its_first_line() {
    let (mut writer, root) = writer("measure-names");
    writer.given(Message::Begin {
        file: 1,
        head: head(1_798_000_000_000),
    });
    writer.given(Message::Look);
    assert_eq!(names(&root), Vec::<String>::new());
    writer.sent(1, 1);
    assert_eq!(writer.told.files.load(Ordering::Acquire), 1);
    // Another round in the same second, and a line that came too late.
    writer.given(Message::Begin {
        file: 2,
        head: head(1_798_000_000_000),
    });
    writer.sent(1, 1);
    assert_eq!(names(&root).len(), 1);
    writer.sent(2, 2);
    let found = names(&root);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0] != found[1]);
    for name in &found {
        assert!(
            name.starts_with("measure-20") && name.ends_with(".jsonl"),
            "{name}"
        );
    }
    // One that only began and ended leaves nothing.
    writer.given(Message::Begin {
        file: 3,
        head: head(5),
    });
    let line = Line::End;
    writer.given(Message::Line {
        file: 3,
        at: 6,
        line,
    });
    assert_eq!(names(&root).len(), 2);
}

#[test]
fn a_full_file_says_so_and_takes_no_more() {
    let (mut writer, root) = writer("measure-full");
    writer.given(Message::Begin {
        file: 1,
        head: head(0),
    });
    writer.sent(1, 1);
    if let Some(open) = &mut writer.open {
        open.bytes = MAX_BYTES;
    }
    assert!(!writer.told.over.load(Ordering::Acquire));
    writer.sent(1, 5);
    assert!(writer.told.over.load(Ordering::Acquire));
    assert!(!writer.told.failed.load(Ordering::Acquire));
    let text = std::fs::read_to_string(&files(&root)[0]).unwrap_or_else(|e| panic!("{e}"));
    let last: serde_json::Value = text
        .lines()
        .last()
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!((text.lines().count(), &last["e"]), (3, &"full".into()));
}

/// The bytes of the longest lines, so that the limit means what it says.
#[test]
fn a_file_has_room_for_weeks() {
    let line = Line::Touch {
        touch: super::super::line::Touch::Scroll,
        x: 1376,
        y: 1032,
        on: "settings.start-selection.double-tap",
        agent: Some(1234),
    };
    let long = line.json(0, 1_000_000_000).to_string().len() as u64;
    assert!(MAX_BYTES / long > 30_000, "{long}");
}

#[test]
fn old_files_and_too_many_go_when_one_begins() {
    let (mut writer, root) = writer("measure-old");
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let make = |name: &str, age: Duration| {
        let file = File::create(root.join(name)).unwrap_or_else(|e| panic!("{e}"));
        let at = SystemTime::now() - age;
        file.set_modified(at).unwrap_or_else(|e| panic!("{e}"));
    };
    let day = Duration::from_secs(24 * 3600);
    make("measure-2026-01-01-000000.jsonl", KEPT + day);
    make("measure-2026-02-01-000000.jsonl", KEPT - day);
    // Not ours, however old.
    make("notes.txt", KEPT * 3);
    writer.given(Message::Begin {
        file: 1,
        head: head(1_798_000_000_000),
    });
    writer.sent(1, 1);
    let found = names(&root);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], "measure-2026-02-01-000000.jsonl");
    for n in 0..MOST + 20 {
        make(&format!("measure-2026-03-01-{n:06}.jsonl"), day);
    }
    writer.given(Message::Begin {
        file: 2,
        head: head(1_798_000_060_000),
    });
    writer.sent(2, 1);
    let found = names(&root);
    assert_eq!(found.len(), MOST);
    assert!(!found.contains(&"measure-2026-03-01-000000.jsonl".to_owned()));
    assert!(root.join("notes.txt").exists());

    writer.given(Message::Delete);
    assert!(names(&root).is_empty());
    assert_eq!(writer.told.files.load(Ordering::Acquire), 0);
    writer.sent(2, 1);
    assert!(names(&root).is_empty(), "the open one ended");
    assert!(root.join("notes.txt").exists());
}

#[test]
fn a_disk_that_refuses_ends_it() {
    let (writer, root) = writer("measure-refused");
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("{e}"));
    }
    // A file where the folder should be.
    std::fs::write(&root, "x").unwrap_or_else(|e| panic!("{e}"));
    let told = writer.told.clone();
    let (sender, receiver) = sync_channel(4);
    let mut head = head(0);
    head.device = Some(Device {
        width: 1,
        height: 1,
        keyboard: Keyboard::Hidden,
    });
    let _ = sender.send(Message::Begin { file: 1, head });
    let line = Line::Sent { agent: 1 };
    let _ = sender.send(Message::Line {
        file: 1,
        at: 1,
        line,
    });
    drop(sender);
    writer.run(&receiver);
    assert!(told.over.load(Ordering::Acquire) && told.failed.load(Ordering::Acquire));
}

/// A disk with room for so many bytes more.
struct Full {
    bytes: Vec<u8>,
    room: usize,
}

impl io::Write for Full {
    fn write(&mut self, given: &[u8]) -> io::Result<usize> {
        let some = given.len().min(self.room - self.bytes.len());
        if some == 0 {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.bytes.extend(&given[..some]);
        Ok(some)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Out for Full {
    fn cut(&mut self, bytes: u64) -> io::Result<()> {
        self.bytes
            .truncate(usize::try_from(bytes).unwrap_or(usize::MAX));
        Ok(())
    }
}

#[test]
fn a_disk_that_gets_full_keeps_whole_lines() {
    let line = r#"{"t":1,"e":"sent","a":1}"#;
    for room in 0..3 * line.len() {
        let bytes = Vec::new();
        let mut out = Full { bytes, room };
        let mut long = 0;
        let error = loop {
            match add(&mut out, long, line) {
                Ok(more) => long += more,
                Err(error) => break error,
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        let whole = format!("{line}\n").repeat(room / (line.len() + 1));
        assert_eq!(out.bytes, whole.as_bytes(), "{room}");
        assert_eq!(long, whole.len() as u64);
    }
}
