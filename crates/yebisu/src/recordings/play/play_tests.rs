use super::*;
use crate::recordings::{
    Host as Saved, Recordings, Run,
    state::Sync,
    test_support::{HOST, Host, Made, Pad, TARGET, end, lines, ok, record, some, uid, until},
};
use std::time::{Duration, Instant};
use yebisu_recall::{
    replay::Known,
    sync::{Ask, FileName},
};

const HOUR: u64 = 3600 * 1000;
const NOW: Moment = Moment(1000 * HOUR);
/// Ten minutes of one line each second, a minute in one segment.
const START: Moment = Moment(NOW.0 - HOUR);

fn made() -> Vec<Made> {
    record(HOST, uid(1), START, 1000, 60, &lines("work", 600))
}

fn go(recordings: &mut Recordings) {
    let host = Saved {
        target: TARGET.into(),
        name: "host".into(),
    };
    recordings.reconcile(&[host], Some(TARGET), Run::On);
}

fn host(made: &[Made]) -> Arc<Host> {
    let host = Host::new(HOST, NOW);
    host.add_segments(uid(1), made);
    host
}

fn synced(recordings: &Recordings) {
    until("all is here", || {
        let state = recordings.state();
        state
            .hosts
            .first()
            .is_some_and(|one| one.sync == Sync::UpToDate)
    });
}

/// An iPad that has everything and no connection.
fn offline(made: &[Made]) -> (Pad, Recordings) {
    let host = host(made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    end(recordings);
    lock(&pad.net.hosts).clear();
    let mut recordings = pad.start();
    go(&mut recordings);
    (pad, recordings)
}

fn text(frame: &FrameData) -> Vec<String> {
    let rows = frame.cells.chunks(usize::from(frame.width));
    let rows = rows.map(|row| {
        row.iter()
            .map(|cell| cell.symbol.as_str())
            .collect::<String>()
    });
    rows.map(|row| row.trim_end().to_owned()).collect()
}

/// The last line printed.
fn last_line(picture: &Picture) -> String {
    let rows = text(&picture.frame);
    rows.into_iter()
        .rfind(|row| !row.is_empty())
        .unwrap_or_default()
}

fn follow(player: &Player, generation: u64) -> Arc<Picture> {
    until("the command was followed", || {
        player
            .picture()
            .is_some_and(|picture| picture.generation >= generation)
    });
    some(player.picture())
}

fn line(number: u64) -> Moment {
    START.plus((number + 1) * 1000)
}

#[test]
fn any_moment_is_shown_without_a_connection() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    until("it opens", || player.picture().is_some());
    let picture = some(player.picture());
    // At the end, until somebody says where.
    assert_eq!((picture.at, picture.generation), (line(599), 0));
    assert_eq!(last_line(&picture), "work line 599");
    for number in [0, 59, 60, 61, 300, 599] {
        let picture = follow(&player, player.send(Command::Seek(line(number))));
        assert_eq!(last_line(&picture), format!("work line {number}"));
        assert_eq!(picture.at, line(number));
        assert!(picture.hole.is_none() && picture.playing.is_none());
    }
    // Outside is the nearest end.
    let picture = follow(&player, player.send(Command::Seek(Moment(1))));
    assert_eq!(picture.at, START);
    let picture = follow(&player, player.send(Command::Seek(NOW)));
    assert_eq!(picture.at, line(599));

    until("all of it was read", || {
        player.timeline().is_some_and(|line| line.complete)
    });
    let timeline = some(player.timeline());
    assert_eq!(
        (timeline.name.as_str(), timeline.address.as_str()),
        ("terminal 1", "t1")
    );
    assert_eq!((timeline.span.from, timeline.span.to), (START, line(599)));
    assert_eq!(timeline.buckets.len(), BUCKETS);
    assert!(
        timeline
            .buckets
            .iter()
            .all(|part| part.known == Known::Counted)
    );
    assert_eq!(
        timeline
            .buckets
            .iter()
            .map(|part| part.changes)
            .sum::<u32>(),
        600
    );
    assert!(timeline.holes.is_empty() && timeline.idle.is_empty());
    assert_eq!(player.stage(), Stage::Ready);
}

#[test]
fn a_place_shows_its_entry_and_marks_the_quote() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    // The third segment: three entries come before its first line.
    let place = Place {
        uid: uid(1),
        at: line(125),
        seq: 3 * 63 - 63 + 3 + 5,
    };
    let quote = Some("line 125".into());
    let picture = follow(&player, player.send(Command::SeekPlace { place, quote }));
    assert_eq!(last_line(&picture), "work line 125");
    assert_eq!(picture.place, Some(place));
    assert_eq!(picture.marks.len(), 1);
    assert_eq!(picture.marks[0].columns, 5..13);
    let row = usize::from(picture.marks[0].row);
    assert_eq!(text(&picture.frame)[row], "work line 125");
    // The quote belongs to that place.
    let picture = follow(&player, player.send(Command::Seek(line(126))));
    assert!(picture.marks.is_empty());
}

