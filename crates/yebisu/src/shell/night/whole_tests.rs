//! One night through the whole app: a host with real segments, an index file
//! and the report that `yebisu_recall` makes of them, the sync, and the three
//! screens as a person uses them, until the recording is forgotten.
use super::{
    Screen,
    real_tests::{Rig, open, picture, rig_on, started},
    tests::tap,
};
use crate::recordings::{
    play::{Picture, Stage},
    shared::lock,
    store::Store,
    test_support::{
        HOST, Host, Made, Pad, TARGET, end, holds_nothing_of, lines, ok, record, record_events,
        some, store_of, text_of, uid,
    },
};
use gpui::TestAppContext;
use std::sync::Arc;
use yebisu_recall::{
    extract::{Extractor, Line},
    model::{Entry, Event, Moment, Origin, Place, Record, TerminalUid},
    normal,
    report::{
        self, Answered, By, Commit, FullReport, Joined, Known, Outcome, Repositories, Repository,
    },
    screen::Screen as Emulator,
    segment::Segment,
};

const HOUR: u64 = 3_600_000;
const NOW: Moment = Moment(500_000 * HOUR);
const START: Moment = Moment(NOW.0 - HOUR);
/// A sentence that the agent's own frame breaks in two.
const WRAPPED: [&str; 4] = [
    "╭──────────────────────────────╮",
    "│ 本番の証明書は明日の朝九時   │",
    "│ に切れるので先に更新が要る   │",
    "╰──────────────────────────────╯",
];
const TYPED: &str = "明日の朝九時に切れる";
const RESULT: &str = "test result: FAILED. 41 passed; 1 failed; 0 ignored; finished in 3.20s";

/// Where both terminals were, and what Git has of it.
const FOLDER: &str = "/home/dev/certs";

/// What the host's recorder does with its files: the report reads them.
struct Files(Vec<(Known, Vec<Entry>)>);

impl Files {
    fn new(terminals: &[(TerminalUid, &[Made])]) -> Self {
        let read = |(uid, made): &(TerminalUid, &[Made])| {
            let mut entries = Vec::new();
            let mut known = None;
            for made in *made {
                let segment = ok(Segment::decode(&made.bytes));
                for entry in segment.entries().map(ok) {
                    let Some(mut event) = entry.event else {
                        continue;
                    };
                    if let Event::Record(record) = &mut event {
                        record.cwd = FOLDER.into();
                        known = Some(Record::clone(record));
                    }
                    entries.push(Entry {
                        at: entry.at,
                        seq: entry.seq,
                        event,
                    });
                }
            }
            let known = Known {
                uid: *uid,
                record: some(known),
                host: "host".into(),
            };
            (known, entries)
        };
        Self(terminals.iter().map(read).collect())
    }

    fn entries_of(&self, uid: TerminalUid) -> &[Entry] {
        let found = self.0.iter().find(|(known, _)| known.uid == uid);
        found.map_or(&[], |(_, entries)| entries)
    }
}

impl report::Source for Files {
    fn terminals(&mut self) -> Vec<Known> {
        self.0.iter().map(|(known, _)| known.clone()).collect()
    }

    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> yebisu_recall::Result<()> {
        let entries = self.entries_of(uid).iter();
        let night = entries.filter(|entry| (from..=to).contains(&entry.at));
        night.for_each(each);
        Ok(())
    }

    fn lines(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
    ) -> yebisu_recall::Result<Vec<Line>> {
        let mut lines = Vec::new();
        let mut extractor = Extractor::new(uid);
        for entry in self.entries_of(uid).iter().filter(|entry| entry.at <= to) {
            extractor.feed(entry, &mut |line| lines.push(line));
        }
        extractor.flush(to, &mut |line| lines.push(line));
        lines.retain(|line| line.place.at >= from);
        Ok(lines)
    }

    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        let mut screen = Emulator::new(80, 24);
        let entries = self.entries_of(place.uid).iter();
        entries
            .take_while(|entry| (entry.at, entry.seq) <= (place.at, place.seq))
            .for_each(|entry| screen.apply(&entry.event));
        Some(screen.text())
    }

    fn repositories(&mut self, folders: &[String], from: Moment, _: Moment) -> Repositories {
        assert_eq!(folders, [FOLDER]);
        let commit = Commit {
            at: from.plus(1000),
            id: "c0ffee1".into(),
            subject: "Renew the certificate".into(),
            branch: "main".into(),
            ..Commit::default()
        };
        let repository = Repository {
            folder: FOLDER.into(),
            main: "main".into(),
            commits: vec![commit],
            count: 1,
            ..Repository::default()
        };
        Repositories {
            all: vec![repository],
            places: vec![(FOLDER.into(), 0)],
            ..Repositories::default()
        }
    }
}

