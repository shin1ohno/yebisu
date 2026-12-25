use super::*;
use crate::{
    Error,
    index::{
        Found, Limits, Query,
        directory::FOOT,
        tests::{Dice, Scan, build, line, ok, some, uid, world},
    },
};

fn all(file: &IndexFile<impl Source>, uid: TerminalUid, from: u64, to: u64) -> Result<Vec<Line>> {
    let mut lines = Vec::new();
    file.lines(uid, Moment(from), Moment(to), |line| {
        lines.push(line);
        ControlFlow::Continue(())
    })?;
    Ok(lines)
}

#[test]
fn the_lines_come_back_as_they_went_in() {
    let mut dice = Dice(31);
    let mut world = world(&mut dice, 4, 150_000);
    // Lines far above 8 KiB are whole again.
    for (at, bytes) in [(100, 9_000), (3_000, 70_000)] {
        world[at].1.text = "長い e\u{301} > ".repeat(bytes / 14);
    }
    let file = ok(IndexFile::open(build(&world)));
    let streams = Scan::new(&world).streams;
    assert_eq!(file.streams().len(), streams.len());
    for (stream, (uid, lines)) in file.streams().iter().zip(&streams) {
        assert_eq!(stream.uid, *uid);
        let moments = || lines.iter().map(|line| line.place.at);
        assert_eq!(Some(stream.first), moments().min());
        assert_eq!(Some(stream.last), moments().max());
        assert!(stream.lines >= lines.len() as u64);
        assert_eq!(ok(all(&file, *uid, 0, u64::MAX)), *lines);
        for _ in 0..20 {
            let mut ends = [0, 0].map(|_| lines[dice.below(lines.len())].place.at.0);
            ends.sort_unstable();
            let inside = lines
                .iter()
                .filter(|line| line.place.at.0 >= ends[0] && line.place.at.0 <= ends[1]);
            assert_eq!(
                ok(all(&file, *uid, ends[0], ends[1])),
                inside.cloned().collect::<Vec<_>>()
            );
        }
    }
    let first = file.streams().iter().map(|stream| stream.first).min();
    assert_eq!(file.span().map(|span| span.0), first);
    assert!(ok(all(&file, uid(99), 0, u64::MAX)).is_empty());
    let mut seen = 0;
    let stop = |_| {
        seen += 1;
        if seen == 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    ok(file.lines(uid(1), Moment(0), Moment(u64::MAX), stop));
    assert_eq!(seen, 3);
}

#[test]
fn an_empty_file_is_a_file() {
    let file = ok(IndexFile::open(build(&[])));
    assert!(file.streams().is_empty() && file.span().is_none());
    let found = file.search(&some(Query::new("a")), &Limits::new(9), || false);
    assert!(ok(found).hits.is_empty());
}

#[test]
fn a_blank_line_is_a_line() {
    let blank = line(1, 7, 1, "", false);
    let file = ok(IndexFile::open(build(&[(Origin::Herdr1, blank.clone())])));
    assert_eq!(ok(all(&file, uid(1), 7, 7)), [blank]);
    assert_eq!(file.streams()[0].origin, Origin::Herdr1);
}

/// Makes every checksum of a damaged file right again, so that the damage goes
/// as deep as it can.
fn mend(good: &Directory, file: &mut Vec<u8>) {
    let crc = |bytes: &[u8]| crc32fast::hash(bytes);
    let mut directory = Directory {
        streams: good.streams.clone(),
        units: good.units.clone(),
        frequent: good.frequent.clone(),
        buckets: good.buckets.clone(),
        end: good.end,
        ..Directory::default()
    };
    for unit in &mut directory.units {
        unit.sum = crc(&file[unit.at as usize..(unit.at + unit.packed) as usize]);
    }
    for (at, bucket) in good.buckets.iter().enumerate() {
        let end = good.buckets.get(at + 1).map_or(good.end, |next| next.at) as usize;
        let sum = crc(&file[bucket.at as usize + 4..end]).to_le_bytes();
        file[bucket.at as usize..bucket.at as usize + 4].copy_from_slice(&sum);
    }
    file.truncate(good.end as usize);
    ok(directory.write(file));
}

fn mend_foot(file: &mut [u8], start: usize) {
    let foot = file.len() - FOOT;
    let sum = crc32fast::hash(&file[start..foot]).to_le_bytes();
    file[foot + 4..foot + 8].copy_from_slice(&sum);
}

/// Does everything a reader can do.
fn read_all(file: &[u8]) -> Result<(Vec<Found>, Vec<Vec<Line>>)> {
    let file = IndexFile::open(file)?;
    let mut found = Vec::new();
    for typed in [
        "e",
        "version return",
        "検索索引",
        "error | the",
        "layerlayerfnthe".repeat(7).as_str(),
    ] {
        let query = some(Query::new(typed));
        found.push(file.search(&query, &Limits::new(10), || false)?);
    }
    let streams = file.streams().iter();
    let lines = streams.map(|stream| all(&file, stream.uid, 0, u64::MAX));
    Ok((found, lines.collect::<Result<_>>()?))
}

/// `INDEX_ROUNDS=20000` tries more than fits into every test run.
fn rounds() -> usize {
    let rounds = std::env::var("INDEX_ROUNDS").ok();
    rounds.and_then(|rounds| rounds.parse().ok()).unwrap_or(300)
}

#[test]
fn damaged_files_are_errors_and_never_worse() {
    let good = build(&world(&mut Dice(41), 45, 60_000));
    let directory = ok(Directory::read(&good));
    assert!(!directory.buckets.is_empty());
    let expected = ok(read_all(&good));
    let mut dice = Dice(43);
    let mut wrong = [0; 3];
    for round in 0..rounds() {
        let mut file = good.clone();
        let kind = round % 3;
        let place = |dice: &mut Dice| match kind {
            // Anywhere; in the frames and lists; in the directory.
            0 => dice.below(good.len()),
            1 => dice.below(directory.end as usize),
            _ => directory.end as usize + dice.below(good.len() - directory.end as usize - FOOT),
        };
        for _ in 0..dice.below(6) + 1 {
            let at = place(&mut dice);
            match dice.below(3) {
                0 => file[at] = dice.below(256) as u8,
                1 => file[at] ^= 1 << dice.below(8),
                _ => {
                    let from = place(&mut dice);
                    let len = dice.below(30).min(good.len() - at.max(from));
                    file.copy_within(from..from + len, at);
                }
            }
        }
        if file == good {
            continue;
        }
        match kind {
            0 if dice.once_in(4) => file.truncate(dice.below(good.len())),
            0 => {}
            1 => mend(&directory, &mut file),
            _ => mend_foot(&mut file, directory.end as usize),
        }
        match read_all(&file) {
            // Without the right checksum nothing wrong is ever given out.
            Ok(found) => assert!(kind > 0 || found == expected),
            Err(Error::Io(error)) => panic!("{error}"),
            Err(_) => wrong[kind] += 1,
        }
    }
    let least = rounds() / 10;
    assert!(wrong.iter().all(|wrong| *wrong > least), "{wrong:?}");
}