#[test]
fn a_place_within_a_moment_stays_when_more_of_the_recording_comes() {
    // All in one millisecond, so that only the number tells the lines apart.
    let made = record(HOST, uid(1), START, 0, 60, &lines("work", 120));
    let host = host(&made[..1]);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    let player = recordings.player(uid(1));
    let place = Place {
        uid: uid(1),
        at: START,
        seq: 3 + 10,
    };
    let quote = Some("line 10".into());
    let picture = follow(&player, player.send(Command::SeekPlace { place, quote }));
    assert_eq!(last_line(&picture), "work line 10");
    let (index, second) = (1, &made[1]);
    let name = FileName::Segment { uid: uid(1), index };
    host.add(name, second.bytes.clone(), second.from, second.to);
    let before = some(player.timeline()).revision;
    recordings.redial();
    until("more is here", || {
        let state = recordings.state();
        let shown = &state.hosts[0].terminals[0];
        shown.offered_bytes == (made[0].bytes.len() + second.bytes.len()) as u64
            && shown.stored_bytes == shown.offered_bytes
            && player
                .timeline()
                .is_some_and(|line| line.complete && line.revision > before)
    });
    thread::sleep(Duration::from_millis(400));
    let picture = some(player.picture());
    assert_eq!(last_line(&picture), "work line 10");
    assert_eq!((picture.place, picture.marks.len()), (Some(place), 1));
}

#[test]
fn a_drag_shows_the_newest_place_and_few_others() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    until("it opens", || player.picture().is_some());
    let mut seen = 0;
    let mut last = player.picture();
    let mut generation = 0;
    for number in 0..5000_u64 {
        generation = player.send(Command::Seek(line(number % 600)));
        let now = player.picture();
        seen += usize::from(now != last);
        last = now;
    }
    let picture = follow(&player, generation);
    assert_eq!(last_line(&picture), "work line 199");
    assert!(seen < 5000, "{seen} pictures");
}

#[test]
fn steps_go_from_change_to_change_and_back() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    let step = |direction| {
        let picture = follow(&player, player.send(Command::Step(direction)));
        last_line(&picture)
    };
    follow(&player, player.send(Command::Seek(line(58).plus(300))));
    assert_eq!(step(Direction::After), "work line 59");
    // Into the next segment and back.
    assert_eq!(step(Direction::After), "work line 60");
    assert_eq!(step(Direction::After), "work line 61");
    assert_eq!(step(Direction::Before), "work line 60");
    assert_eq!(step(Direction::Before), "work line 59");
    assert_eq!(step(Direction::Before), "work line 58");
    // Between two changes, the one before what is shown.
    follow(&player, player.send(Command::Seek(line(30).plus(900))));
    assert_eq!(step(Direction::Before), "work line 29");
    // Several at once count one by one.
    player.send(Command::Step(Direction::After));
    player.send(Command::Step(Direction::After));
    let picture = follow(&player, player.send(Command::Step(Direction::After)));
    assert_eq!(last_line(&picture), "work line 32");
    follow(&player, player.send(Command::Seek(line(599))));
    assert_eq!(step(Direction::After), "work line 599");
}

#[test]
fn playing_keeps_its_speed_and_ends_at_the_end() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    follow(&player, player.send(Command::Seek(line(100))));
    let began = Instant::now();
    let generation = player.send(Command::Play { speed: 100. });
    until("it has played a minute", || {
        let picture = follow(&player, generation);
        picture.at >= line(160)
    });
    let took = began.elapsed();
    // Slower on a machine that has other things to do; never faster.
    assert!(took > Duration::from_millis(450), "{took:?}");
    let picture = follow(&player, player.send(Command::Pause));
    assert!(picture.playing.is_none());
    let shown = (picture.at.since(line(0))) / 1000;
    assert_eq!(last_line(&picture), format!("work line {shown}"));
    thread::sleep(Duration::from_millis(80));
    assert_eq!(some(player.picture()).at, picture.at);

    player.send(Command::Play { speed: 5000. });
    until("it is at the end", || {
        let picture = some(player.picture());
        picture.at == line(599) && picture.playing.is_none()
    });
    // From there it plays from the beginning.
    let generation = player.send(Command::Play { speed: 1. });
    assert!(follow(&player, generation).at < line(5));
}