fn output(later: u64, line: &str) -> (u64, Event) {
    (later, Event::Output(format!("{line}\r\n").into_bytes()))
}

/// Terminal 1 works, draws a sentence into a frame, and ends with a failed
/// test. Terminal 2 says the same sentence on one row.
fn night() -> (Vec<Made>, Vec<Made>) {
    let busy = |what: &str| -> Vec<_> {
        let words = lines(what, 60);
        words.iter().map(|line| output(1000, line)).collect()
    };
    let mut framed = busy("証明書を調べる");
    framed.extend(WRAPPED.iter().map(|row| output(5, row)));
    framed.push(output(9000, "続ける"));
    let mut failed = busy("cargo test");
    failed.push(output(1000, RESULT));
    failed.push((
        2000,
        Event::Ended {
            code: Some(101),
            signal: None,
            reason: "exited".into(),
        },
    ));
    let segments = [busy("始める"), framed, busy("更新する"), failed];
    let first = record_events(Origin::Core, HOST, uid(1), START, &segments);
    let mut words = lines("別の端末", 30);
    words.push(format!("引き継ぎ: {TYPED}、と言われた"));
    words.extend(lines("その後", 30));
    let second = record(HOST, uid(2), START.plus(HOUR / 2), 1000, 20, &words);
    (first, second)
}

/// The text of the marked cells, row by row.
fn marked(picture: &Picture) -> Vec<(u16, String)> {
    let frame = &picture.frame;
    let text = |mark: &crate::recordings::play::Mark| {
        let row = usize::from(mark.row) * usize::from(frame.width);
        let cells = mark.columns.clone().map(|column| row + usize::from(column));
        let cells = cells.filter_map(|cell| frame.cells.get(cell));
        (mark.row, cells.map(|cell| cell.symbol.as_str()).collect())
    };
    picture.marks.iter().map(text).collect()
}

fn folded(text: &str) -> String {
    normal::normalize(text).text
}

fn hits(rig: &Rig<'_>) -> Vec<(TerminalUid, String)> {
    rig.view.read_with(rig.cx, |this, _| {
        let search = &this.shell.night.search;
        let hits = (0..search.rows.len()).filter_map(|row| search.hit(row));
        hits.map(|hit| (hit.uid, hit.text.to_string())).collect()
    })
}

fn searched(rig: &mut Rig<'_>) {
    rig.wait("the search is done", |this| {
        let search = &this.shell.night.search;
        !search.waiting() && search.found.as_ref().is_some_and(|found| found.complete)
    });
}

fn store(rig: &Rig<'_>) -> Arc<Store> {
    rig.view
        .read_with(rig.cx, |this, _| store_of(&this.recordings))
}

/// Whether the report on the screen says anything of a terminal.
fn reported(rig: &Rig<'_>, uid: TerminalUid) -> bool {
    rig.view.read_with(rig.cx, |this, _| {
        let night = some(this.shell.night.report.night.as_ref());
        let text = ok(serde_json::to_string(&*night.joined));
        text.contains(&uid.to_string())
    })
}

