use super::*;
use crate::store::support::{Bench, ok, record, some, uid};
use yebisu_recall::{model::PaintReason, segment::Segment};

fn start() -> Start {
    Start {
        index: 3,
        at: Moment(1000),
        seq: 7,
        previous: Some([5; 32]),
        rules: "rules".to_owned(),
        placed: true,
    }
}

fn begin(live: &mut Live) {
    ok(live.push(Moment(1001), &Event::Record(Box::new(record("t1")))));
    ok(live.push(Moment(1001), &Event::Size { cols: 40, rows: 5 }));
    let reason = PaintReason::Keyframe;
    let bytes = Vec::new();
    ok(live.push(Moment(1001), &Event::Paint { reason, bytes }));
}

fn line(number: u64) -> Event {
    Event::Output(format!("line {number}\r\n").into_bytes())
}

/// Every length that a crash can leave the file at gives the whole appends that
/// fit it, and the file goes on from there.
#[test]
fn a_cut_file_keeps_every_whole_append() {
    let bench = Bench::new();
    let (key, path) = (ok(Key::generate()), bench.path().join("live"));
    let mut live = Live::new(start());
    begin(&mut live);
    // How long the file was after each append, and what it held then.
    let mut steps = vec![(0, 0)];
    for number in 0..8 {
        ok(live.save(&*bench.disk, &path, &key, uid(1)));
        steps.push((ok(fs::metadata(&path)).len(), live.cursor().seq));
        ok(live.push(Moment(1002 + number), &line(number)));
        live.note_masked(1);
    }
    let bytes = ok(fs::read(&path));
    for len in 0..=bytes.len() as u64 {
        let &(whole, seq) = some(steps.iter().rfind(|(whole, _)| *whole <= len));
        let content = Content::read(&key, uid(1), &bytes[..len as usize]);
        if whole == 0 {
            assert!(matches!(content, Err(Error::Truncated(_))), "at {len}");
            continue;
        }
        let content = ok(content);
        let end = some(content.end.as_ref()).whole;
        assert_eq!((end, content.cursor().seq), (whole, seq), "at {len}");
        assert_eq!(content.start, start());
        ok(fs::write(&path, &bytes[..len as usize]));
        let mut live = ok(Live::resume(&path, content));
        ok(live.push(Moment(2000), &line(99)));
        assert_eq!(
            ok(live.save(&*bench.disk, &path, &key, uid(1))),
            Saved::Whole
        );
        let content = ok(live.read_back(&path, &key, uid(1)));
        assert_eq!(some(content.entries.last()).event, line(99));
        let builder = ok(content.build(uid(1), HostId([1; 16])));
        let segment = ok(Segment::decode(&ok(builder.finish(1))));
        assert_eq!(segment.head().first.seq, 7);
        assert_eq!(segment.head().last.seq, seq + 1);
    }
}

#[test]
fn a_write_that_fails_halfway_is_made_good() {
    let bench = Bench::new();
    let (key, path) = (ok(Key::generate()), bench.path().join("live"));
    let mut live = Live::new(start());
    begin(&mut live);
    bench.disk.fill(30);
    assert!(live.save(&*bench.disk, &path, &key, uid(1)).is_err());
    assert!(!path.exists());
    bench.disk.free();
    for number in 0..5 {
        ok(live.push(Moment(1100), &line(number)));
        bench.disk.fill(number as i64 * 11);
        assert!(live.save(&*bench.disk, &path, &key, uid(1)).is_err());
        assert!(live.waiting() > 0);
        bench.disk.free();
        assert_eq!(
            ok(live.save(&*bench.disk, &path, &key, uid(1))),
            Saved::Whole
        );
        assert_eq!((live.waiting(), live.is_torn()), (0, false));
    }
    let content = ok(live.read_back(&path, &key, uid(1)));
    assert_eq!(content.entries.len(), 8);
}

#[test]
fn bytes_that_the_disk_lost_after_all_are_noticed() {
    let bench = Bench::new();
    let (key, path) = (ok(Key::generate()), bench.path().join("live"));
    let mut live = Live::new(start());
    begin(&mut live);
    ok(live.save(&*bench.disk, &path, &key, uid(1)));
    let seq = live.cursor().seq;
    let len = ok(fs::metadata(&path)).len();
    ok(live.push(Moment(1100), &line(1)));
    ok(live.save(&*bench.disk, &path, &key, uid(1)));
    // The system reports that a sync failed, and a page is zeros now.
    let mut bytes = ok(fs::read(&path));
    bytes[len as usize..].fill(0);
    ok(fs::write(&path, bytes));
    live.doubt();
    ok(live.push(Moment(1101), &line(2)));
    assert_eq!(
        ok(live.save(&*bench.disk, &path, &key, uid(1))),
        Saved::Lost
    );
    assert_eq!((live.cursor().seq, live.waiting()), (seq, 0));
    ok(live.push(Moment(1102), &line(3)));
    ok(live.save(&*bench.disk, &path, &key, uid(1)));
    assert_eq!(ok(live.read_back(&path, &key, uid(1))).entries.len(), 4);
}

#[test]
fn what_was_not_saved_can_be_taken_back() {
    let mut live = Live::new(start());
    begin(&mut live);
    let (cursor, waiting) = (live.cursor(), live.waiting());
    let mark = live.mark();
    ok(live.push(Moment(1100), &line(1)));
    live.back_to(mark);
    assert_eq!((live.cursor(), live.waiting()), (cursor, waiting));
}