#[test]
fn a_quiet_hour_is_skipped_and_said() {
    let mut texts = record(HOST, uid(1), START, 1000, 5, &lines("before", 5));
    let second = record(HOST, uid(2), START, 20 * 60 * 1000, 5, &lines("rare", 3));
    texts.truncate(1);
    let host = host(&texts);
    host.add_segments(uid(2), &second);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    let player = recordings.player(uid(2));
    follow(&player, player.send(Command::Seek(START)));
    let began = Instant::now();
    player.send(Command::Play { speed: 1. });
    let mut skipped = Vec::new();
    until("an hour has passed", || {
        let picture = some(player.picture());
        if let Some(stretch) = picture.skipped
            && skipped.last() != Some(&stretch)
        {
            skipped.push(stretch);
        }
        picture.at == START.plus(HOUR)
    });
    assert!(began.elapsed() < Duration::from_secs(15));
    assert!(!skipped.is_empty() && skipped.len() <= 3, "{skipped:?}");
    assert!(skipped[0].ms() > 19 * 60 * 1000);
    until("all of it was read", || {
        player.timeline().is_some_and(|line| line.complete)
    });
    assert_eq!(some(player.timeline()).idle.len(), 3);
}

#[test]
fn what_is_not_here_is_fetched_and_shown_where_the_owner_waits() {
    // Of last week: nothing of it is fetched unless it is opened.
    let start = Moment(NOW.0 - 200 * HOUR);
    let made = record(HOST, uid(1), start, 1000, 60, &lines("work", 600));
    let host = host(&made);
    *lock(&host.twist) = Some(Box::new(|ask, answer| {
        if matches!(ask, Ask::Get { .. }) {
            thread::sleep(Duration::from_millis(30));
        }
        Some(answer)
    }));
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    assert_eq!(host.count(|ask| matches!(ask, Ask::Get { .. })), 0);
    let player = recordings.player(uid(1));
    let at = start.plus(301_000);
    let generation = player.send(Command::Seek(at));
    until("the moment is shown", || {
        let picture = player.picture();
        picture.is_some_and(|one| one.generation == generation && one.hole.is_none())
    });
    let picture = some(player.picture());
    assert_eq!(
        (picture.at, last_line(&picture)),
        (at, "work line 300".into())
    );
    // That segment was the first one asked for.
    let asked = lock(&host.asked).clone();
    let first = asked.iter().find_map(|ask| match ask {
        Ask::Get { name, .. } => Some(name.clone()),
        _ => None,
    });
    assert_eq!(
        first,
        Some(FileName::Segment {
            uid: uid(1),
            index: 5
        })
    );
    until("the rest came as well", || {
        player
            .timeline()
            .is_some_and(|line| line.complete && line.holes.is_empty())
    });
    assert_eq!(some(player.picture()).at, at);
}

#[test]
fn a_damaged_segment_is_a_hole_until_it_has_come_again() {
    let host = host(&made());
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    end(recordings);
    let files = pad.folder.files();
    let name = some(files.keys().find(|name| name.ends_with("/4.0")));
    let path = pad.folder.path().join(name);
    let mut bytes = ok(std::fs::read(&path));
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    ok(std::fs::write(&path, bytes));

    let mut recordings = pad.start();
    until("it opens", || recordings.state().stored_bytes > 0);
    let player = recordings.player(uid(1));
    let generation = player.send(Command::Seek(line(270)));
    let picture = follow(&player, generation);
    assert!(picture.hole.is_some(), "{:?}", picture.at);
    assert_eq!(last_line(&picture), "work line 239");
    go(&mut recordings);
    until("it was fetched again", || {
        player
            .picture()
            .is_some_and(|picture| picture.hole.is_none())
    });
    assert_eq!(last_line(some(player.picture()).as_ref()), "work line 270");
}

#[test]
fn a_forgotten_recording_leaves_the_screen() {
    let host = host(&made());
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    synced(&recordings);
    let player = recordings.player(uid(1));
    until("it opens", || player.picture().is_some());
    recordings.control(TARGET, uid(1), yebisu_recall::sync::Action::Forget);
    until("it is gone", || player.stage() == Stage::Gone);
    assert!(player.picture().is_none() && player.timeline().is_none());
    assert_eq!(recordings.player(uid(9)).stage(), Stage::Opening);
}

#[test]
fn a_closed_player_ends_its_thread() {
    let (_pad, recordings) = offline(&made());
    let player = recordings.player(uid(1));
    player.send(Command::Play { speed: 1. });
    let desk = Arc::downgrade(&player.desk);
    drop(player);
    until("the thread has ended", || desk.upgrade().is_none());
    let open: usize = recordings.shared.plan(|plan| plan.open.len());
    assert_eq!(open, 0);
}