#[gpui::test]
fn a_night_is_read_found_and_forgotten(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (first, second) = night();
    let mut files = Files::new(&[(uid(1), &first), (uid(2), &second)]);
    let mut report: FullReport = ok(report::full(&mut files, START, NOW));
    let row = some(report.rows.first());
    let (place, from) = (row.facts[0].evidence.place, row.from);
    // What the recorder takes from the events and from the agent's own record.
    report.beside.answered.push(Answered {
        uid: uid(1),
        from,
        to: place.at,
        kind: Some("permission".into()),
        said: "may I renew it".into(),
        evidence: report.rows[0].facts[0].evidence.clone(),
    });
    report.beside.records.push(Joined {
        record: uid(9),
        folder: FOLDER.into(),
        from,
        to: place.at,
        uid: Some(uid(1)),
        by_id: false,
        shown: 3,
        of: 3,
    });
    let row = some(report.rows.first());
    assert_eq!((row.uid, row.outcome), (uid(1), Outcome::Failed));
    let fact = some(row.facts.iter().position(|fact| {
        fact.evidence.by == By::Screen && fact.evidence.quote.contains("41 passed")
    }));

    let host = Host::new(HOST, NOW);
    host.add_segments(uid(1), &first);
    host.add_segments(uid(2), &second);
    // The recorder has not got to the last segments yet.
    host.index(&[text_of(&first[..3]), text_of(&second[..2])], &[]);
    host.set_report(ok(serde_json::to_value(&report)));
    let mut rig = rig_on(cx, Pad::new(&[(TARGET, &host)]), NOW);

    // The report opens the player where a sentence of it is proved.
    open(&mut rig, Screen::Report);
    rig.wait("the report is here", |this| {
        let night = this.shell.night.report.night.as_ref();
        night.is_some_and(|night| !night.joined.rows.is_empty())
    });
    rig.cx.run_until_parked();
    let id: &'static str = Box::leak(format!("night-fact-0-{fact}").into_boxed_str());
    tap(rig.cx, id);
    let shown = rig.marked();
    let words: String = marked(&shown).into_iter().map(|(_, words)| words).collect();
    assert!(
        folded(&words).contains(&folded("41 passed; 1 failed")),
        "{words}"
    );
    let view = rig.view.clone();
    let back = |rig: &mut Rig<'_>| {
        rig.cx
            .update(|window, cx| view.update(cx, |this, cx| this.night_back(window, cx)));
    };
    back(&mut rig);

    // A sentence is found as one speaks it, although the frame broke it.
    back(&mut rig);
    open(&mut rig, Screen::Search);
    rig.cx.simulate_input(TYPED);
    searched(&mut rig);
    let found = hits(&rig);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, uid(2));
    let sentence = "本番の証明書は明日の朝九時\nに切れるので先に更新が要る";
    assert_eq!(found[1], (uid(1), sentence.into()));
    tap(rig.cx, "night-hit-1");
    let shown = rig.marked();
    let marks = marked(&shown);
    let (rows, words): (Vec<u16>, Vec<String>) = marks.into_iter().unzip();
    assert_eq!(folded(&words.concat()), folded(TYPED));
    assert_eq!(rows[1], rows[0] + 1, "two rows, one below the other");

    // Forgotten in the player, it is nowhere.
    tap(rig.cx, "night-player-menu");
    tap(rig.cx, "night-forget");
    tap(rig.cx, "night-forget-confirm");
    rig.wait("the player has nothing to show", |this| {
        let player = this.shell.night.player();
        picture(this).is_none() && player.is_some_and(|player| player.stage == Stage::Gone)
    });
    assert!(
        !host
            .names()
            .iter()
            .any(|name| format!("{name:?}").contains(&uid(1).to_string()))
    );
    let id = uid(1).to_string();
    let copies = rig.pad.folder.files();
    assert!(copies.keys().all(|name| !name.contains(&id)), "{copies:?}");
    back(&mut rig);
    rig.wait("the answer on the screen has nothing of it", |this| {
        let search = &this.shell.night.search;
        (0..search.rows.len()).all(|row| search.hit(row).is_some_and(|hit| hit.uid == uid(2)))
    });
    assert_eq!(hits(&rig).len(), 1);
    back(&mut rig);
    open(&mut rig, Screen::Report);
    assert!(!reported(&rig, uid(1)));
    let (_, json) = ok(store(&rig).load_report(HOST));
    let json = String::from_utf8_lossy(&json).into_owned();
    for words in ["41 passed", "may I renew it", &id] {
        assert!(!json.contains(words), "{words}");
    }
    // What Git tells stays, for the other terminal was in the same folder.
    assert!(json.contains("c0ffee1"));
    assert!(rig.cx.debug_bounds("night-git").is_some());
    assert!(rig.cx.debug_bounds("night-records").is_none());

    let empty = |rig: &Rig<'_>| {
        rig.view
            .read_with(rig.cx, |this, _| holds_nothing_of(&this.recordings, uid(1)))
    };
    assert!(empty(&rig));

    // Nor in an app that starts anew where there is no network.
    lock(&rig.pad.net.hosts).clear();
    back(&mut rig);
    let view = rig.view.clone();
    let pad = &rig.pad;
    view.update(rig.cx, |this, _| {
        end(std::mem::take(&mut this.recordings));
        this.recordings = started(pad);
    });
    rig.cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.open_night(Screen::Search, window, cx))
        });
    });
    searched(&mut rig);
    let left: Vec<_> = hits(&rig).into_iter().map(|(uid, _)| uid).collect();
    assert_eq!(left, [uid(2)]);
    rig.cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.open_night(Screen::Report, window, cx))
        });
    });
    rig.wait("the last report is read from the disk", |this| {
        this.shell.night.report.night.is_some()
    });
    assert!(empty(&rig) && !reported(&rig, uid(1)) && reported(&rig, uid(2)));
}

