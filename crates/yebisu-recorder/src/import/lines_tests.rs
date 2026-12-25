use super::*;
use crate::import::test_support::{ok, some, whole};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

fn work() -> Work {
    Work::new(whole())
}

struct Given {
    dir: tempfile::TempDir,
}

impl Given {
    fn new() -> Self {
        Self {
            dir: ok(tempfile::tempdir()),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("record")
    }

    fn open(&self, packed: bool, from: &Position) -> Option<Lines> {
        let file = ok(File::open(self.path()));
        let mark = Mark {
            size: ok(file.metadata()).len(),
            ..Mark::default()
        };
        ok(Lines::open(file, mark, packed, from, false, &mut work()))
    }

    fn plain(&self, content: &[u8]) -> Lines {
        ok(fs::write(self.path(), content));
        some(self.open(false, &Position::default()))
    }

    fn packed(&self, content: &[u8]) {
        ok(fs::write(self.path(), ok(zstd::encode_all(content, 3))));
    }
}

/// Whole lines as text, longer ones as their length, then the rest.
fn all(lines: &mut Lines) -> Vec<(u64, String)> {
    let mut all = Vec::new();
    loop {
        match ok(lines.next(&mut work())) {
            Next::Line { offset, bytes } => {
                all.push((offset, String::from_utf8_lossy(bytes).into_owned()));
            }
            Next::TooLong { offset, bytes } => all.push((offset, format!("too long: {bytes}"))),
            Next::Full { offset, bytes } => {
                all.push((offset, format!("full: {bytes:?}")));
                return all;
            }
            Next::End {
                offset,
                rest,
                bytes,
            } => {
                let shown = if rest.len() as u64 == bytes {
                    String::from_utf8_lossy(rest).into_owned()
                } else {
                    format!("{bytes} bytes")
                };
                all.push((offset, format!("rest: {shown}")));
                return all;
            }
        }
    }
}

fn expected(lines: &[(u64, &str)]) -> Vec<(u64, String)> {
    lines
        .iter()
        .map(|(at, line)| (*at, (*line).to_owned()))
        .collect()
}

#[test]
fn only_whole_lines_are_passed() {
    let given = Given::new();
    let mut lines = given.plain(b"one\n\ntwo\nthr");
    let read = all(&mut lines);
    assert_eq!(
        read,
        expected(&[(0, "one\n"), (4, "\n"), (5, "two\n"), (9, "rest: thr")])
    );
    let position = lines.position();
    assert_eq!(position.offset, 9);

    let mut file = ok(fs::OpenOptions::new().append(true).open(given.path()));
    ok(file.write_all(b"ee\nfour\n"));
    let mut lines = some(given.open(false, &position));
    assert_eq!(
        all(&mut lines),
        expected(&[(9, "three\n"), (15, "four\n"), (20, "rest: ")])
    );
}

#[test]
fn a_file_that_is_another_one_is_noticed() {
    let given = Given::new();
    let line = format!("{}\n", "x".repeat(99));
    let content = line.repeat(100);
    let position = {
        let mut lines = given.plain(content.as_bytes());
        all(&mut lines);
        lines.position()
    };
    assert!(given.open(false, &position).is_some());
    // Copied back, or longer than before: still the same record.
    ok(fs::write(given.path(), format!("{content}more\n")));
    assert!(given.open(false, &position).is_some());
    for changed in [
        content[1..].to_owned(),
        content.replacen('x', "y", 1),
        format!("{}y{}", &content[..9_950], &content[9_951..]),
        String::new(),
    ] {
        ok(fs::write(given.path(), changed));
        assert!(given.open(false, &position).is_none());
    }
}

#[test]
fn a_record_goes_on_after_it_was_compressed() {
    let given = Given::new();
    let content: String = (0..5000).map(|n| format!("line {n}\n")).collect();
    let (first, _) = content.split_at(some(content.find("line 3000")));
    let position = {
        let mut lines = given.plain(first.as_bytes());
        all(&mut lines);
        lines.position()
    };
    given.packed(content.as_bytes());
    let mut lines = some(given.open(true, &position));
    let read = all(&mut lines);
    assert_eq!(read.len(), 2001);
    assert_eq!(read[0].1, "line 3000\n");
    // And back: Codex unpacks a thread that is used again.
    let position = lines.position();
    ok(fs::write(given.path(), format!("{content}new\n")));
    let read = all(&mut some(given.open(false, &position)));
    assert_eq!(read[0].1, "new\n");

    given.packed(b"something else\n");
    assert!(given.open(true, &position).is_none());
}

#[test]
fn a_damaged_or_greedy_archive_is_an_error() {
    let given = Given::new();
    given.packed("line of text\n".repeat(50_000).as_bytes());
    let mut bytes = ok(fs::read(given.path()));
    bytes.truncate(bytes.len() / 2);
    ok(fs::write(given.path(), &bytes));
    let mut lines = some(given.open(true, &Position::default()));
    let mut read = 0;
    let ended = loop {
        match lines.next(&mut work()) {
            Ok(Next::Line { .. }) => read += 1,
            Ok(_) => break false,
            Err(_) => break true,
        }
    };
    assert!(ended, "a cut archive ended well after {read} lines");

    // A frame that asks for 128 MB of memory.
    let mut encoder = ok(zstd::Encoder::new(Vec::new(), 1));
    ok(encoder.window_log(27));
    ok(encoder.write_all(&vec![b'x'; 200_000]));
    ok(fs::write(given.path(), ok(encoder.finish())));
    let mut lines = some(given.open(true, &Position::default()));
    assert!(lines.next(&mut work()).is_err());
}

#[test]
fn a_line_above_the_limit_is_passed_and_counted() {
    let given = Given::new();
    let long = "z".repeat(MAX_LINE + 5);
    let content = format!("a\n{long}\nb\n");
    let mut lines = given.plain(content.as_bytes());
    let size = MAX_LINE as u64 + 6;
    let too_long = format!("too long: {size}");
    let after = 2 + size;
    assert_eq!(
        all(&mut lines),
        expected(&[
            (0, "a\n"),
            (2, &too_long),
            (after, "b\n"),
            (after + 2, "rest: ")
        ])
    );
    assert!(given.open(false, &lines.position()).is_some());

    // One that is still being written is not passed.
    let mut lines = given.plain(&content.as_bytes()[..content.len() - 4]);
    let rest = format!("rest: {} bytes", MAX_LINE + 5 - 1);
    assert_eq!(all(&mut lines), expected(&[(0, "a\n"), (2, &rest)]));
    assert_eq!(lines.position().offset, 2);
    // The longest that is allowed.
    let most = format!("{}\n", "y".repeat(MAX_LINE - 1));
    let read = all(&mut given.plain(most.as_bytes()));
    assert_eq!(read[0].1.len(), MAX_LINE);
}

#[test]
fn an_edit_in_the_middle_is_noticed_when_everything_is_compared() {
    let given = Given::new();
    let content = "0123456789\n".repeat(200_000);
    let position = {
        let mut lines = given.plain(content.as_bytes());
        all(&mut lines);
        lines.position()
    };
    let open = |whole| {
        let file = ok(File::open(given.path()));
        let mark = Mark {
            size: ok(file.metadata()).len(),
            ..Mark::default()
        };
        ok(Lines::open(
            file,
            mark,
            false,
            &position,
            whole,
            &mut work(),
        ))
    };
    let mut lines = some(open(true));
    assert_eq!(lines.position(), position);
    assert_eq!(all(&mut lines), expected(&[(2_200_000, "rest: ")]));
    for at in [1_100_000, 2_150_000] {
        let mut changed = content.clone().into_bytes();
        changed[at] = b'x';
        ok(fs::write(given.path(), &changed));
        assert!(open(true).is_none());
        // What stands before the offset is always compared, and the start.
        assert_eq!(open(false).is_some(), at == 1_100_000);
        // Codex compresses its files: then all of it is read anyway.
        given.packed(&changed);
        assert!(given.open(true, &position).is_none());
    }
}

/// Ends within seconds, at a known place, whatever the file claims to hold.
fn is_cut(given: &Given, packed: bool, left: &str) {
    let started = Instant::now();
    let mut lines = some(given.open(packed, &Position::default()));
    let rest = MAX_FILE - 6;
    let read = all(&mut lines);
    let end = lines.position().offset;
    assert!((MAX_FILE..MAX_FILE + (1 << 20)).contains(&end));
    let skipped = format!("too long: {}", end - 6);
    assert!(end - 6 >= rest);
    assert_eq!(
        read,
        expected(&[(0, "begin\n"), (6, &skipped), (end, left)])
    );
    // Nothing of it is read again.
    let again = all(&mut some(given.open(packed, &lines.position())));
    assert_eq!(again, expected(&[(end, left)]));
    assert!(started.elapsed() < Duration::from_secs(60));
}

#[test]
fn a_line_that_never_ends_is_left_at_the_limit() {
    let given = Given::new();
    ok(fs::write(given.path(), "begin\n"));
    let file = ok(File::options().append(true).open(given.path()));
    // Takes no room on the disk.
    ok(file.set_len(60 << 30));
    let end = MAX_FILE.div_ceil(BUFFER as u64) * BUFFER as u64;
    is_cut(&given, false, &format!("full: Some({})", (60 << 30) - end));
}

#[test]
fn an_archive_that_unpacks_for_ever_is_left_at_the_limit() {
    let given = Given::new();
    let mut bytes = ok(zstd::encode_all(&b"begin\n"[..], 3));
    // A frame without a size; then 128 KiB of zeros from each four bytes, and
    // 64 GB of them from 2 MB.
    bytes.extend_from_slice(&[0x28, 0xb5, 0x2f, 0xfd, 0, 0x58]);
    for block in 0..524_288_u32 {
        let header = u32::from(block == 524_287) | 1 << 1 | (128 << 10) << 3;
        bytes.extend_from_slice(&header.to_le_bytes()[..3]);
        bytes.push(0);
    }
    ok(fs::write(given.path(), bytes));
    is_cut(&given, true, "full: None");
}