#[gpui::test]
fn a_line_that_ran_past_in_one_piece_is_shown_where_it_stood(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let quiet = |what: &str, count| -> Vec<_> {
        let lines = lines(what, count);
        lines.iter().map(|line| output(1000, line)).collect()
    };
    let burst: String = (0..200)
        .map(|n| format!("burst item {n:03} end\r\n"))
        .collect();
    let mut busy = quiet("始める", 5);
    busy.push((1000, Event::Output(burst.into_bytes())));
    busy.extend(quiet("その後", 20));
    let made = record_events(Origin::Core, HOST, uid(1), START, &[busy]);
    let host = Host::new(HOST, NOW);
    host.add_segments(uid(1), &made);
    host.index(&[text_of(&made)], &[]);
    let mut rig = rig_on(cx, Pad::new(&[(TARGET, &host)]), NOW);
    open(&mut rig, Screen::Search);
    rig.cx.simulate_input("burst item 057");
    searched(&mut rig);
    rig.wait("a hit", |this| !this.shell.night.search.rows.is_empty());
    tap(rig.cx, "night-hit-0");
    rig.wait("the words are marked", |this| {
        picture(this).is_some_and(|picture| !picture.marks.is_empty())
    });
    rig.view.read_with(rig.cx, |this, _| {
        let picture = some(picture(this));
        let rows: Vec<String> = marked(&picture).into_iter().map(|(_, row)| row).collect();
        assert!(
            rows.len() == 1 && rows[0].contains("burst item 057"),
            "{rows:?}"
        );
        assert!(!picture.missed);
    });
}

#[gpui::test]
fn a_search_says_what_text_is_not_here(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (first, second) = night();
    let host = Host::new(HOST, NOW);
    host.add_segments(uid(1), &first);
    host.add_segments(uid(2), &second);
    host.index(&[text_of(&first), text_of(&second)], &[]);
    // Its list arrives, and then the line breaks each time.
    *lock(&host.twist) = Some(Box::new(|ask, bytes| {
        (!matches!(ask, yebisu_recall::sync::Ask::Get { .. })).then_some(bytes)
    }));
    let mut rig = rig_on(cx, Pad::new(&[(TARGET, &host)]), NOW);
    let view = rig.view.clone();
    rig.cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.open_night(Screen::Search, window, cx));
        });
    });
    rig.wait("the list is here", |this| {
        let hosts = &this.shell.night.state.hosts;
        hosts.iter().any(|host| host.last_synced.is_some())
    });
    rig.cx.simulate_input("41 passed");
    searched(&mut rig);
    let said = rig.view.read_with(rig.cx, |this, _| this.search_state());
    assert!(said.contains("of its text is not here"), "{said}");
    // And then it comes.
    *lock(&host.twist) = None;
    rig.view
        .update(rig.cx, |this, _| this.recordings.retry(TARGET));
    rig.wait("nothing is missing", |this| {
        !this.search_state().contains("not here")
    });
}
